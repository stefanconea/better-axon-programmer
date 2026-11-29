using Axon.Hid;
using Axon.Protocol;

// Usage: axon-cli info [--sim]      read identity and config (read only)
//        axon-cli dump  [--sim]     print the raw 59-byte block as hex
var cmd = args.FirstOrDefault() ?? "info";
bool sim = args.Contains("--sim");

using IServoTransport servo = sim ? new SimulatedServo() : HidServoTransport.Open();
Console.WriteLine($"Connected: {servo.Description}");
var id = await servo.ReadIdentityAsync();
var block = await servo.ReadBlockAsync();

if (cmd == "dump")
{
    Console.WriteLine(Convert.ToHexString(block.Raw).ToLowerInvariant());
    return;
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
