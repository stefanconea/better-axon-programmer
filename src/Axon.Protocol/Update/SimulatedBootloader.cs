using System.Security.Cryptography;

namespace Axon.Protocol.Update;

/// <summary>
/// A bootloader that lives in memory and behaves like the real one as far as we have recorded it. Used for
/// tests and for the app's simulator mode. It decrypts every frame with its own key, erases and writes a
/// virtual flash, and acks like the real device (0x55 for erase, the record checksum for data).
/// </summary>
public sealed class SimulatedBootloader : IProgrammerLink
{
    private readonly byte[] _deviceStream = RandomNumberGenerator.GetBytes(UpdateFrames.RegionLength);
    private byte[]? _key;
    private readonly HashSet<int> _erasedPages = new();

    public string Version { get; init; } = "V0.3";
    public string BootloaderId { get; init; } = "0822";

    /// <summary>Virtual flash content (address to byte).</summary>
    public SortedDictionary<int, byte> Flash { get; } = new();
    public bool Finished { get; private set; }
    public int FramesSeen { get; private set; }

    /// <summary>Fault injection: number of data acks to corrupt (the host should retry and recover).</summary>
    public int CorruptNextAcks { get; set; }

    public Task<byte[]> ExchangeAsync(byte[] frame, Func<byte[], bool> isReply, TimeSpan timeout, CancellationToken ct = default)
    {
        FramesSeen++;
        var reply = Handle(frame);
        if (!isReply(reply)) throw new TimeoutException("simulated bootloader sent an unexpected reply");
        return Task.FromResult(reply);
    }

    /// <summary>True after the "pulse off" frame (04 ac 00 00 00 00 ...). Data frames are garbled without it, like the real programmer.</summary>
    public bool PulseOff { get; private set; }

    private byte[] Handle(byte[] f)
    {
        var r = new byte[Frame.Length];
        r[0] = Frame.ReportId; r[1] = 0x01;
        switch (f[1])
        {
            case Cmd.PulseSetup:
                PulseOff = f[3] == 0 && f[4] == 0 && f[5] == 0 && f[6] == 0;   // first two values zero
                f.AsSpan(3, 12).CopyTo(r.AsSpan(3));
                return r;

            case UpdateFrames.Enter:
                r[3] = 0x01; r[4] = UpdateFrames.Enter;
                System.Text.Encoding.ASCII.GetBytes(Version).CopyTo(r, 5);
                r[9] = Convert.ToByte(BootloaderId[..2], 16); r[10] = Convert.ToByte(BootloaderId[2..], 16);
                Finished = false; _key = null; _erasedPages.Clear();
                return r;

            case UpdateFrames.Challenge:
                // The real device answers with a stream of its own; the key is challenge XOR that stream.
                r[3] = f[3]; r[4] = f[4];
                _key = new byte[UpdateFrames.RegionLength];
                for (int i = 0; i < UpdateFrames.RegionLength; i++)
                {
                    r[5 + i] = _deviceStream[i];
                    _key[i] = (byte)(f[3 + i] ^ _deviceStream[i]);
                }
                return r;

            case UpdateFrames.Data:
                return HandleData(f);

            case UpdateFrames.Finish:
                Finished = true;
                f.AsSpan(3, 5).CopyTo(r.AsSpan(3));
                return r;
        }
        return r;
    }

    private byte[] HandleData(byte[] f)
    {
        var ack = (byte[])f.Clone();
        ack[1] = 0x01; ack[2] = 0x00;
        if (_key is null || !PulseOff) { ack[5] = 0x9C; return ack; }   // signal wire busy: garbage ack

        var plain = new byte[UpdateFrames.RegionLength];
        for (int i = 0; i < plain.Length; i++) plain[i] = (byte)(f[3 + i] ^ _key[i]);

        byte answer = 0xEE;
        if (plain[0] == UpdateFrames.EraseMarker)
        {
            int page = (plain[1] << 8) | plain[2];
            _erasedPages.Add(page >> 9);
            for (int a = page; a < page + 0x200; a++) Flash.Remove(a);
            answer = UpdateFrames.EraseAck;
        }
        else if (plain[0] == UpdateFrames.RecordMarker)
        {
            int len = plain[1];
            if (len <= 16)
            {
                var raw = plain.AsSpan(1, len + 5);
                byte sum = 0;
                foreach (var b in raw) sum += b;
                int addr = (raw[1] << 8) | raw[2];
                if (sum == 0 && _erasedPages.Contains(addr >> 9) && _erasedPages.Contains((addr + Math.Max(len, 1) - 1) >> 9))
                {
                    for (int i = 0; i < len; i++) Flash[addr + i] = raw[4 + i];
                    answer = raw[len + 4];
                }
            }
        }
        if (CorruptNextAcks > 0) { CorruptNextAcks--; answer ^= 0xFF; }
        ack[5] = answer;
        return ack;
    }
}
