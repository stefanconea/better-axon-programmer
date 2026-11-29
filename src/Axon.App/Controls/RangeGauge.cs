using System;
using System.Globalization;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Data;
using Avalonia.Input;
using Avalonia.Media;

namespace Axon.App.Controls;

/// <summary>
/// Half-circle gauge for the servo's travel: the green arc is the allowed range, the two round handles are the
/// left and right limits (drag them), the small triangle is the centre offset and the needle is the pulse the
/// programmer is driving right now (live telemetry).
/// Angles are measured from straight up: left is negative, right is positive. Range value 250 is drawn at 90 degrees.
/// The drawing scale is only a visual aid; the real unit of the range value is not known.
/// </summary>
public class RangeGauge : Control
{
    public const double ValueAtFullScale = 250;   // drawn at 90 degrees
    private const double MinValue = 10, MaxValue = 250;

    public static readonly StyledProperty<double> LeftRangeProperty =
        AvaloniaProperty.Register<RangeGauge, double>(nameof(LeftRange), 250, defaultBindingMode: BindingMode.TwoWay, coerce: CoerceRange);
    public static readonly StyledProperty<double> RightRangeProperty =
        AvaloniaProperty.Register<RangeGauge, double>(nameof(RightRange), 250, defaultBindingMode: BindingMode.TwoWay, coerce: CoerceRange);
    public static readonly StyledProperty<double> NeutralProperty =
        AvaloniaProperty.Register<RangeGauge, double>(nameof(Neutral), 0, defaultBindingMode: BindingMode.TwoWay);
    public static readonly StyledProperty<double> LivePulseProperty =
        AvaloniaProperty.Register<RangeGauge, double>(nameof(LivePulse), 1500);

    public static readonly StyledProperty<IBrush?> ForegroundProperty =
        AvaloniaProperty.Register<RangeGauge, IBrush?>(nameof(Foreground));
    /// <summary>Text, tick and needle colour; bind it to a theme brush so light and dark themes both work.</summary>
    public IBrush? Foreground { get => GetValue(ForegroundProperty); set => SetValue(ForegroundProperty, value); }

    public double LeftRange { get => GetValue(LeftRangeProperty); set => SetValue(LeftRangeProperty, value); }
    public double RightRange { get => GetValue(RightRangeProperty); set => SetValue(RightRangeProperty, value); }
    public double Neutral { get => GetValue(NeutralProperty); set => SetValue(NeutralProperty, value); }
    /// <summary>Current output pulse in microseconds (500..2500, 1500 is centre).</summary>
    public double LivePulse { get => GetValue(LivePulseProperty); set => SetValue(LivePulseProperty, value); }

    private static double CoerceRange(AvaloniaObject _, double v) => Math.Clamp(v, MinValue, MaxValue);

    static RangeGauge()
    {
        AffectsRender<RangeGauge>(ForegroundProperty, LeftRangeProperty, RightRangeProperty, NeutralProperty, LivePulseProperty, IsEnabledProperty);
        FocusableProperty.OverrideDefaultValue<RangeGauge>(true);
    }

    private enum Handle { None, Left, Right }
    private Handle _drag = Handle.None;
    private Handle _hover = Handle.None;

    // ---- geometry ----------------------------------------------------------------------------

    private Point Centre => new(Bounds.Width / 2, Bounds.Height - 22);
    private double Radius => Math.Max(40, Math.Min(Bounds.Width / 2 - 36, Bounds.Height - 58));
    private static double ToAngle(double value) => value / ValueAtFullScale * 90.0;
    private static double ToValue(double angle) => angle / 90.0 * ValueAtFullScale;

    private static Point OnCircle(Point c, double r, double angleDeg)
    {
        double a = angleDeg * Math.PI / 180.0;
        return new Point(c.X + r * Math.Sin(a), c.Y - r * Math.Cos(a));
    }

    private static StreamGeometry Arc(Point c, double r, double a0, double a1)
    {
        var g = new StreamGeometry();
        using (var s = g.Open())
        {
            s.BeginFigure(OnCircle(c, r, a0), false);
            s.ArcTo(OnCircle(c, r, a1), new Size(r, r), 0, Math.Abs(a1 - a0) > 180,
                a1 > a0 ? SweepDirection.Clockwise : SweepDirection.CounterClockwise);
            s.EndFigure(false);
        }
        return g;
    }

    private Point HandlePoint(Handle h) =>
        OnCircle(Centre, Radius, h == Handle.Left ? -ToAngle(LeftRange) : ToAngle(RightRange));

    // ---- drawing -----------------------------------------------------------------------------

    public override void Render(DrawingContext ctx)
    {
        var c = Centre;
        double r = Radius;
        bool on = IsEnabled;
        var fg = Foreground ?? Brushes.Gray;
        double alpha = on ? 1.0 : 0.45;

        var green = new SolidColorBrush(Color.FromRgb(0x2E, 0xA0, 0x43)) { Opacity = alpha };
        var orange = new SolidColorBrush(Color.FromRgb(0xF2, 0x8C, 0x28)) { Opacity = alpha * 0.55 };
        var accent = new SolidColorBrush(Color.FromRgb(0x1F, 0x6F, 0xEB)) { Opacity = alpha };

        const double thick = 18;
        double aL = ToAngle(LeftRange), aR = ToAngle(RightRange);

        // full track (outside the allowed range): muted orange
        ctx.DrawGeometry(null, new Pen(orange, thick, lineCap: PenLineCap.Flat), Arc(c, r, -90, 90));
        // allowed range: green
        ctx.DrawGeometry(null, new Pen(green, thick, lineCap: PenLineCap.Flat), Arc(c, r, -aL, aR));

        // ticks and labels every 10 degrees
        var tickPen = new Pen(fg, 1) { };
        for (int d = -90; d <= 90; d += 10)
        {
            bool major = d % 30 == 0;
            ctx.DrawLine(new Pen(fg, major ? 1.6 : 1, lineCap: PenLineCap.Round),
                OnCircle(c, r + thick / 2 + 3, d), OnCircle(c, r + thick / 2 + (major ? 11 : 7), d));
            if (major)
            {
                var ft = Text(Math.Abs(d).ToString(CultureInfo.InvariantCulture), 11, fg);
                var p = OnCircle(c, r + thick / 2 + 24, d);
                ctx.DrawText(ft, new Point(p.X - ft.Width / 2, p.Y - ft.Height / 2));
            }
        }

        // centre marker (neutral offset): a small triangle inside the arc, 0.2 degrees per unit (visual only)
        double nAngle = Math.Clamp(Neutral * 0.2, -25, 25);
        var tip = OnCircle(c, r - thick / 2 - 4, nAngle);
        var b1 = OnCircle(c, r - thick / 2 - 18, nAngle - 3.2);
        var b2 = OnCircle(c, r - thick / 2 - 18, nAngle + 3.2);
        var tri = new StreamGeometry();
        using (var s = tri.Open()) { s.BeginFigure(tip, true); s.LineTo(b1); s.LineTo(b2); s.EndFigure(true); }
        ctx.DrawGeometry(accent, null, tri);

        // live needle: output pulse, 1500 = straight up, +-1000 us = +-90 degrees
        double pAngle = Math.Clamp((LivePulse - 1500) / 1000.0 * 90.0, -90, 90);
        var needle = new Pen(fg, 2.4, lineCap: PenLineCap.Round) { };
        ctx.DrawLine(needle, c, OnCircle(c, r - thick / 2 - 22, pAngle));
        ctx.DrawEllipse(fg, null, c, 6, 6);

        // handles
        DrawHandle(ctx, Handle.Left, accent, fg, on);
        DrawHandle(ctx, Handle.Right, accent, fg, on);

        // captions
        var l = Text($"L {LeftRange:0}", 13, fg);
        var rr = Text($"R {RightRange:0}", 13, fg);
        var cn = Text($"Center {Neutral:+0;-0;0}", 12, fg);
        ctx.DrawText(l, new Point(c.X - r - 6 - l.Width / 2, c.Y + 6));
        ctx.DrawText(rr, new Point(c.X + r + 6 - rr.Width / 2, c.Y + 6));
        ctx.DrawText(cn, new Point(c.X - cn.Width / 2, c.Y + 12));
        var out_ = Text($"{LivePulse:0} us", 12, fg);
        ctx.DrawText(out_, new Point(c.X - out_.Width / 2, c.Y - 46));
    }

    private void DrawHandle(DrawingContext ctx, Handle h, IBrush accent, IBrush fg, bool on)
    {
        var p = HandlePoint(h);
        bool active = _drag == h || _hover == h;
        ctx.DrawEllipse(Brushes.White, new Pen(accent, active ? 4 : 3), p, active ? 13 : 11, active ? 13 : 11);
        if (on) ctx.DrawEllipse(accent, null, p, 3.5, 3.5);
    }

    private static FormattedText Text(string s, double size, IBrush brush) =>
        new(s, CultureInfo.CurrentUICulture, FlowDirection.LeftToRight, new Typeface(FontFamily.Default), size, brush);

    // ---- mouse: drag the handles -------------------------------------------------------------

    private Handle HitTest(Point p)
    {
        const double reach = 18;
        double dl = Distance(p, HandlePoint(Handle.Left)), dr = Distance(p, HandlePoint(Handle.Right));
        if (dl <= reach && dl <= dr) return Handle.Left;
        if (dr <= reach) return Handle.Right;
        return Handle.None;
    }

    private static double Distance(Point a, Point b) => Math.Sqrt((a.X - b.X) * (a.X - b.X) + (a.Y - b.Y) * (a.Y - b.Y));

    protected override void OnPointerPressed(PointerPressedEventArgs e)
    {
        base.OnPointerPressed(e);
        if (!IsEnabled) return;
        var h = HitTest(e.GetPosition(this));
        if (h == Handle.None) return;
        _drag = h;
        e.Pointer.Capture(this);
        Focus();
        e.Handled = true;
        InvalidateVisual();
    }

    protected override void OnPointerMoved(PointerEventArgs e)
    {
        base.OnPointerMoved(e);
        var pos = e.GetPosition(this);
        if (_drag == Handle.None)
        {
            var h = IsEnabled ? HitTest(pos) : Handle.None;
            if (h != _hover) { _hover = h; Cursor = h == Handle.None ? Cursor.Default : new Cursor(StandardCursorType.Hand); InvalidateVisual(); }
            return;
        }
        // angle of the pointer around the centre, 0 = straight up
        var c = Centre;
        double angle = Math.Atan2(pos.X - c.X, c.Y - pos.Y) * 180.0 / Math.PI;
        double value = ToValue(_drag == Handle.Left ? -angle : angle);
        if (_drag == Handle.Left) LeftRange = Math.Round(value); else RightRange = Math.Round(value);
        e.Handled = true;
    }

    protected override void OnPointerReleased(PointerReleasedEventArgs e)
    {
        base.OnPointerReleased(e);
        if (_drag == Handle.None) return;
        _drag = Handle.None;
        e.Pointer.Capture(null);
        InvalidateVisual();
    }

    protected override void OnPointerExited(PointerEventArgs e)
    {
        base.OnPointerExited(e);
        if (_hover != Handle.None && _drag == Handle.None) { _hover = Handle.None; InvalidateVisual(); }
    }

    protected override void OnKeyDown(KeyEventArgs e)
    {
        // keyboard: Left/Right arrows change the left range, Up/Down the right range, +/- the centre
        base.OnKeyDown(e);
        if (!IsEnabled) return;
        int step = e.KeyModifiers.HasFlag(KeyModifiers.Shift) ? 10 : 1;
        switch (e.Key)
        {
            case Key.Left: LeftRange += step; break;
            case Key.Right: LeftRange -= step; break;
            case Key.Up: RightRange += step; break;
            case Key.Down: RightRange -= step; break;
            case Key.OemPlus: case Key.Add: Neutral = Math.Min(100, Neutral + step); break;
            case Key.OemMinus: case Key.Subtract: Neutral = Math.Max(-100, Neutral - step); break;
            default: return;
        }
        e.Handled = true;
    }

    protected override Size MeasureOverride(Size availableSize) =>
        new(double.IsInfinity(availableSize.Width) ? 400 : availableSize.Width, 175);
}
