namespace Axon.Protocol;

/// <summary>Who is currently driving the servo signal. Byte 15 of the 0xAF telemetry reply.</summary>
public enum ControlSource : byte
{
    Unknown = 0,
    Laptop = 1,     // software / USB position control
    Joystick = 2,   // the joystick on the programmer
}

/// <summary>
/// Decoded 0xAF status reply. Observed with the stock program: <c>OutputPulseUs</c> is the pulse
/// the programmer is driving right now (joystick value, or the last 0xAB value once the laptop has
/// control). Other fields change with servo load but are not decoded yet.
/// </summary>
public sealed record Telemetry(int OutputPulseUs, ControlSource Source)
{
    /// <summary>Frame layout: 04 01 00 00 AF [5..6]=pulse (BE) ... [15]=source flag.</summary>
    public static bool TryParse(ReadOnlySpan<byte> r, out Telemetry? t)
    {
        t = null;
        if (r.Length < 17 || !Frame.IsTelemetry(r)) return false;
        int pulse = (r[5] << 8) | r[6];
        var src = r[15] is 1 or 2 ? (ControlSource)r[15] : ControlSource.Unknown;
        t = new Telemetry(pulse, src);
        return true;
    }
}
