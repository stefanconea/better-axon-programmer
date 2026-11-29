namespace Axon.Protocol;

/// <summary>A servo that lives in memory, seeded with a block captured from a real MAX MK2.</summary>
public sealed class SimulatedServo : IServoTransport
{
    /// <summary>Block read from the real test servo (MAXMK2, AISV112208, 2025/08/20).</summary>
    public const string RealMaxMk2Hex =
        "3e 78 19 48 f0 2f f8 78 fa fa ff dc ca 73 52 34 68 88 dc 0a 23 90 00 00 12 00 01 00 14 00 14 00 " +
        "30 30 30 30 2a 2a 2a 2a 2a 2a 2a 2a 14 08 19 4d 41 58 4d 4b 32 2a 2a 2a 2a 2a 2a";

    private byte[] _block = ConfigBlock.Parse(RealMaxMk2Hex).Raw.ToArray();

    /// <summary>Number of flash erase/program cycles a real servo would have used.</summary>
    public int WriteCount { get; private set; }

    /// <summary>Last pulse width "sent" to the simulated servo, in microseconds.</summary>
    public int CurrentPulse { get; private set; } = Pulse.NeutralMicroseconds;

    /// <summary>Who is driving the (simulated) signal.</summary>
    public ControlSource Source { get; private set; } = ControlSource.Joystick;

    /// <summary>Simulates pressing the joystick on the programmer: it takes control back.</summary>
    public void PressJoystick() => Source = ControlSource.Joystick;

    /// <summary>Set to false to simulate unplugging the servo from the programmer.</summary>
    public bool ServoPresent { get; set; } = true;

    /// <summary>The simulated bootloader behind the firmware update (Flash / Recover in simulator mode).</summary>
    public Update.SimulatedBootloader Bootloader { get; } = new();

    public Task<byte[]> ExchangeAsync(byte[] frame, Func<byte[], bool> isReply, TimeSpan timeout, CancellationToken ct = default) =>
        Bootloader.ExchangeAsync(frame, isReply, timeout, ct);

    public string Description => "Simulated MAX MK2";

    public Task HandshakeAsync(CancellationToken ct = default) => Task.CompletedTask;

    public Task<ServoIdentity?> TryReadIdentityAsync(CancellationToken ct = default) =>
        Task.FromResult<ServoIdentity?>(ServoPresent ? new ServoIdentity(0x34, 0x11, 0x22, 0x08) : null);

    public async Task<ServoIdentity> ReadIdentityAsync(CancellationToken ct = default) =>
        await TryReadIdentityAsync(ct) ?? throw new InvalidOperationException("No servo is attached to the programmer.");

    public Task<ConfigBlock> ReadBlockAsync(CancellationToken ct = default) =>
        Task.FromResult(new ConfigBlock(_block));

    public Task<Telemetry?> ReadTelemetryAsync(CancellationToken ct = default) =>
        Task.FromResult<Telemetry?>(new Telemetry(
            Source == ControlSource.Joystick ? 1515 + Random.Shared.Next(-3, 4) : CurrentPulse, Source));

    public Task TakeControlAsync(CancellationToken ct = default)
    {
        Source = ControlSource.Laptop;
        CurrentPulse = Pulse.NeutralMicroseconds;
        return Task.CompletedTask;
    }

    public async Task<int> SetPulseAsync(int microseconds, CancellationToken ct = default)
    {
        if (Source != ControlSource.Laptop) await TakeControlAsync(ct);
        CurrentPulse = Pulse.Clamp(microseconds);
        return CurrentPulse;
    }

    public Task WriteBlockAsync(ConfigBlock block, CancellationToken ct = default)
    {
        // Same limit as the firmware: only addresses 0x01..0x2C are writable.
        var next = (byte[])_block.Clone();
        block.Raw[..ConfigBlock.WritableSize].CopyTo(next);
        _block = next;
        WriteCount++;
        return Task.CompletedTask;
    }

    public void Dispose() { }
}
