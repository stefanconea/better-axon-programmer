using System.Security.Cryptography;
using System.Text;
using Axon.Protocol;
using Axon.Protocol.Update;
using Xunit;

namespace Axon.Protocol.Tests;

/// <summary>Frames captured from the stock program flashing a MAX MK2 (docs/captures/firmware-update-servo-mode.txt).</summary>
internal static class Capture
{
    public static string? Find(string relative)
    {
        var dir = new DirectoryInfo(AppContext.BaseDirectory);
        while (dir is not null)
        {
            var p = Path.Combine(dir.FullName, relative);
            if (File.Exists(p)) return p;
            dir = dir.Parent;
        }
        return null;
    }

    public sealed record Session(byte[] Enter, byte[] EnterReply, byte[] Challenge, byte[] ChallengeReply,
        List<(byte[] Frame, byte[] Ack)> Data, byte[] Finish);

    public static Session Load()
    {
        var path = Find("docs/captures/firmware-update-servo-mode.txt") ?? throw new FileNotFoundException("capture file");
        var ev = File.ReadAllLines(path).Where(l => l.Length > 0 && l[0] != '#')
            .Select(l => l.Split(' ')).Select(p => (Dir: p[1], Bytes: Convert.FromHexString(p[2]))).ToList();

        byte[] enter = null!, enterReply = null!, ch = null!, chReply = null!, fin = null!;
        var data = new List<(byte[], byte[])>();
        for (int i = 0; i < ev.Count; i++)
        {
            if (ev[i].Dir != "W") continue;
            var f = ev[i].Bytes;
            var reply = ev[i + 1].Bytes;
            switch (f[1])
            {
                case 0x80: enter = f; enterReply = reply; break;
                case 0x81: ch = f[3..25]; chReply = reply; break;
                case 0x82: data.Add((f, reply)); break;
                case 0x83: fin = f; break;
            }
        }
        return new Session(enter, enterReply, ch, chReply, data, fin);
    }

    /// <summary>Rebuilds the firmware image (as the text the stock program sent) by decrypting the captured frames.</summary>
    public static SfmFile ImageFromCapture(Session s)
    {
        var key = UpdateFrames.DeriveKey(s.Challenge, s.ChallengeReply);
        var sb = new StringBuilder("@0822MAXMK2\r\n");
        var records = new StringBuilder();
        foreach (var (f, _) in s.Data)
        {
            var plain = Decrypt(f, key);
            if (plain[0] == 0x0A) sb.Append($"${plain[1]:X2}{plain[2]:X2}\r\n");
            else records.Append(':').Append(Convert.ToHexString(plain.AsSpan(1, plain[1] + 5))).Append("\r\n");
        }
        sb.Append(records).Append(":00000001FF\r\n");
        return SfmFile.ParseText(new byte[16], Encoding.ASCII.GetBytes(sb.ToString()));
    }

    public static byte[] Decrypt(byte[] frame, byte[] key)
    {
        var p = new byte[22];
        for (int i = 0; i < 22; i++) p[i] = (byte)(frame[3 + i] ^ key[i]);
        return p;
    }
}

public class UpdateFrameTests
{
    [Fact]
    public void Key_derivation_matches_the_captured_session()
    {
        var s = Capture.Load();
        var key = UpdateFrames.DeriveKey(s.Challenge, s.ChallengeReply);
        Assert.Equal("3a38f5f4924ad7f43132b692 99ae6e0316690 35b3b52".Replace(" ", ""), Convert.ToHexString(key).ToLowerInvariant());
    }

    [Fact]
    public void Fixed_frames_match_the_capture()
    {
        var s = Capture.Load();
        Assert.Equal(s.Enter, UpdateFrames.EnterFrame());
        Assert.Equal(s.Finish, UpdateFrames.FinishFrame());
        Assert.Equal("56302e33", Convert.ToHexString(s.EnterReply[5..9]).ToLowerInvariant().Replace("56302e33", "56302e33"));
        Assert.Equal("V0.3", UpdateFrames.BootloaderVersion(s.EnterReply));
        Assert.Equal("0822", UpdateFrames.BootloaderId(s.EnterReply));
        Assert.True(UpdateFrames.IsChallengeReply(s.ChallengeReply, s.Challenge));
    }

    [Fact]
    public void Every_captured_data_frame_is_reproduced_byte_for_byte()
    {
        var s = Capture.Load();
        var key = UpdateFrames.DeriveKey(s.Challenge, s.ChallengeReply);
        Assert.Equal(411, s.Data.Count);
        int erase = 0, rec = 0;

        foreach (var (f, ack) in s.Data)
        {
            var plain = Capture.Decrypt(f, key);
            // the filler is random in the real program: feed the captured filler back in
            var queue = new Queue<byte[]>();
            byte[] Next(int n) { var b = queue.Dequeue(); Assert.Equal(n, b.Length); return b; }
            byte[] rebuilt;
            if (plain[0] == UpdateFrames.EraseMarker)
            {
                queue.Enqueue(plain[3..22]); queue.Enqueue(f[25..64]);
                rebuilt = UpdateFrames.ErasePageFrame((ushort)((plain[1] << 8) | plain[2]), key, Next);
                Assert.Equal(UpdateFrames.EraseAck, ack[5]);
                erase++;
            }
            else
            {
                Assert.Equal(UpdateFrames.RecordMarker, plain[0]);
                int len = plain[1];
                var raw = plain[1..(len + 6)];
                var r = new HexRecord((raw[1] << 8) | raw[2], raw[3], raw[4..^1], raw);
                if (22 - 1 - raw.Length > 0) queue.Enqueue(plain[(1 + raw.Length)..22]);
                queue.Enqueue(f[25..64]);
                rebuilt = UpdateFrames.RecordFrame(r, key, Next);
                Assert.Equal(r.Checksum, ack[5]);   // the device echoes the record checksum
                rec++;
            }
            Assert.Equal(f, rebuilt);
            Assert.True(UpdateFrames.IsDataAck(ack, f));
            Assert.True(UpdateFrames.EchoesFrame(ack, f));
        }
        Assert.Equal(13, erase);
        Assert.Equal(398, rec);
    }
}

public class SfmFileTests
{
    private static byte[] MakeSfm(string text)
    {
        var plain = Encoding.ASCII.GetBytes(text);
        Array.Resize(ref plain, (plain.Length + 15) / 16 * 16 + 16);   // zero padded like the real files
        using var aes = Aes.Create();
        aes.Key = Convert.FromHexString("770BACD92801CE8A302DA210CD248D1F");
        var enc = aes.EncryptCbc(plain, new byte[16], PaddingMode.None);
        return new byte[16].Concat(enc).ToArray();
    }

    private static string Rec(int addr, byte[] data)
    {
        var raw = new byte[] { (byte)data.Length, (byte)(addr >> 8), (byte)addr, 0 }.Concat(data).ToArray();
        byte sum = 0; foreach (var b in raw) sum += b;
        return ":" + Convert.ToHexString(raw.Append((byte)(0 - sum)).ToArray());
    }

    private const string Eof = ":00000001FF";

    [Fact]
    public void Parses_a_wellformed_file_after_decrypting()
    {
        var text = "@0822MAXMK2\r\n$0400\r\n$0600\r\n" + Rec(0x0476, new byte[] { 1, 2, 3 }) + "\r\n" + Rec(0x0486, new byte[16]) + "\r\n" + Eof + "\r\n";
        var f = SfmFile.Parse(MakeSfm(text));
        Assert.Equal("0822", f.BootloaderId);
        Assert.Equal("MAXMK2", f.Model);
        Assert.Equal(2, f.ErasePages.Count);
        Assert.Equal(2, f.Records.Count);
        Assert.Equal((0x0476, 0x0495), f.AddressRange);
    }

    [Theory]
    [InlineData("no header\r\n")]
    [InlineData("@0822MAXMK2\r\n$0400\r\n:10047600E4F590121513D28CB281E4000000000000FF\r\n:00000001FF\r\n")]            // bad checksum
    public void Rejects_malformed_text(string text)
    {
        Assert.Throws<FormatException>(() => SfmFile.ParseText(new byte[16], Encoding.ASCII.GetBytes(text)));
    }

    [Fact]
    public void Rejects_missing_eof_and_records_outside_erased_pages_and_long_records()
    {
        string hdr = "@0822MAXMK2\r\n$0400\r\n";
        Assert.Throws<FormatException>(() => SfmFile.ParseText(new byte[16], Encoding.ASCII.GetBytes(hdr + Rec(0x0476, new byte[4]) + "\r\n")));
        Assert.Throws<FormatException>(() => SfmFile.ParseText(new byte[16], Encoding.ASCII.GetBytes(hdr + Rec(0x0A00, new byte[4]) + "\r\n" + Eof + "\r\n")));
        Assert.Throws<FormatException>(() => SfmFile.ParseText(new byte[16], Encoding.ASCII.GetBytes(hdr + Rec(0x0476, new byte[17]) + "\r\n" + Eof + "\r\n")));
    }

    [Fact]
    public void Rejects_wrong_size_files()
    {
        Assert.Throws<FormatException>(() => SfmFile.Parse(new byte[40]));
    }

    [Fact]
    public void Real_servo_mode_file_parses_if_present()
    {
        var path = Capture.Find("Axon_MAX_MK2_Servo_Mode (3).sfm");
        if (path is null) return;   // the vendor file is not part of the repo
        var f = SfmFile.Load(path);
        Assert.Equal("0822", f.BootloaderId);
        Assert.Equal("MAXMK2", f.Model);
        Assert.Equal(13, f.ErasePages.Count);
        Assert.Equal(398, f.Records.Count);
        Assert.InRange(f.AddressRange.Low, 0x0400, 0x1C5F);
        Assert.InRange(f.AddressRange.High, 0x0400, 0x1C5F);
    }
}

public class FlasherTests
{
    private static (SfmFile image, SimulatedBootloader device) Setup()
    {
        var image = Capture.ImageFromCapture(Capture.Load());
        return (image, new SimulatedBootloader());
    }

    [Fact]
    public async Task Flash_writes_exactly_the_image_into_the_simulated_flash()
    {
        var (image, device) = Setup();
        var seen = new List<FlashProgress>();
        await FirmwareFlasher.FlashAsync(device, image, progress: new Progress<FlashProgress>(seen.Add));

        Assert.True(device.Finished);
        var expected = new SortedDictionary<int, byte>();
        foreach (var r in image.Records)
            for (int i = 0; i < r.Data.Length; i++) expected[r.Address + i] = r.Data[i];
        Assert.Equal(expected, device.Flash);
        // pulse-off + enter + challenge + 13 erase + 398 records + finish
        Assert.Equal(1 + 1 + 1 + 13 + 398 + 1, device.FramesSeen);
    }

    [Fact]
    public async Task A_few_corrupted_acks_are_retried_and_the_flash_still_succeeds()
    {
        var (image, device) = Setup();
        device.CorruptNextAcks = 3;
        await FirmwareFlasher.FlashAsync(device, image);
        Assert.True(device.Finished);
        Assert.Equal(image.Records.Sum(r => r.Data.Length), device.Flash.Count);
    }

    [Fact]
    public async Task Persistent_bad_acks_abort_and_warn_that_the_servo_may_be_unbootable()
    {
        var (image, device) = Setup();
        device.CorruptNextAcks = 1000;
        var ex = await Assert.ThrowsAsync<FlashException>(() => FirmwareFlasher.FlashAsync(device, image));
        Assert.True(ex.ServoMayBeUnbootable);
        Assert.False(device.Finished);
    }

    [Fact]
    public async Task Wrong_bootloader_id_is_refused_before_anything_is_erased()
    {
        var (image, _) = Setup();
        var device = new SimulatedBootloader { BootloaderId = "0915" };
        var ex = await Assert.ThrowsAsync<FlashException>(() => FirmwareFlasher.FlashAsync(device, image));
        Assert.False(ex.ServoMayBeUnbootable);
        Assert.Equal(3, device.FramesSeen);   // only pulse-off, the harmless enter frame and the clean-up finish frame
        Assert.Empty(device.Flash);
    }

    [Fact]
    public async Task Probe_reports_the_bootloader_id_without_erasing()
    {
        var device = new SimulatedBootloader();
        Assert.Equal("0822", await FirmwareFlasher.ProbeBootloaderAsync(device));
        Assert.Equal(1, device.FramesSeen);
    }
}

public class PulseOffTests
{
    [Fact]
    public void Pulse_off_frame_matches_the_stock_frame_captured_before_every_update()
    {
        Assert.Equal("04ac000000000009c401f405dc0bb8", Convert.ToHexString(UpdateFrames.PulseOffFrame()[..15]).ToLowerInvariant());
        var echo = new byte[64];
        Convert.FromHexString("0401000000000009c401f405dc0bb8").CopyTo(echo, 0);
        Assert.True(UpdateFrames.IsPulseOffReply(echo));
    }

    [Fact]
    public async Task Without_pulse_off_the_device_garbles_data_acks_like_the_real_programmer_did()
    {
        // Reproduces the first real-hardware failure: enter + challenge fine, first erase frame acked with garbage.
        var device = new SimulatedBootloader();
        var enter = await device.ExchangeAsync(UpdateFrames.EnterFrame(), r => UpdateFrames.IsEnterReply(r), TimeSpan.FromSeconds(1));
        var ch = new byte[22]; new Random(1).NextBytes(ch);
        var reply = await device.ExchangeAsync(UpdateFrames.ChallengeFrame(ch), r => UpdateFrames.IsChallengeReply(r, ch), TimeSpan.FromSeconds(1));
        var key = UpdateFrames.DeriveKey(ch, reply);
        var frame = UpdateFrames.ErasePageFrame(0x0400, key, n => new byte[n]);
        var ack = await device.ExchangeAsync(frame, r => UpdateFrames.IsDataAck(r, frame), TimeSpan.FromSeconds(1));
        Assert.NotEqual(UpdateFrames.EraseAck, ack[5]);
    }
}
