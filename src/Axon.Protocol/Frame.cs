namespace Axon.Protocol;

/// <summary>Commands seen on the USB HID link (see docs/hid-protocol.md).</summary>
public static class Cmd
{
    /// <summary>First frame the stock program sends; the programmer answers with 04 01 00 00 00 22 ...</summary>
    public const byte Hello = 0x91;

    /// <summary>Sent as 04 B0 00 01 right after Hello. Meaning unknown; the stock program always sends it.</summary>
    public const byte Init = 0xB0;

    public const byte Identity = 0x8A;
    public const byte ReadBlock = 0xCD;
    public const byte WriteBlock = 0xCB;

    /// <summary>Set servo position: pulse width in microseconds, big-endian (adapter command).</summary>
    public const byte SetPulse = 0xAB;

    /// <summary>
    /// Pulse setup the stock program sends before its first position. Observed: position frames
    /// moved the servo only after this one was sent. Fixed payload, see <see cref="Pulse.SetupFrame"/>.
    /// </summary>
    public const byte PulseSetup = 0xAC;

    /// <summary>
    /// Hidden firmware instruction, never sent by the stock program. Loads 44 bytes from flash
    /// 0x1F90 over the config and saves. Deliberately NOT exposed by this library until its
    /// source data is understood.
    /// </summary>
    public const byte RestoreDefaultsUnknown = 0x5A;
}

/// <summary>Builds and recognises the 64-byte HID frames (report ID 0x04).</summary>
public static class Frame
{
    public const int Length = 64;
    public const byte ReportId = 0x04;

    /// <summary>[04][cmd][00][P1][P2][data...] zero padded to 64 bytes.</summary>
    public static byte[] Build(byte cmd, byte p1 = 0, byte p2 = 0, ReadOnlySpan<byte> data = default)
    {
        if (data.Length > Length - 5)
            throw new ArgumentException($"data too long ({data.Length} > {Length - 5})", nameof(data));
        var f = new byte[Length];
        f[0] = ReportId;
        f[1] = cmd;
        f[3] = p1;
        f[4] = p2;
        data.CopyTo(f.AsSpan(5));
        return f;
    }

    /// <summary>True for the continuous 0xAF telemetry replies, which clients must skip.</summary>
    public static bool IsTelemetry(ReadOnlySpan<byte> r) =>
        r.Length >= 5 && r[0] == ReportId && r[1] == 0x01 && r[4] == 0xAF;

    /// <summary>Reply to ReadBlock / WriteBlock: 04 01 00 00 &lt;count&gt; data...</summary>
    public static bool IsBlockReply(ReadOnlySpan<byte> r, byte count) =>
        r.Length >= 5 && r[0] == ReportId && r[1] == 0x01 && r[2] == 0 && r[3] == 0 && r[4] == count;

    /// <summary>Reply to SetPulse: 04 01 00 ff 00 &lt;hi&gt; &lt;lo&gt; (echo of the value).</summary>
    public static bool IsPulseReply(ReadOnlySpan<byte> r, int microseconds) =>
        r.Length >= 7 && r[0] == ReportId && r[1] == 0x01 && r[3] == 0xFF &&
        r[5] == (byte)(microseconds >> 8) && r[6] == (byte)microseconds;

    /// <summary>Reply to PulseSetup: echo of the payload, 04 01 00 0B B8 05 DC ...</summary>
    public static bool IsPulseSetupReply(ReadOnlySpan<byte> r) =>
        r.Length >= 7 && r[0] == ReportId && r[1] == 0x01 && r[3] == 0x0B && r[4] == 0xB8 && r[5] == 0x05 && r[6] == 0xDC;

    /// <summary>Reply to Hello: 04 01 00 00 00 22 ...</summary>
    public static bool IsHelloReply(ReadOnlySpan<byte> r) =>
        r.Length >= 6 && r[0] == ReportId && r[1] == 0x01 && r[4] == 0x00 && r[5] == 0x22;

    /// <summary>Reply to Init: 04 01 00 00 B0 ...</summary>
    public static bool IsInitReply(ReadOnlySpan<byte> r) =>
        r.Length >= 5 && r[0] == ReportId && r[1] == 0x01 && r[4] == Cmd.Init;

    /// <summary>Any reply to the Identity command, whether or not a servo answered.</summary>
    public static bool IsIdentityResponse(ReadOnlySpan<byte> r) =>
        r.Length >= 9 && r[0] == ReportId && r[4] == Cmd.Identity;

    /// <summary>
    /// Identity reply from a servo that answered: 04 01 .. .. 8A dev v1 v2 v3.
    /// With no servo attached the programmer answers 04 FA 00 22 8A 00 00 ... (status 0xFA).
    /// </summary>
    public static bool IsIdentityReply(ReadOnlySpan<byte> r) =>
        IsIdentityResponse(r) && r[1] == 0x01;
}
