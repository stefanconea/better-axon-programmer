using Axon.Hid;
using Axon.Protocol;
using Axon.Protocol.Update;

// Usage: axon-cli info  [--sim]               read identity and config (read only)
//        axon-cli dump  [--sim]               print the raw 59-byte block as hex
//        axon-cli pulse <500..2500> --yes     MOVE the servo to that pulse width (us), clamped
//        axon-cli bootprobe [--sim]           ask the programmer for its bootloader id (writes nothing)
//        axon-cli flash <file.sfm> --yes [--sim]   ERASE and flash the servo with a firmware file
var cmd = args.FirstOrDefault() ?? "info";
bool sim = args.Contains("--sim");

using IServoTransport servo = sim ? new SimulatedServo() : HidServoTransport.Open();
Console.WriteLine($"Connected: {servo.Description}");
await servo.HandshakeAsync();

if (cmd == "bootprobe")
{
    string bootId = await FirmwareFlasher.ProbeBootloaderAsync(servo);
    Console.WriteLine($"Bootloader id: {bootId}");
    return 0;
}

if (cmd == "flash")
{
    if (args.Length < 2) { Console.Error.WriteLine("usage: axon-cli flash <file.sfm> --yes"); return 2; }
    var image = SfmFile.Load(args[1]);
    var (lo, hi) = image.AddressRange;
    Console.WriteLine($"Firmware: model {image.Model}, bootloader {image.BootloaderId}, {image.ErasePages.Count} pages, {image.Records.Count} records, 0x{lo:X4}..0x{hi:X4}");
    if (!args.Contains("--yes"))
    {
        Console.Error.WriteLine("This ERASES the servo's firmware and settings. Re-run with --yes to confirm.");
        return 2;
    }
    string last = "";
    var progress = new Progress<FlashProgress>(p =>
    {
        if (p.Phase != last && (p.Phase.StartsWith("Erasing") || p.Done % 50 == 0 || p.Phase is "Done" or "Finishing"))
            Console.WriteLine($"  {p.Phase} ({p.Done}/{p.Total})");
        last = p.Phase;
    });
    try
    {
        await FirmwareFlasher.FlashAsync(servo, image, progress: progress);
        Console.WriteLine("Flash finished.");
        return 0;
    }
    catch (FlashException ex)
    {
        Console.Error.WriteLine($"FLASH FAILED: {ex.Message}");
        if (ex.ServoMayBeUnbootable) Console.Error.WriteLine("The servo may not start until it is flashed again. Run the same command again.");
        return 4;
    }
}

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

// After the handshake the programmer needs a moment to find the servo (the app's monitor just keeps asking).
ServoIdentity? id = null;
for (int i = 0; i < 20 && id is null; i++)
{
    id = await servo.TryReadIdentityAsync();
    if (id is null) await Task.Delay(300);
}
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
Console.WriteLine($"Left range   : {block.LeftRange}");
Console.WriteLine($"Right range  : {block.RightRange}");
Console.WriteLine($"Center offset: {block.Neutral}");
for (int l = 1; l <= 3; l++)
    Console.WriteLine($"Over load {l}  : {block.OverLoadSeconds(l)} s, {block.OverLoadPercent(l)}%");
return 0;
