using System.Text;

namespace Axon.Protocol.Update;

/// <summary>
/// Frames of the firmware update protocol, decoded from the stock program (docs/hid-protocol.md, section 9).
/// Data frames are <c>04 82 16 [22 bytes XOR key] [39 random bytes]</c>.
/// </summary>
public static class UpdateFrames
{
    public const byte Enter = 0x80, Challenge = 0x81, Data = 0x82, Finish = 0x83;
    public const int RegionLength = 22;   // bytes 3..24 are encrypted
    public const int TailLength = 39;     // bytes 25..63 are random filler
    public const byte EraseMarker = 0x0A; // '$' lines
    public const byte RecordMarker = 0x3A; // ':' lines
    public const byte EraseAck = 0x55;

    /// <summary>
    /// 04 ac 00 00 00 00 00 09 c4 01 f4 05 dc 0b b8: the stock program sends this right before every update
    /// (the pulse setup frame with its first two values zero). It appears to switch the programmer's pulse
    /// output off so the signal wire is free for the update. Without it the data frames came back with
    /// garbage acks on real hardware.
    /// </summary>
    public static byte[] PulseOffFrame() => Frame.Build(Cmd.PulseSetup, 0, 0,
        new byte[] { 0x00, 0x00, 0x09, 0xC4, 0x01, 0xF4, 0x05, 0xDC, 0x0B, 0xB8 });

    /// <summary>Reply to <see cref="PulseOffFrame"/>: an echo, 04 01 00 00 00 00 00 09 c4 ...</summary>
    public static bool IsPulseOffReply(ReadOnlySpan<byte> r) =>
        r.Length >= 9 && r[0] == Frame.ReportId && r[1] == 0x01 && r[3] == 0x00 && r[4] == 0x00 && r[7] == 0x09 && r[8] == 0xC4;

    /// <summary>04 80 04 01 02 03 04. The reply carries the bootloader version, e.g. "V0.3" then 08 22.</summary>
    public static byte[] EnterFrame()
    {
        var f = new byte[Frame.Length];
        new byte[] { 0x04, Enter, 0x04, 0x01, 0x02, 0x03, 0x04 }.CopyTo(f, 0);
        return f;
    }

    /// <summary>04 81 16 [22 random bytes]. The device answers with its own stream, which fixes the session key.</summary>
    public static byte[] ChallengeFrame(ReadOnlySpan<byte> challenge)
    {
        if (challenge.Length != RegionLength) throw new ArgumentException("challenge must be 22 bytes");
        var f = new byte[Frame.Length];
        f[0] = Frame.ReportId; f[1] = Challenge; f[2] = 0x16;
        challenge.CopyTo(f.AsSpan(3));
        return f;
    }

    /// <summary>key[i] = challenge[i] XOR reply[i + 5]. Verified on three captured sessions.</summary>
    public static byte[] DeriveKey(ReadOnlySpan<byte> challenge, ReadOnlySpan<byte> reply)
    {
        if (reply.Length < 5 + RegionLength) throw new ArgumentException("reply too short");
        var key = new byte[RegionLength];
        for (int i = 0; i < RegionLength; i++) key[i] = (byte)(challenge[i] ^ reply[i + 5]);
        return key;
    }

    /// <summary>Erase-page frame for a '$XXXX' line: plaintext 0A hi lo + 19 filler bytes.</summary>
    public static byte[] ErasePageFrame(ushort page, ReadOnlySpan<byte> key, Func<int, byte[]> random)
    {
        var plain = new byte[RegionLength];
        plain[0] = EraseMarker; plain[1] = (byte)(page >> 8); plain[2] = (byte)page;
        random(RegionLength - 3).CopyTo(plain, 3);
        return Build(plain, key, random);
    }

    /// <summary>Data frame for a ':' line: plaintext 3A + record bytes (length, address, type, data, checksum) + filler.</summary>
    public static byte[] RecordFrame(HexRecord rec, ReadOnlySpan<byte> key, Func<int, byte[]> random)
    {
        var plain = new byte[RegionLength];
        plain[0] = RecordMarker;
        if (rec.Raw.Length + 1 > RegionLength) throw new ArgumentException("record too long for one frame");
        rec.Raw.CopyTo(plain, 1);
        int pad = RegionLength - 1 - rec.Raw.Length;
        if (pad > 0) random(pad).CopyTo(plain, 1 + rec.Raw.Length);
        return Build(plain, key, random);
    }

    private static byte[] Build(byte[] plain, ReadOnlySpan<byte> key, Func<int, byte[]> random)
    {
        var f = new byte[Frame.Length];
        f[0] = Frame.ReportId; f[1] = Data; f[2] = 0x16;
        for (int i = 0; i < RegionLength; i++) f[3 + i] = (byte)(plain[i] ^ key[i]);
        random(TailLength).CopyTo(f, 3 + RegionLength);
        return f;
    }

    /// <summary>04 83 16 00 00 ff 55 aa: end of update.</summary>
    public static byte[] FinishFrame()
    {
        var f = new byte[Frame.Length];
        new byte[] { 0x04, Finish, 0x16, 0x00, 0x00, 0xFF, 0x55, 0xAA }.CopyTo(f, 0);
        return f;
    }

    // ---- reply checks ----------------------------------------------------------------------

    public static bool IsEnterReply(ReadOnlySpan<byte> r) =>
        r.Length >= 11 && r[0] == Frame.ReportId && r[1] == 0x01 && r[4] == Enter;

    /// <summary>Bootloader version text, e.g. "V0.3".</summary>
    public static string BootloaderVersion(ReadOnlySpan<byte> enterReply) =>
        Encoding.ASCII.GetString(enterReply.Slice(5, 4));

    /// <summary>Bootloader id as 4 hex digits, e.g. "0822" (bytes 9..10 of the reply).</summary>
    public static string BootloaderId(ReadOnlySpan<byte> enterReply) => $"{enterReply[9]:X2}{enterReply[10]:X2}";

    public static bool IsChallengeReply(ReadOnlySpan<byte> r, ReadOnlySpan<byte> challenge) =>
        r.Length >= 5 + RegionLength && r[0] == Frame.ReportId && r[1] == 0x01 && r[3] == challenge[0] && r[4] == challenge[1];

    /// <summary>An ack echoes bytes 3, 4 and 6.. of the frame; byte 5 carries the device's answer.</summary>
    public static bool IsDataAck(ReadOnlySpan<byte> r, ReadOnlySpan<byte> frame) =>
        r.Length >= Frame.Length && r[0] == Frame.ReportId && r[1] == 0x01 && r[3] == frame[3] && r[4] == frame[4];

    public static bool EchoesFrame(ReadOnlySpan<byte> r, ReadOnlySpan<byte> frame)
    {
        for (int i = 6; i < Frame.Length; i++)
            if (r[i] != frame[i]) return false;
        return true;
    }

    public static bool IsFinishReply(ReadOnlySpan<byte> r) =>
        r.Length >= 8 && r[0] == Frame.ReportId && r[1] == 0x01 && r[5] == 0xFF && r[6] == 0x55 && r[7] == 0xAA;
}
