using System.Security.Cryptography;
using System.Text;

namespace Axon.Protocol.Update;

/// <summary>One Intel-HEX data record from the firmware text (e.g. ":10199A00...").</summary>
public sealed record HexRecord(int Address, byte Type, byte[] Data, byte[] Raw)
{
    /// <summary>Last byte of the record (its checksum). The device echoes it back as the ack.</summary>
    public byte Checksum => Raw[^1];
}

/// <summary>
/// An Axon .sfm firmware file: 16-byte opaque header + AES-128-CBC (no padding) text. The text is:
/// <code>
/// @0822MAXMK2        bootloader id (4 hex digits) + model
/// $0400 ... $1C00    erase-page commands
/// :10199A00...       Intel-HEX data records, last one ":00000001FF"
/// </code>
/// </summary>
public sealed class SfmFile
{
    private static readonly byte[] Key = Convert.FromHexString("770BACD92801CE8A302DA210CD248D1F");
    public const int HeaderLength = 16;

    public byte[] Header { get; }
    public string BootloaderId { get; }
    public string Model { get; }
    public IReadOnlyList<ushort> ErasePages { get; }
    public IReadOnlyList<HexRecord> Records { get; }

    private SfmFile(byte[] header, string bootloaderId, string model, List<ushort> pages, List<HexRecord> records)
    {
        Header = header; BootloaderId = bootloaderId; Model = model; ErasePages = pages; Records = records;
    }

    public static SfmFile Load(string path) => Parse(File.ReadAllBytes(path));

    public static SfmFile Parse(byte[] file)
    {
        if (file.Length < HeaderLength + 16 || (file.Length - HeaderLength) % 16 != 0 || file.Length > 65536)
            throw new FormatException($"Not a valid .sfm file (size {file.Length}).");

        using var aes = Aes.Create();
        aes.Key = Key;
        var plain = aes.DecryptCbc(file.AsSpan(HeaderLength), new byte[16], PaddingMode.None);
        return ParseText(file[..HeaderLength], plain);
    }

    /// <summary>Parses already-decrypted text. Exposed for tests.</summary>
    public static SfmFile ParseText(byte[] header, byte[] plain)
    {
        int end = Array.IndexOf(plain, (byte)0);
        var text = Encoding.ASCII.GetString(plain, 0, end < 0 ? plain.Length : end);
        var lines = text.Replace("\r", "").Split('\n', StringSplitOptions.RemoveEmptyEntries);
        if (lines.Length == 0 || lines[0].Length < 6 || lines[0][0] != '@')
            throw new FormatException("Firmware header line ('@<id><model>') is missing. Wrong file?");

        string bootId = lines[0].Substring(1, 4).ToUpperInvariant();
        if (!bootId.All(Uri.IsHexDigit)) throw new FormatException($"Bad bootloader id '{bootId}'.");
        string model = lines[0].Substring(5);

        var pages = new List<ushort>();
        var records = new List<HexRecord>();
        bool eof = false;
        foreach (var line in lines.Skip(1))
        {
            if (eof) throw new FormatException("Data after the end-of-file record.");
            if (line[0] == '$')
            {
                if (records.Count > 0) throw new FormatException("Erase command after data records.");
                if (line.Length != 5 || !line.Substring(1).All(Uri.IsHexDigit)) throw new FormatException($"Bad erase line '{line}'.");
                pages.Add(Convert.ToUInt16(line.Substring(1), 16));
            }
            else if (line[0] == ':')
            {
                var hex = line.Substring(1);
                if (hex.Length % 2 != 0 || !hex.All(Uri.IsHexDigit)) throw new FormatException($"Bad hex in '{line}'.");
                var raw = Convert.FromHexString(hex);
                int len = raw[0];
                if (raw.Length != len + 5) throw new FormatException($"Record length mismatch in '{line}'.");
                if (len > 16) throw new FormatException($"Record longer than 16 data bytes: '{line}'.");
                byte sum = 0;
                foreach (var b in raw) sum += b;
                if (sum != 0) throw new FormatException($"Bad checksum in '{line}'.");
                byte type = raw[3];
                if (type == 0x01) { eof = true; continue; }
                if (type != 0x00) throw new FormatException($"Unsupported record type {type:X2} in '{line}'.");
                records.Add(new HexRecord((raw[1] << 8) | raw[2], type, raw[4..^1], raw));
            }
            else throw new FormatException($"Unrecognised line '{line}'.");
        }
        if (!eof) throw new FormatException("Missing end-of-file record.");
        if (pages.Count == 0 || records.Count == 0) throw new FormatException("Firmware has no erase pages or no data.");

        // Every record must land inside a page that is erased first, never over old data.
        var erased = pages.Select(p => p >> 9).ToHashSet();
        foreach (var r in records)
            if (!erased.Contains(r.Address >> 9) || !erased.Contains((r.Address + r.Data.Length - 1) >> 9))
                throw new FormatException($"Record at 0x{r.Address:X4} is outside the erased pages.");

        return new SfmFile(header, bootId, model, pages, records);
    }

    /// <summary>Lowest and highest flash address written by the image.</summary>
    public (int Low, int High) AddressRange =>
        (Records.Min(r => r.Address), Records.Max(r => r.Address + r.Data.Length - 1));
}
