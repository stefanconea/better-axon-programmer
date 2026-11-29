using System.Text;

namespace Axon.Protocol;

public enum Sensitivity : byte
{
    Low = 0x96,
    Medium = 0x64,
    High = 0x32,
    UltraHigh = 0x19,
}

/// <summary>
/// The servo configuration block: addresses 0x01..0x3B (59 bytes). Address = frame index - 4,
/// so <c>_b[0]</c> is address 0x01. Only fields verified in docs/hid-protocol.md are decoded;
/// everything else is preserved byte for byte so a read-modify-write never loses data.
/// </summary>
public sealed class ConfigBlock
{
    public const int Size = 59;          // 0x3B, read size
    public const int WritableSize = 44;  // 0x2C, firmware write limit

    private readonly byte[] _b;

    public ConfigBlock(ReadOnlySpan<byte> raw)
    {
        if (raw.Length != Size)
            throw new ArgumentException($"config block must be {Size} bytes, got {raw.Length}", nameof(raw));
        _b = raw.ToArray();
    }

    public ReadOnlySpan<byte> Raw => _b;
    public ConfigBlock Clone() => new(_b);

    /// <summary>Byte at config address (1-based as in the spec).</summary>
    public byte At(int address) => _b[address - 1];
    public void Set(int address, byte value) => _b[address - 1] = value;

    /// <summary>The 44 bytes the firmware accepts for a write (addresses 0x01..0x2C).</summary>
    public byte[] ToWriteData() => _b.AsSpan(0, WritableSize).ToArray();

    // ---- verified fields -------------------------------------------------

    public byte Damping { get => At(0x02); set => Set(0x02, value); }

    /// <summary>Raw byte may be a value not in the enum (custom firmware); check <see cref="SensitivityKnown"/>.</summary>
    public Sensitivity Sensitivity { get => (Sensitivity)At(0x03); set => Set(0x03, (byte)value); }
    public bool SensitivityKnown => Enum.IsDefined(Sensitivity);

    public byte PwmPowerRaw { get => At(0x07); set => Set(0x07, value); }
    public double PwmPowerPercent
    {
        get => Math.Round(PwmPowerRaw * 100.0 / 255.0, 1);
        set => PwmPowerRaw = (byte)Math.Clamp((int)Math.Round(value * 255.0 / 100.0), 0, 255);
    }

    /// <summary>Soft start level coding is not understood yet (0xFF = Level 11 observed).</summary>
    public byte SoftStartRaw { get => At(0x0B); set => Set(0x0B, value); }

    /// <summary>Over Load protection levels 1..3. Percent = byte/255, time = byte/13 seconds.</summary>
    public double OverLoadPercent(int level) => Math.Round(At(0x0C + level) * 100.0 / 255.0, 0);
    public double OverLoadSeconds(int level) => Math.Round(At(0x0F + level) / 13.0, 1);
    public void SetOverLoadPercent(int level, double percent) =>
        Set(0x0C + level, (byte)Math.Clamp((int)Math.Round(percent * 255.0 / 100.0), 0, 255));
    public void SetOverLoadSeconds(int level, double seconds) =>
        Set(0x0F + level, (byte)Math.Clamp((int)Math.Round(seconds * 13.0), 0, 255));

    // ---- travel limits and centre (decoded from the stock window: L 250, R 242, Neutral -2) -----------

    /// <summary>The stock window clamps both ranges to this span (zeros in the block show as the minimum).</summary>
    public const int RangeMin = 10, RangeMax = 250;

    /// <summary>Right range, address 0x09 (stock shows it as "R").</summary>
    public byte RightRange { get => At(0x09); set => Set(0x09, ClampRange(value)); }

    /// <summary>Left range, address 0x0A (stock shows it as "L").</summary>
    public byte LeftRange { get => At(0x0A); set => Set(0x0A, ClampRange(value)); }

    private static byte ClampRange(int v) => (byte)Math.Clamp(v, RangeMin, RangeMax);

    /// <summary>Centre ("Neutral") offset: signed 16-bit little-endian at 0x17..0x18 (fe ff = -2).</summary>
    public short Neutral
    {
        get => (short)(At(0x17) | (At(0x18) << 8));
        set { Set(0x17, (byte)(value & 0xFF)); Set(0x18, (byte)((value >> 8) & 0xFF)); }
    }

    /// <summary>Flags byte at 0x15. Bit 0 = inversion; other bits only partly understood.</summary>
    public byte Flags { get => At(0x15); set => Set(0x15, value); }
    public bool Inversion
    {
        get => (Flags & 0x01) != 0;
        set => Flags = (byte)(value ? Flags | 0x01 : Flags & ~0x01);
    }

    // ---- identity slots --------------------------------------------------

    /// <summary>Serial slot 0x21..0x2C. Unprogrammed bytes are '*'. Writable by the firmware.</summary>
    public string Serial => Ascii(0x21, 12);

    /// <summary>Model slot at 0x30 (read only on the device).</summary>
    public string Model => Ascii(0x30, 12).TrimEnd('*', '#');

    /// <summary>Manufacture date at 0x2D..0x2F as day, month, 2-digit year (read only).</summary>
    public DateOnly? ManufactureDate
    {
        get
        {
            int d = At(0x2D), m = At(0x2E), y = 2000 + At(0x2F);
            return m is >= 1 and <= 12 && d is >= 1 and <= 31 && y >= 2000
                ? (d <= DateTime.DaysInMonth(y, m) ? new DateOnly(y, m, d) : null)
                : null;
        }
    }

    private string Ascii(int address, int count) =>
        Encoding.ASCII.GetString(_b, address - 1, count);

    public static ConfigBlock Parse(string hex) =>
        new(Convert.FromHexString(hex.Replace(" ", "")));
}
