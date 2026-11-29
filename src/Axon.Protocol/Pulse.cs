namespace Axon.Protocol;

/// <summary>Servo position as a pulse width. The stock program offers 500..2500 us; so do we.</summary>
public static class Pulse
{
    public const int MinMicroseconds = 500;
    public const int NeutralMicroseconds = 1500;
    public const int MaxMicroseconds = 2500;

    /// <summary>Stock presets: 500, 900, 1500, 2100, 2500.</summary>
    public static readonly int[] Presets = { 500, 900, 1500, 2100, 2500 };

    /// <summary>
    /// The 0xAC frame exactly as the stock program sent it: 04 ac 00 0b b8 05 dc 09 c4 01 f4 05 dc 0b b8.
    /// Reads as six 16-bit values 3000, 1500, 2500, 500, 1500, 3000 us (meaning of the order is a guess).
    /// </summary>
    public static byte[] SetupFrame() => Frame.Build(Cmd.PulseSetup, 0x0B, 0xB8,
        new byte[] { 0x05, 0xDC, 0x09, 0xC4, 0x01, 0xF4, 0x05, 0xDC, 0x0B, 0xB8 });

    public static int Clamp(int microseconds) =>
        Math.Clamp(microseconds, MinMicroseconds, MaxMicroseconds);

    /// <summary>Payload for cmd 0xAB: two bytes, big-endian, after clamping.</summary>
    public static byte[] ToPayload(int microseconds)
    {
        int v = Clamp(microseconds);
        return new[] { (byte)(v >> 8), (byte)v };
    }
}
