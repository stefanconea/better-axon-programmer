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
public interface IServoTransport : IDisposable
{
    string Description { get; }

    Task<ServoIdentity> ReadIdentityAsync(CancellationToken ct = default);

    /// <summary>Reads the 59-byte config block (cmd 0xCD).</summary>
    Task<ConfigBlock> ReadBlockAsync(CancellationToken ct = default);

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
