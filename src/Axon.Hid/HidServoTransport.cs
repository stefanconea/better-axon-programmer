using Axon.Protocol;
using HidSharp;

namespace Axon.Hid;

/// <summary>Talks to the real USB programmer (VID 0x0473, PID 0x13AA) via HidSharp (Windows, Linux, macOS).</summary>
public sealed class HidServoTransport : IServoTransport
{
    public const int Vid = 0x0473;
    public const int Pid = 0x13AA;

    private readonly HidStream _stream;
    private readonly SemaphoreSlim _lock = new(1, 1);

    public string Description { get; }

    private HidServoTransport(HidDevice device, HidStream stream)
    {
        _stream = stream;
        Description = $"USB programmer ({device.GetProductName()})";
    }

    public static bool IsPresent() => DeviceList.Local.GetHidDevices(Vid, Pid).Any();

    /// <exception cref="InvalidOperationException">No programmer plugged in.</exception>
    public static HidServoTransport Open()
    {
        var device = DeviceList.Local.GetHidDevices(Vid, Pid).FirstOrDefault()
            ?? throw new InvalidOperationException(
                $"No programmer found (VID 0x{Vid:X4}, PID 0x{Pid:X4}). Plug it in and try again.");
        var stream = device.Open();
        stream.ReadTimeout = 300;
        stream.WriteTimeout = 1000;
        return new HidServoTransport(device, stream);
    }

    public async Task HandshakeAsync(CancellationToken ct = default)
    {
        await ExchangeAsync(Frame.Build(Cmd.Hello), x => Frame.IsHelloReply(x), ct);
        await ExchangeAsync(Frame.Build(Cmd.Init, 1), x => Frame.IsInitReply(x), ct);   // 04 b0 00 01
    }

    public async Task<ServoIdentity?> TryReadIdentityAsync(CancellationToken ct = default)
    {
        // Short deadline: with no servo the programmer answers at once (status 0xFA), so a
        // missing reply means the programmer itself is not responding.
        var r = await ExchangeAsync(Frame.Build(Cmd.Identity, 0, 4), x => Frame.IsIdentityResponse(x), ct, TimeSpan.FromSeconds(1.5));
        if (r[1] != 0x01) return null;
        return new ServoIdentity(r[5], r[6], r[7], r[8]);
    }

    public async Task<ServoIdentity> ReadIdentityAsync(CancellationToken ct = default) =>
        await TryReadIdentityAsync(ct) ?? throw new InvalidOperationException("No servo is attached to the programmer.");

    public async Task<ConfigBlock> ReadBlockAsync(CancellationToken ct = default)
    {
        byte count = ConfigBlock.Size;
        var r = await ExchangeAsync(Frame.Build(Cmd.ReadBlock, 0, count), x => Frame.IsBlockReply(x, count), ct);
        return new ConfigBlock(r.AsSpan(5, ConfigBlock.Size));
    }

    /// <summary>Raw frame exchange, used by the firmware updater.</summary>
    public Task<byte[]> ExchangeAsync(byte[] frame, Func<byte[], bool> isReply, TimeSpan timeout, CancellationToken ct = default) =>
        ExchangeAsync(frame, isReply, ct, timeout);

    public async Task<Telemetry?> ReadTelemetryAsync(CancellationToken ct = default)
    {
        try
        {
            var r = await ExchangeAsync(Frame.Build(0xAF), x => Frame.IsTelemetry(x), ct, TimeSpan.FromSeconds(1));
            return Telemetry.TryParse(r, out var t) ? t : null;
        }
        catch (TimeoutException) { return null; }
    }

    public async Task TakeControlAsync(CancellationToken ct = default) =>
        await ExchangeAsync(Pulse.SetupFrame(), x => Frame.IsPulseSetupReply(x), ct);

    public async Task<int> SetPulseAsync(int microseconds, CancellationToken ct = default)
    {
        int v = Pulse.Clamp(microseconds);
        // The programmer only follows 0xAB once the laptop has control (telemetry source flag = 1).
        // If the joystick has it, take control first. This also covers the user pressing the
        // joystick on the programmer to take control back in the middle of a session.
        var t = await ReadTelemetryAsync(ct);
        if (t?.Source != ControlSource.Laptop) await TakeControlAsync(ct);
        await ExchangeAsync(Frame.Build(Cmd.SetPulse, 0, 0, Pulse.ToPayload(v)), x => Frame.IsPulseReply(x, v), ct);
        return v;
    }

    public async Task WriteBlockAsync(ConfigBlock block, CancellationToken ct = default)
    {
        byte count = ConfigBlock.WritableSize;
        await ExchangeAsync(Frame.Build(Cmd.WriteBlock, 0, count, block.ToWriteData()), x => Frame.IsBlockReply(x, count), ct);
    }

    private async Task<byte[]> ExchangeAsync(byte[] frame, Func<byte[], bool> isReply, CancellationToken ct, TimeSpan? timeout = null)
    {
        await _lock.WaitAsync(ct);
        try
        {
            return await Task.Run(() =>
            {
                _stream.Write(frame);
                var deadline = DateTime.UtcNow + (timeout ?? TimeSpan.FromSeconds(3));
                var buf = new byte[Math.Max(Frame.Length, frame.Length)];
                while (DateTime.UtcNow < deadline)
                {
                    ct.ThrowIfCancellationRequested();
                    int n;
                    try { n = _stream.Read(buf); }
                    catch (TimeoutException) { continue; }
                    if (n < 5) continue;
                    var copy = buf.AsSpan(0, n).ToArray();
                    if (isReply(copy)) return copy;
                }
                throw new TimeoutException("The programmer did not answer. Is the servo plugged into it?");
            }, ct);
        }
        finally { _lock.Release(); }
    }

    public void Dispose()
    {
        _stream.Dispose();
        _lock.Dispose();
    }
}
