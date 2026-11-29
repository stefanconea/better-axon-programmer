using System;
using System.Threading.Tasks;
using Axon.Hid;
using Axon.Protocol;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;

namespace Axon.App.ViewModels;

public partial class MainViewModel : ViewModelBase
{
    public Sensitivity[] SensitivityOptions { get; } = Enum.GetValues<Sensitivity>();

    private IServoTransport? _servo;
    private ConfigBlock? _block;

    [ObservableProperty, NotifyCanExecuteChangedFor(nameof(ConnectCommand))]
    private bool _useSimulator = true;

    [ObservableProperty, NotifyCanExecuteChangedFor(nameof(ReadCommand), nameof(WriteCommand), nameof(ConnectCommand))]
    private bool _isConnected;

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
    public int[] PulsePresets { get; } = Protocol.Pulse.Presets;
    public int PulseMin => Protocol.Pulse.MinMicroseconds;
    public int PulseMax => Protocol.Pulse.MaxMicroseconds;

    [ObservableProperty] private bool _positionEnabled;
    [ObservableProperty] private double _pulseUs = Protocol.Pulse.NeutralMicroseconds;

    private int _pendingPulse;
    private int _pulseSending;

    partial void OnPulseUsChanged(double value)
    {
        if (PositionEnabled && IsConnected) QueuePulse((int)Math.Round(value));
    }

    [RelayCommand]
    private void SetPreset(int microseconds) => PulseUs = microseconds;   // goes through OnPulseChanged

    /// <summary>Latest value wins: dragging the slider never queues a backlog of frames.</summary>
    private void QueuePulse(int microseconds)
    {
        _pendingPulse = microseconds;
        if (System.Threading.Interlocked.Exchange(ref _pulseSending, 1) == 0)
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
        finally { System.Threading.Interlocked.Exchange(ref _pulseSending, 0); }
    }

    // overload (display only for now)
    [ObservableProperty] private string _overLoad = "-";

    private bool CanConnect() => !IsConnected;
    private bool IsReady() => IsConnected;

    [RelayCommand(CanExecute = nameof(CanConnect))]
    private async Task ConnectAsync()
    {
        try
        {
            _servo = UseSimulator ? new SimulatedServo() : HidServoTransport.Open();
            IsConnected = true;
            Append($"Connected: {_servo.Description}");
            await ReadAsync();
        }
        catch (Exception ex)
        {
            Status = ex.Message;
            Append($"Connect failed: {ex.Message}");
            _servo?.Dispose();
            _servo = null;
            IsConnected = false;
        }
    }

    [RelayCommand]
    private void Disconnect()
    {
        _servo?.Dispose();
        _servo = null;
        _block = null;
        PositionEnabled = false;
        IsConnected = false;
        Status = "Disconnected.";
        Append("Disconnected.");
    }

    [RelayCommand(CanExecute = nameof(IsReady))]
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
    [RelayCommand(CanExecute = nameof(IsReady))]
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

    private void Append(string line) => Log += $"{DateTime.Now:HH:mm:ss}  {line}\n";
}
