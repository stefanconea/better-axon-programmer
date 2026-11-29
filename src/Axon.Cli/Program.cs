using Axon.Hid;
using Axon.Protocol;

// Usage: axon-cli info  [--sim]               read identity and config (read only)
//        axon-cli dump  [--sim]               print the raw 59-byte block as hex
//        axon-cli pulse <500..2500> --yes     MOVE the servo to that pulse width (us), clamped
var cmd = args.FirstOrDefault() ?? "info";
bool sim = args.Contains("--sim");

using IServoTransport servo = sim ? new SimulatedServo() : HidServoTransport.Open();
Console.WriteLine($"Connected: {servo.Description}");
await servo.HandshakeAsync();

if (cmd == "pulse")
{
    if (args.Length < 2 || !int.TryParse(args[1], out int requested))
    {
        Console.Error.WriteLine("usage: axon-cli pulse <500..2500> --yes");
        return 2;
    }
    if (!args.Contains("--yes"))
    {
        Console.Error.WriteLine("This moves the servo. Re-run with --yes to confirm.");
        return 2;
    }
    int sent = await servo.SetPulseAsync(requested);
    Console.WriteLine(sent == requested
        ? $"Pulse sent: {sent} us"
        : $"Pulse sent: {sent} us (clamped from {requested}; allowed {Pulse.MinMicroseconds}..{Pulse.MaxMicroseconds})");
    return 0;
}

var id = await servo.TryReadIdentityAsync();
if (id is null)
{
    Console.Error.WriteLine("Programmer found, but no servo is attached to it.");
    return 3;
}
var block = await servo.ReadBlockAsync();

if (cmd == "dump")
{
    Console.WriteLine(Convert.ToHexString(block.Raw).ToLowerInvariant());
    return 0;
}

Console.WriteLine($"Firmware     : {id.Firmware} (device 0x{id.DeviceCode:X2})");
Console.WriteLine($"Model        : {block.Model}");
Console.WriteLine($"Serial       : {block.Serial}");
Console.WriteLine($"Manufactured : {block.ManufactureDate}");
Console.WriteLine($"Sensitivity  : {block.Sensitivity}{(block.SensitivityKnown ? "" : " (unknown value)")}");
Console.WriteLine($"Damping      : {block.Damping}");
Console.WriteLine($"PWM power    : {block.PwmPowerPercent}%");
Console.WriteLine($"Inversion    : {block.Inversion}");
for (int l = 1; l <= 3; l++)
    Console.WriteLine($"Over load {l}  : {block.OverLoadSeconds(l)} s, {block.OverLoadPercent(l)}%");
return 0;
