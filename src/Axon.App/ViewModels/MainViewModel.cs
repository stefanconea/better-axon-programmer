using System;
using System.Threading;
using System.Threading.Tasks;
using Avalonia.Threading;
using Axon.Hid;
using Axon.Protocol;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;

namespace Axon.App.ViewModels;

public partial class MainViewModel : ViewModelBase
{
    public Sensitivity[] SensitivityOptions { get; } = Enum.GetValues<Sensitivity>();

    private IServoTransport? _servo;
    private SimulatedServo? _sim;
    private ConfigBlock? _block;
    private CancellationTokenSource? _monitorCts;

    // --- connection state -------------------------------------------------------------
    // IsConnected    = we hold the programmer (USB adapter).
    // IsServoPresent = a servo is attached to the programmer and answered the identity command.

    [ObservableProperty, NotifyCanExecuteChangedFor(nameof(ConnectCommand))]
    private bool _useSimulator = true;

    [ObservableProperty, NotifyCanExecuteChangedFor(nameof(ConnectCommand))]
    private bool _isConnected;

    [ObservableProperty, NotifyCanExecuteChangedFor(nameof(ReadCommand), nameof(WriteCommand))]
    private bool _isServoPresent;

    /// <summary>Simulator only: lets you test plug / unplug without hardware.</summary>
    [ObservableProperty] private bool _simServoPlugged = true;
    partial void OnSimServoPluggedChanged(bool value) { if (_sim is not null) _sim.ServoPresent = value; }

    [ObservableProperty] private string _status = "Not connected. Plug in the programmer, or tick Simulator.";
    [ObservableProperty] private string _log = "";

    // identity (read only)
    [ObservableProperty] private string _model = "-";
    [ObservableProperty] private string _firmware = "-";
    [ObservableProperty] private string _serial = "-";
    [ObservableProperty] private string _manufactured = "-";

    // editable settings (only fields verified in docs/hid-protocol.md)
    [ObservableProperty] private Sensitivity _sensitivity = Sensitivity.UltraHigh;
    [ObservableProperty] private double _damping;
    [ObservableProperty] private double _pwmPower;
    [ObservableProperty] private bool _inversion;

    // position control (moves the servo; off until the user ticks the box)
    public int PulseMin => Protocol.Pulse.MinMicroseconds;
    public int PulseMax => Protocol.Pulse.MaxMicroseconds;

    [ObservableProperty] private bool _positionEnabled;
    [ObservableProperty] private double _pulseUs = Protocol.Pulse.NeutralMicroseconds;

    // live telemetry (read from the programmer about 7 times a second)
    [ObservableProperty] private string _controlText = "-";
    [ObservableProperty] private double _livePulseUs = Protocol.Pulse.NeutralMicroseconds;
    [ObservableProperty] private string _livePulseText = "-";
    private ControlSource _lastSource = ControlSource.Unknown;

    /// <summary>Ticking the box takes control from the joystick (sends the 0xAC setup frame, output goes to 1500).</summary>
    partial void OnPositionEnabledChanged(bool value)
    {
        if (value && _servo is { } servo && IsServoPresent)
            _ = TakeControlAsync(servo);
    }

    private async Task TakeControlAsync(IServoTransport servo)
    {
        try
        {
            await servo.TakeControlAsync();
            PulseUs = Protocol.Pulse.NeutralMicroseconds;   // output starts at neutral
            Append("Laptop took control (output 1500 us).");
        }
        catch (Exception ex)
        {
            Status = $"Take control failed: {ex.Message}";
            Append(Status);
            PositionEnabled = false;
        }
    }

    private int _pendingPulse;
    private int _pulseSending;

    partial void OnPulseUsChanged(double value)
    {
        if (PositionEnabled && IsServoPresent) QueuePulse((int)Math.Round(value));
    }

    [RelayCommand]
    private void SetPreset(int microseconds) => PulseUs = microseconds;   // goes through OnPulseUsChanged

    // overload (display only for now)
    [ObservableProperty] private string _overLoad = "-";

    private bool CanConnect() => !IsConnected;
    private bool HasServo() => IsServoPresent;

    // --- connect / disconnect ---------------------------------------------------------

    [RelayCommand(CanExecute = nameof(CanConnect))]
    private async Task ConnectAsync()
    {
        try
        {
            if (UseSimulator)
            {
                _sim = new SimulatedServo { ServoPresent = SimServoPlugged };
                _servo = _sim;
            }
            else
            {
                _servo = HidServoTransport.Open();
            }
            Append($"Connected: {_servo.Description}");
            await _servo.HandshakeAsync();
            Append("Handshake sent (software announced to the programmer).");
            IsConnected = true;
            Status = "Programmer connected. Waiting for a servo...";
            StartMonitor();
        }
        catch (Exception ex)
        {
            Status = ex.Message;
            Append($"Connect failed: {ex.Message}");
            _servo?.Dispose();
            _servo = null;
            _sim = null;
            IsConnected = false;
        }
    }

    [RelayCommand]
    private void Disconnect() => ShutDown("Disconnected.");

    private void ShutDown(string message)
    {
        _monitorCts?.Cancel();
        _monitorCts = null;
        var servo = _servo;
        _servo = null;
        _sim = null;
        servo?.Dispose();
        ClearServoState();
        PositionEnabled = false;
        IsConnected = false;
        Status = message;
        Append(message);
    }

    private void ClearServoState()
    {
        _block = null;
        IsServoPresent = false;
        Model = Firmware = Serial = Manufactured = OverLoad = "-";
    }

    // --- servo hot-plug monitor -------------------------------------------------------

    private static readonly TimeSpan IdentityIntervalWithServo = TimeSpan.FromMilliseconds(1200);
    private static readonly TimeSpan IdentityIntervalNoServo = TimeSpan.FromMilliseconds(250);

    private void StartMonitor()
    {
        _monitorCts?.Cancel();
        _monitorCts = new CancellationTokenSource();
        var ct = _monitorCts.Token;
        _ = Task.Run(() => MonitorAsync(ct));
    }

    /// <summary>
    /// Asks the programmer "is a servo there?" every 0.5 s (1 s once one is found). The programmer
    /// answers at once either way, so this is cheap. Two misses in a row count as unplugged.
    /// </summary>
    private async Task MonitorAsync(CancellationToken ct)
    {
        // IMPORTANT: every identity request is relayed to the servo, and the servo firmware ends
        // some error paths in an endless loop that only a power cycle clears. The stock program asks
        // once every ~1.2 s while a servo is present (about every 0.16 s while none is), so we do
        // the same. Telemetry (0xAF) is answered by the programmer itself and is polled faster.
        int misses = 0;
        var nextIdentity = DateTime.MinValue;
        while (!ct.IsCancellationRequested)
        {
            try
            {
                var servo = _servo;
                if (servo is null) return;
                var tele = await servo.ReadTelemetryAsync(ct);
                if (tele is not null) await Dispatcher.UIThread.InvokeAsync(() => ApplyTelemetry(tele));

                if (DateTime.UtcNow >= nextIdentity)
                {
                    var id = await servo.TryReadIdentityAsync(ct);
                    nextIdentity = DateTime.UtcNow + (IsServoPresent ? IdentityIntervalWithServo : IdentityIntervalNoServo);
                    if (id is not null)
                    {
                        misses = 0;
                        if (!IsServoPresent) await Dispatcher.UIThread.InvokeAsync(OnServoArrivedAsync);
                    }
                    else if (IsServoPresent && ++misses >= 2)
                    {
                        misses = 0;
                        await Dispatcher.UIThread.InvokeAsync(OnServoLost);
                    }
                }
                await Task.Delay(120, ct);
            }
            catch (OperationCanceledException) { return; }
            catch (Exception ex)
            {
                if (ct.IsCancellationRequested) return;
                await Dispatcher.UIThread.InvokeAsync(() => ShutDown($"Programmer lost: {ex.Message}"));
                return;
            }
        }
    }

    private void ApplyTelemetry(Telemetry t)
    {
        LivePulseUs = Math.Clamp(t.OutputPulseUs, Protocol.Pulse.MinMicroseconds, Protocol.Pulse.MaxMicroseconds);
        LivePulseText = $"{t.OutputPulseUs} us";
        ControlText = t.Source switch
        {
            Protocol.ControlSource.Laptop => "Laptop (software)",
            Protocol.ControlSource.Joystick => "Joystick (programmer)",
            _ => "Unknown",
        };
        // The user pressed the joystick on the programmer to take control back: show it.
        if (PositionEnabled && t.Source == Protocol.ControlSource.Joystick && _lastSource == Protocol.ControlSource.Laptop)
        {
            PositionEnabled = false;
            Append("Programmer joystick took control back.");
            Status = "Joystick has control. Tick the box to take it back.";
        }
        _lastSource = t.Source;
    }

    private async Task OnServoArrivedAsync()
    {
        IsServoPresent = true;
        Append("Servo plug-in!");
        await ReadAsync();
    }

    private void OnServoLost()
    {
        ClearServoState();
        PositionEnabled = false;
        Status = "Servo unplugged. Waiting for a servo...";
        Append("Servo plug-out!");
    }

    // --- read / write -----------------------------------------------------------------

    [RelayCommand(CanExecute = nameof(HasServo))]
    private async Task ReadAsync()
    {
        if (_servo is null) return;
        try
        {
            var id = await _servo.ReadIdentityAsync();
            _block = await _servo.ReadBlockAsync();
            Firmware = id.Firmware;
            Model = _block.Model;
            Serial = _block.Serial;
            Manufactured = _block.ManufactureDate?.ToString("yyyy-MM-dd") ?? "?";
            Sensitivity = _block.Sensitivity;
            Damping = _block.Damping;
            PwmPower = _block.PwmPowerPercent;
            Inversion = _block.Inversion;
            OverLoad = $"L1 {_block.OverLoadSeconds(1)} s / {_block.OverLoadPercent(1)}%   " +
                       $"L2 {_block.OverLoadSeconds(2)} s / {_block.OverLoadPercent(2)}%   " +
                       $"L3 {_block.OverLoadSeconds(3)} s / {_block.OverLoadPercent(3)}%";
            Status = "Read OK.";
            Append("Read parameters OK.");
        }
        catch (Exception ex)
        {
            Status = $"Read failed: {ex.Message}";
            Append(Status);
        }
    }

    /// <summary>Write = read-modify-write: unknown bytes are sent back exactly as read.</summary>
    [RelayCommand(CanExecute = nameof(HasServo))]
    private async Task WriteAsync()
    {
        if (_servo is null || _block is null) return;
        try
        {
            var next = _block.Clone();
            next.Sensitivity = Sensitivity;
            next.Damping = (byte)Math.Clamp((int)Math.Round(Damping), 0, 255);
            next.PwmPowerPercent = PwmPower;
            next.Inversion = Inversion;
            await _servo.WriteBlockAsync(next);
            Append("Write OK (the servo erased and reprogrammed its settings page).");
            await ReadAsync();
            Status = "Write OK.";
        }
        catch (Exception ex)
        {
            Status = $"Write failed: {ex.Message}";
            Append(Status);
        }
    }

    // --- position ---------------------------------------------------------------------

    /// <summary>Latest value wins: dragging the slider never queues a backlog of frames.</summary>
    private void QueuePulse(int microseconds)
    {
        _pendingPulse = microseconds;
        if (Interlocked.Exchange(ref _pulseSending, 1) == 0)
            _ = PumpPulseAsync();
    }

    private async Task PumpPulseAsync()
    {
        try
        {
            while (_servo is { } servo)
            {
                int v = _pendingPulse;
                int sent = await servo.SetPulseAsync(v);
                Status = $"Position: {sent} us";
                await Task.Delay(30);
                if (v == _pendingPulse) break;
            }
        }
        catch (Exception ex)
        {
            Status = $"Position failed: {ex.Message}";
            Append(Status);
            PositionEnabled = false;
        }
        finally { Interlocked.Exchange(ref _pulseSending, 0); }
    }

    private void Append(string line) => Log += $"{DateTime.Now:HH:mm:ss}  {line}\n";
}
