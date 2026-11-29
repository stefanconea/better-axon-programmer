namespace Axon.Protocol;

/// <summary>Servo position as a pulse width. The stock program offers 500..2500 us; so do we.</summary>
public static class Pulse
{
    public const int MinMicroseconds = 500;
    public const int NeutralMicroseconds = 1500;
    public const int MaxMicroseconds = 2500;

    /// <summary>Stock presets: 500, 900, 1500, 2100, 2500.</summary>
    public static readonly int[] Presets = { 500, 900, 1500, 2100, 2500 };

    public static int Clamp(int microseconds) =>
        Math.Clamp(microseconds, MinMicroseconds, MaxMicroseconds);

    /// <summary>Payload for cmd 0xAB: two bytes, big-endian, after clamping.</summary>
    public static byte[] ToPayload(int microseconds)
    {
        int v = Clamp(microseconds);
        return new[] { (byte)(v >> 8), (byte)v };
    }
}
