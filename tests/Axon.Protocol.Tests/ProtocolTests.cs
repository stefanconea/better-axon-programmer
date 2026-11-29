using Axon.Protocol;
using Xunit;

namespace Axon.Protocol.Tests;

public class FrameTests
{
    [Fact]
    public void ReadBlock_matches_captured_request()
    {
        // Captured from the stock program: 04 cd 00 00 3b, zero padded to 64 bytes.
        var f = Frame.Build(Cmd.ReadBlock, 0, 0x3B);
        Assert.Equal(64, f.Length);
        Assert.Equal(new byte[] { 0x04, 0xCD, 0x00, 0x00, 0x3B }, f[..5]);
        Assert.All(f[5..], b => Assert.Equal(0, b));
    }

    [Fact]
    public void Identity_matches_captured_request()
    {
        var f = Frame.Build(Cmd.Identity, 0, 4);
        Assert.Equal(new byte[] { 0x04, 0x8A, 0x00, 0x00, 0x04 }, f[..5]);
    }

    [Fact]
    public void Telemetry_replies_are_recognised_and_skipped()
    {
        var t = new byte[64];
        new byte[] { 0x04, 0x01, 0x00, 0x00, 0xAF, 0x05, 0xD6 }.CopyTo(t, 0);
        Assert.True(Frame.IsTelemetry(t));
        Assert.False(Frame.IsBlockReply(t, 0x3B));
    }

    [Fact]
    public void Block_reply_header_is_matched_by_count()
    {
        var r = new byte[64];
        new byte[] { 0x04, 0x01, 0x00, 0x00, 0x3B }.CopyTo(r, 0);
        Assert.True(Frame.IsBlockReply(r, 0x3B));
        Assert.False(Frame.IsBlockReply(r, 0x2C));
    }

    [Fact]
    public void Too_much_data_is_rejected()
    {
        Assert.Throws<ArgumentException>(() => Frame.Build(Cmd.WriteBlock, 0, 60, new byte[60]));
    }
}

public class ConfigBlockTests
{
    private static ConfigBlock Real() => ConfigBlock.Parse(SimulatedServo.RealMaxMk2Hex);

    [Fact]
    public void Decodes_identity_slots_from_the_real_servo()
    {
        var b = Real();
        Assert.Equal("MAXMK2", b.Model);
        Assert.Equal("0000********", b.Serial);
        Assert.Equal(new DateOnly(2025, 8, 20), b.ManufactureDate);
    }

    [Fact]
    public void Decodes_the_settings_shown_by_the_stock_program()
    {
        var b = Real();
        Assert.Equal(Sensitivity.UltraHigh, b.Sensitivity);
        Assert.Equal(120, b.Damping);
        Assert.Equal(97.3, b.PwmPowerPercent);          // UI showed 97.3%
        Assert.Equal(79, b.OverLoadPercent(1));          // UI: 79 / 45 / 32 %
        Assert.Equal(45, b.OverLoadPercent(2));
        Assert.Equal(32, b.OverLoadPercent(3));
        Assert.Equal(4.0, b.OverLoadSeconds(1));         // UI: 4.0 / 8.0 / 10.5 s
        Assert.Equal(8.0, b.OverLoadSeconds(2));
        Assert.Equal(10.5, b.OverLoadSeconds(3));
        Assert.True(b.Inversion);                        // UI: Inversion on
    }

    [Theory]
    [InlineData(Sensitivity.Low, 0x96)]
    [InlineData(Sensitivity.Medium, 0x64)]
    [InlineData(Sensitivity.High, 0x32)]
    [InlineData(Sensitivity.UltraHigh, 0x19)]
    public void Sensitivity_encoding_matches_captured_writes(Sensitivity s, byte expected)
    {
        var b = Real();
        b.Sensitivity = s;
        Assert.Equal(expected, b.At(0x03));
        // Only that one byte may differ from the original block.
        var diff = Enumerable.Range(0, ConfigBlock.Size).Where(i => b.Raw[i] != Real().Raw[i]).ToList();
        Assert.True(diff.Count <= 1);
    }

    [Fact]
    public void Write_data_is_the_first_44_bytes_and_matches_captured_frame()
    {
        // Captured write frame payload: 3e 78 19 48 f0 ... (bytes 5.. of `04 cb 00 00 2c ...`)
        var d = Real().ToWriteData();
        Assert.Equal(44, d.Length);
        Assert.Equal(new byte[] { 0x3E, 0x78, 0x19, 0x48, 0xF0, 0x2F }, d[..6]);
    }

    [Fact]
    public void Round_trip_preserves_unknown_bytes()
    {
        var b = Real().Clone();
        b.Damping = 100;
        Assert.Equal(100, b.Damping);
        Assert.Equal(Real().Raw.Length, b.Raw.Length);
        Assert.Equal(Real().At(0x15), b.At(0x15));   // flags untouched
    }

    [Fact]
    public void Wrong_size_is_rejected()
    {
        Assert.Throws<ArgumentException>(() => new ConfigBlock(new byte[10]));
    }
}

public class SimulatedServoTests
{
    [Fact]
    public async Task Read_modify_write_read_round_trips_and_counts_flash_writes()
    {
        using var servo = new SimulatedServo();
        var id = await servo.ReadIdentityAsync();
        Assert.Equal("AISV112208", id.Firmware);

        var b = await servo.ReadBlockAsync();
        b.Sensitivity = Sensitivity.Low;
        await servo.WriteBlockAsync(b);

        var again = await servo.ReadBlockAsync();
        Assert.Equal(Sensitivity.Low, again.Sensitivity);
        Assert.Equal(1, servo.WriteCount);
        Assert.Equal("MAXMK2", again.Model);      // read-only area untouched
    }
}

public class PositionTests
{
    [Theory]
    [InlineData(500, "04ab000000" + "01f4")]
    [InlineData(900, "04ab000000" + "0384")]
    [InlineData(1500, "04ab000000" + "05dc")]
    [InlineData(2100, "04ab000000" + "0834")]
    [InlineData(2500, "04ab000000" + "09c4")]
    [InlineData(2313, "04ab000000" + "0909")]   // seen while dragging the stock slider
    public void Pulse_frame_matches_frames_captured_from_the_stock_program(int us, string expectedHead)
    {
        var f = Frame.Build(Cmd.SetPulse, 0, 0, Pulse.ToPayload(us));
        Assert.Equal(64, f.Length);
        Assert.Equal(expectedHead, Convert.ToHexString(f[..7]).ToLowerInvariant());
        Assert.All(f[7..], b => Assert.Equal(0, b));
    }

    [Theory]
    [InlineData(0, 500)]
    [InlineData(499, 500)]
    [InlineData(1500, 1500)]
    [InlineData(2501, 2500)]
    [InlineData(65535, 2500)]
    [InlineData(-10, 500)]
    public void Pulse_is_clamped_to_the_stock_range(int input, int expected)
    {
        Assert.Equal(expected, Pulse.Clamp(input));
        var p = Pulse.ToPayload(input);
        Assert.Equal(expected, (p[0] << 8) | p[1]);
    }

    [Fact]
    public void Pulse_reply_is_recognised_by_value()
    {
        // captured echo for 900 us: 04 01 00 ff 00 03 84
        var r = new byte[64];
        new byte[] { 0x04, 0x01, 0x00, 0xFF, 0x00, 0x03, 0x84 }.CopyTo(r, 0);
        Assert.True(Frame.IsPulseReply(r, 900));
        Assert.False(Frame.IsPulseReply(r, 901));
    }

    [Fact]
    public async Task Simulator_clamps_and_reports_the_value_sent()
    {
        using var servo = new SimulatedServo();
        Assert.Equal(2500, await servo.SetPulseAsync(9999));
        Assert.Equal(2500, servo.CurrentPulse);
        Assert.Equal(1234, await servo.SetPulseAsync(1234));
    }
}

public class HotPlugTests
{
    [Fact]
    public void Identity_replies_are_classified_by_status_byte()
    {
        var ok = new byte[64];       // servo answered (captured)
        new byte[] { 0x04, 0x01, 0x22, 0x22, 0x8A, 0x34, 0x11, 0x22, 0x08 }.CopyTo(ok, 0);
        var none = new byte[64];     // no servo attached (captured)
        new byte[] { 0x04, 0xFA, 0x00, 0x22, 0x8A, 0x00, 0x00, 0x00, 0x00 }.CopyTo(none, 0);

        Assert.True(Frame.IsIdentityResponse(ok));
        Assert.True(Frame.IsIdentityReply(ok));
        Assert.True(Frame.IsIdentityResponse(none));
        Assert.False(Frame.IsIdentityReply(none));
    }

    [Fact]
    public async Task Simulator_reports_no_servo_then_servo_when_plugged()
    {
        using var servo = new SimulatedServo { ServoPresent = false };
        Assert.Null(await servo.TryReadIdentityAsync());
        await Assert.ThrowsAsync<InvalidOperationException>(() => servo.ReadIdentityAsync());

        servo.ServoPresent = true;
        var id = await servo.TryReadIdentityAsync();
        Assert.NotNull(id);
        Assert.Equal("AISV112208", id!.Firmware);
    }
}

public class HandshakeTests
{
    [Fact]
    public void Hello_and_init_frames_match_the_stock_program()
    {
        Assert.Equal("04910000", Convert.ToHexString(Frame.Build(Cmd.Hello)[..4]).ToLowerInvariant());
        Assert.Equal("04b00001", Convert.ToHexString(Frame.Build(Cmd.Init, 1)[..4]).ToLowerInvariant());
    }

    [Fact]
    public void Hello_and_init_replies_are_recognised()
    {
        var hello = new byte[64];   // captured: 04 01 00 00 00 22 00 de 02 b4 ...
        new byte[] { 0x04, 0x01, 0x00, 0x00, 0x00, 0x22, 0x00, 0xDE, 0x02, 0xB4 }.CopyTo(hello, 0);
        var init = new byte[64];    // captured: 04 01 00 00 b0 ...
        new byte[] { 0x04, 0x01, 0x00, 0x00, 0xB0 }.CopyTo(init, 0);
        Assert.True(Frame.IsHelloReply(hello));
        Assert.False(Frame.IsHelloReply(init));
        Assert.True(Frame.IsInitReply(init));
        Assert.False(Frame.IsInitReply(hello));
    }
}

public class PulseSetupTests
{
    [Fact]
    public void Setup_frame_matches_the_stock_frame()
    {
        var f = Pulse.SetupFrame();
        Assert.Equal("04ac000bb805dc09c401f405dc0bb8", Convert.ToHexString(f[..15]).ToLowerInvariant());
        Assert.All(f[15..], b => Assert.Equal(0, b));
    }

    [Fact]
    public void Setup_reply_is_recognised()
    {
        var r = new byte[64];   // captured echo
        new byte[] { 0x04, 0x01, 0x00, 0x0B, 0xB8, 0x05, 0xDC, 0x09, 0xC4 }.CopyTo(r, 0);
        Assert.True(Frame.IsPulseSetupReply(r));
        Assert.False(Frame.IsPulseSetupReply(new byte[64]));
    }
}

public class TelemetryTests
{
    private static byte[] Frame64(string hex) { var f = new byte[64]; Convert.FromHexString(hex.Replace(" ", "")).CopyTo(f, 0); return f; }

    [Theory]
    // captured from the stock program: idle joystick, laptop after 0xAC, laptop after 0xAB 2464 us
    [InlineData("04 01 00 00 af 05 cc 04 1f 03 e4 01 e4 00 21 02 03 07 a0", 1484, ControlSource.Joystick)]
    [InlineData("04 01 00 00 af 05 dc 04 1f 03 e8 01 ba 00 0f 01 03 07 a0", 1500, ControlSource.Laptop)]
    [InlineData("04 01 00 00 af 09 a0 04 1f 03 e8 01 be 00 1e 01 03 07 a1", 2464, ControlSource.Laptop)]
    public void Captured_frames_decode_pulse_and_control_source(string hex, int pulse, ControlSource source)
    {
        Assert.True(Telemetry.TryParse(Frame64(hex), out var t));
        Assert.Equal(pulse, t!.OutputPulseUs);
        Assert.Equal(source, t.Source);
    }

    [Fact]
    public void Non_telemetry_frames_are_rejected()
    {
        Assert.False(Telemetry.TryParse(Frame64("04 01 22 22 8a 34 11 22 08"), out _));
    }

    [Fact]
    public async Task Simulator_joystick_takeover_flow()
    {
        using var servo = new SimulatedServo();
        Assert.Equal(ControlSource.Joystick, (await servo.ReadTelemetryAsync())!.Source);

        await servo.TakeControlAsync();
        var t = (await servo.ReadTelemetryAsync())!;
        Assert.Equal(ControlSource.Laptop, t.Source);
        Assert.Equal(1500, t.OutputPulseUs);

        await servo.SetPulseAsync(2000);
        Assert.Equal(2000, (await servo.ReadTelemetryAsync())!.OutputPulseUs);

        servo.PressJoystick();   // user presses the programmer joystick
        Assert.Equal(ControlSource.Joystick, (await servo.ReadTelemetryAsync())!.Source);
    }

    [Fact]
    public async Task SetPulse_retakes_control_after_the_joystick_took_it_back()
    {
        using var servo = new SimulatedServo();
        await servo.SetPulseAsync(1800);
        Assert.Equal(ControlSource.Laptop, (await servo.ReadTelemetryAsync())!.Source);
        servo.PressJoystick();
        await servo.SetPulseAsync(1200);
        Assert.Equal(ControlSource.Laptop, (await servo.ReadTelemetryAsync())!.Source);
        Assert.Equal(1200, servo.CurrentPulse);
    }
}

public class RangeAndCentreTests
{
    // Block read from a real servo while the stock window showed L 250, R 242, Neutral -2.
    private const string Servo2 =
        "3e781948f02fff78f2faffdcca7352346888dc0a2290feff1200010014001400303030302a2a2a2a2a2a2a2a1408194d41584d4b322a2a2a2a2a2a";

    [Fact]
    public void Decodes_what_the_stock_window_showed()
    {
        var b = ConfigBlock.Parse(Servo2);
        Assert.Equal(250, b.LeftRange);
        Assert.Equal(242, b.RightRange);
        Assert.Equal(-2, b.Neutral);
    }

    [Fact]
    public void First_servo_had_250_250_and_neutral_0()
    {
        var b = ConfigBlock.Parse(SimulatedServo.RealMaxMk2Hex);
        Assert.Equal(250, b.LeftRange);
        Assert.Equal(250, b.RightRange);
        Assert.Equal(0, b.Neutral);
    }

    [Theory]
    [InlineData(0, 0x00, 0x00)]
    [InlineData(-2, 0xFE, 0xFF)]
    [InlineData(1, 0x01, 0x00)]
    [InlineData(100, 0x64, 0x00)]
    [InlineData(-100, 0x9C, 0xFF)]
    public void Neutral_is_a_signed_16_bit_little_endian_value(int value, int lo, int hi)
    {
        var b = ConfigBlock.Parse(Servo2);
        b.Neutral = (short)value;
        Assert.Equal((byte)lo, b.At(0x17));
        Assert.Equal((byte)hi, b.At(0x18));
        Assert.Equal(value, b.Neutral);
    }

    [Theory]
    [InlineData(0, 10)]
    [InlineData(10, 10)]
    [InlineData(123, 123)]
    [InlineData(250, 250)]
    [InlineData(255, 250)]
    public void Ranges_are_clamped_to_the_stock_limits(int input, int expected)
    {
        var b = ConfigBlock.Parse(Servo2);
        b.LeftRange = (byte)input; b.RightRange = (byte)input;
        Assert.Equal(expected, b.LeftRange);
        Assert.Equal(expected, b.RightRange);
    }

    [Fact]
    public void Editing_these_fields_touches_only_their_own_bytes()
    {
        var orig = ConfigBlock.Parse(Servo2);
        var b = orig.Clone();
        b.LeftRange = 100; b.RightRange = 120; b.Neutral = 5;
        var diff = Enumerable.Range(0, ConfigBlock.Size).Where(i => b.Raw[i] != orig.Raw[i]).Select(i => i + 1).ToList();
        Assert.Equal(new[] { 0x09, 0x0A, 0x17, 0x18 }, diff);
    }
}
