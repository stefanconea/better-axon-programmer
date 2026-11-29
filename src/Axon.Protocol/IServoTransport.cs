namespace Axon.Protocol;

/// <summary>Identity reply (cmd 0x8A): device byte plus the 3 firmware version bytes.</summary>
public sealed record ServoIdentity(byte DeviceCode, byte V1, byte V2, byte V3)
{
    /// <summary>"AISV" + the 3 version bytes in hex, e.g. AISV112208. The prefix is assumed from the stock UI.</summary>
    public string Firmware => $"AISV{V1:X2}{V2:X2}{V3:X2}";
}

/// <summary>
/// One connection to a programmer + servo. Implementations: <c>HidServoTransport</c> (real USB)
/// and <see cref="SimulatedServo"/> (no hardware needed).
/// </summary>
public interface IServoTransport : IDisposable, Axon.Protocol.Update.IProgrammerLink
{
    string Description { get; }

    /// <summary>
    /// The start-up handshake the stock program performs (Hello, then Init). Call once after
    /// opening, before polling for a servo. Without it the programmer may keep waiting for a
    /// button hold, as if no software were present.
    /// </summary>
    Task HandshakeAsync(CancellationToken ct = default);

    /// <summary>Identity, or throws if no servo answers.</summary>
    Task<ServoIdentity> ReadIdentityAsync(CancellationToken ct = default);

    /// <summary>
    /// Presence check used for hot-plug detection: the identity, or null when the programmer
    /// reports that no servo is attached. Throws only if the programmer itself is gone.
    /// </summary>
    Task<ServoIdentity?> TryReadIdentityAsync(CancellationToken ct = default);

    /// <summary>Reads the 59-byte config block (cmd 0xCD).</summary>
    Task<ConfigBlock> ReadBlockAsync(CancellationToken ct = default);

    /// <summary>One telemetry sample (0xAF): output pulse and who is in control. Null if no sample arrived in time.</summary>
    Task<Telemetry?> ReadTelemetryAsync(CancellationToken ct = default);

    /// <summary>
    /// Takes control of the servo signal from the joystick (sends the 0xAC setup frame). The stock
    /// program does this when you switch to laptop control; output starts at neutral 1500 us.
    /// </summary>
    Task TakeControlAsync(CancellationToken ct = default);

    /// <summary>
    /// Moves the servo by sending a pulse width (cmd 0xAB). The value is clamped to
    /// <see cref="Pulse.MinMicroseconds"/>..<see cref="Pulse.MaxMicroseconds"/>. Returns the value actually sent.
    /// The servo physically moves.
    /// </summary>
    Task<int> SetPulseAsync(int microseconds, CancellationToken ct = default);

    /// <summary>
    /// Writes the first 44 bytes of <paramref name="block"/> (cmd 0xCB). Every write erases and
    /// reprograms a flash page on the servo, so callers must write on explicit user action only.
    /// </summary>
    Task WriteBlockAsync(ConfigBlock block, CancellationToken ct = default);
}
