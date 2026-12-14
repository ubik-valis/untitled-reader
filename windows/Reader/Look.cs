using System.Numerics;
using Microsoft.UI;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using Windows.UI.ViewManagement;
using Color = Windows.UI.Color;

namespace UntitledReader;

/// <summary>
/// The look the window uses now ("Paper &amp; Shelf", design/STYLE.md): the chosen look's colours
/// from the core as brushes, plus what the system allows. Glass gets Mica and Acrylic only on
/// Windows 11 with transparency effects on; otherwise it uses Paper's colours. High contrast
/// uses the system's own colours and leaves the controls to their high-contrast styles.
/// </summary>
internal sealed class Palette
{
    /// <summary>The setting's values: "auto" (the default), then the core's look keys.</summary>
    public static readonly IReadOnlyList<(string Key, string Label)> Choices =
        [("auto", "Automatic"), .. LookStyle.All.Select(l => (l.Key, l.Label))];

    public static readonly FontFamily Serif = new("Georgia, Cambria");

    /// <summary>The look's own tokens (the page theme a book opens in comes from here).</summary>
    public LookStyle Look { get; }
    /// <summary>Mica and Acrylic are on.</summary>
    public bool Glass { get; }
    public bool HighContrast { get; }
    public bool Dark { get; }

    public Color Background { get; }
    public Color Surface { get; }
    public Color SurfaceRaised { get; }
    public Color Selected { get; }
    public Color Text { get; }
    public Color Secondary { get; }
    public Color Accent { get; }
    public Color OnAccent { get; }
    public Color Separator { get; }
    public Color Track { get; }
    public Color Positive { get; }

    private Palette(LookStyle look, bool glass, bool highContrast, UISettings ui)
    {
        Look = look;
        Glass = glass;
        HighContrast = highContrast;
        if (highContrast)
        {
            Color E(UIElementType t) => ui.UIElementColor(t);
            Background = Surface = SurfaceRaised = Track = E(UIElementType.Window);
            Text = Secondary = Separator = Positive = E(UIElementType.WindowText);
            Selected = Accent = E(UIElementType.Highlight);
            OnAccent = E(UIElementType.HighlightText);
            // Dark when the window colour is dark.
            Dark = Background.R + Background.G + Background.B < 3 * 128;
            return;
        }
        // Glass without the system's material: the plain Paper colours.
        var colors = look.Glass && !glass ? LookStyle.Of("paper") : look;
        Dark = colors.Dark;
        Background = Hex(colors.Background);
        Surface = Hex(colors.Surface);
        SurfaceRaised = Hex(colors.SurfaceRaised);
        Selected = Hex(colors.Selected);
        Text = Hex(colors.Text);
        Secondary = Hex(colors.Secondary);
        Accent = Hex(colors.Accent);
        OnAccent = Hex(colors.OnAccent);
        Separator = Hex(colors.Separator);
        Track = Hex(colors.Track);
        Positive = Hex(colors.Positive);
    }

    /// <summary>The look for the "appearance" setting, as the system allows it now.</summary>
    public static Palette Resolve(string appearance, UISettings ui, bool highContrast)
    {
        var key = appearance;
        if (key == "auto" || LookStyle.All.All(l => l.Key != key))
            key = SystemIsDark(ui) ? "night" : "paper";
        var look = LookStyle.Of(key);
        var glass = look.Glass && !highContrast && GlassAvailable(ui);
        return new Palette(look, glass, highContrast, ui);
    }

    /// <summary>Windows is in dark mode (Settings, Personalization, Colors).</summary>
    public static bool SystemIsDark(UISettings ui)
    {
        var bg = ui.GetColorValue(UIColorType.Background);
        return bg.R + bg.G + bg.B < 3 * 128;
    }

    /// <summary>Windows 11 with transparency effects on.</summary>
    public static bool GlassAvailable(UISettings ui)
    {
        try { return MicaController.IsSupported() && ui.AdvancedEffectsEnabled; }
        catch { return false; }
    }

    public static Color Hex(string hex)
    {
        var (r, g, b, a) = ThemeStyle.Rgba(hex);
        return Color.FromArgb(a, r, g, b);
    }

    /// <summary>a moved towards b by t (0 to 1), alpha included.</summary>
    public static Color Mix(Color a, Color b, double t) => Color.FromArgb(
        (byte)Math.Round(a.A + (b.A - a.A) * t), (byte)Math.Round(a.R + (b.R - a.R) * t),
        (byte)Math.Round(a.G + (b.G - a.G) * t), (byte)Math.Round(a.B + (b.B - a.B) * t));

    public static SolidColorBrush Brush(Color c) => new(c);

    public ElementTheme ElementTheme => HighContrast ? ElementTheme.Default : Dark ? ElementTheme.Dark : ElementTheme.Light;

    // Radii (design/STYLE.md, "Shapes and spacing").
    public double WindowRadius => Glass ? 22 : 14;
    public const double CardRadius = 12;
    public const double ControlRadius = 9;
    public double SelectedRadius => Glass ? 18 : 8;
    public const double CoverRadius = 4;

    /// <summary>Behind the title bar and the sidebar.</summary>
    public Brush WindowBrush => Glass ? new SolidColorBrush(Colors.Transparent) : Brush(HighContrast ? Background : SurfaceRaised);

    /// <summary>The sidebar: Acrylic with Glass, else nothing (the window shows through).</summary>
    public Brush SidebarBrush => Glass
        ? new AcrylicBrush { TintColor = Opaque(SurfaceRaised), TintOpacity = SurfaceRaised.A / 255.0, FallbackColor = Hex(LookStyle.Of("paper").SurfaceRaised) }
        : new SolidColorBrush(Colors.Transparent);

    /// <summary>A bar over the page in the page theme's bar colour; Acrylic with Glass.</summary>
    public Brush BarBrush(ThemeStyle theme)
    {
        if (HighContrast) return Brush(Background);
        var bar = Hex(theme.Bar);
        return Glass ? new AcrylicBrush { TintColor = bar, TintOpacity = 0.72, FallbackColor = bar } : Brush(bar);
    }

    private static Color Opaque(Color c) => Color.FromArgb(255, c.R, c.G, c.B);

    /// <summary>
    /// Points the system controls under <paramref name="scope"/> at the look's accent and
    /// selection colours (lightweight styling). Call before the controls are shown; in high
    /// contrast the controls keep the system's colours.
    /// </summary>
    public void Apply(FrameworkElement scope)
    {
        scope.RequestedTheme = ElementTheme;
        if (HighContrast) return;
        var r = scope.Resources;
        var hover = Mix(Accent, Dark ? Colors.White : Colors.Black, 0.12);
        var pressed = Mix(Accent, Dark ? Colors.White : Colors.Black, 0.22);
        void Put(string key, Color c) => r[key] = Brush(c);
        foreach (var (suffix, c) in new[] { ("", Accent), ("PointerOver", hover), ("Pressed", pressed) })
        {
            Put("AccentButtonBackground" + suffix, c);
            Put("AccentButtonForeground" + suffix, OnAccent);
            Put("AccentButtonBorderBrush" + suffix, c);
            Put("RadioButtonOuterEllipseCheckedStroke" + suffix, c);
            Put("RadioButtonOuterEllipseCheckedFill" + suffix, c);
            Put("RadioButtonCheckGlyphFill" + suffix, OnAccent);
            Put("HyperlinkButtonForeground" + suffix, c);
        }
        Put("TextControlBorderBrushFocused", Accent);
        Put("TextControlSelectionHighlightColor", Accent);
    }

    /// <summary>
    /// A two-state pill (sidebar items, the page theme choice, the appearance cards) drawn by the
    /// app so it can take the look's colours; screen readers see a radio button.
    /// </summary>
    public static readonly Style Pill = MakePill();

    private static Style MakePill()
    {
        const string xaml = """
            <ControlTemplate xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
                             xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" TargetType="RadioButton">
              <Grid x:Name="Root" Background="{TemplateBinding Background}" CornerRadius="{TemplateBinding CornerRadius}"
                    BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="{TemplateBinding BorderThickness}">
                <VisualStateManager.VisualStateGroups>
                  <VisualStateGroup x:Name="CommonStates">
                    <VisualState x:Name="Normal" />
                    <VisualState x:Name="PointerOver">
                      <VisualState.Setters><Setter Target="Hover.Opacity" Value="0.07" /></VisualState.Setters>
                    </VisualState>
                    <VisualState x:Name="Pressed">
                      <VisualState.Setters><Setter Target="Hover.Opacity" Value="0.13" /></VisualState.Setters>
                    </VisualState>
                    <VisualState x:Name="Disabled">
                      <VisualState.Setters><Setter Target="Root.Opacity" Value="0.5" /></VisualState.Setters>
                    </VisualState>
                  </VisualStateGroup>
                </VisualStateManager.VisualStateGroups>
                <Border x:Name="Hover" Opacity="0" Background="{TemplateBinding Foreground}" />
                <ContentPresenter Content="{TemplateBinding Content}" ContentTemplate="{TemplateBinding ContentTemplate}"
                                  Foreground="{TemplateBinding Foreground}" Padding="{TemplateBinding Padding}"
                                  HorizontalContentAlignment="{TemplateBinding HorizontalContentAlignment}"
                                  VerticalContentAlignment="{TemplateBinding VerticalContentAlignment}" />
              </Grid>
            </ControlTemplate>
            """;
        var style = new Style(typeof(RadioButton));
        style.Setters.Add(new Setter(Control.TemplateProperty, XamlReader.Load(xaml)));
        style.Setters.Add(new Setter(Control.UseSystemFocusVisualsProperty, true));
        style.Setters.Add(new Setter(FrameworkElement.MinWidthProperty, 0.0));
        style.Setters.Add(new Setter(FrameworkElement.MinHeightProperty, 0.0));
        style.Setters.Add(new Setter(Control.HorizontalContentAlignmentProperty, HorizontalAlignment.Center));
        style.Setters.Add(new Setter(Control.VerticalContentAlignmentProperty, VerticalAlignment.Center));
        style.Setters.Add(new Setter(Control.BorderThicknessProperty, new Thickness(0)));
        return style;
    }

    /// <summary>A pill radio button; <paramref name="paint"/> colours it for checked or not, now and on every change.</summary>
    public static RadioButton PillButton(object content, string name, string group, Action<RadioButton, bool> paint)
    {
        var b = new RadioButton { Style = Pill, Content = content, GroupName = group };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(b, name);
        b.Checked += (_, _) => paint(b, true);
        b.Unchecked += (_, _) => paint(b, false);
        paint(b, false);
        return b;
    }

    /// <summary>Focus rectangles in the look's text colour, so they show on every background.</summary>
    public void Focus(FrameworkElement e)
    {
        if (HighContrast) return;
        e.FocusVisualPrimaryBrush = Brush(Text);
        e.FocusVisualSecondaryBrush = Brush(Opaque(Surface));
    }

    /// <summary>
    /// Puts a soft shadow under a cover: 0 6 14 at 18 % ink (Night: 45 % black). Drawn by the
    /// compositor on a layer just inside the cover, so the cover's rounded corners hide its edges.
    /// </summary>
    public UIElement Shadowed(FrameworkElement cover)
    {
        var grid = new Grid { HorizontalAlignment = cover.HorizontalAlignment, VerticalAlignment = cover.VerticalAlignment };
        if (HighContrast)
        {
            grid.Children.Add(cover);
            return grid;
        }
        var host = new Border { Margin = new Thickness(2), IsHitTestVisible = false };
        grid.Children.Add(host);
        grid.Children.Add(cover);
        try
        {
            var compositor = ElementCompositionPreview.GetElementVisual(host).Compositor;
            var shadow = compositor.CreateDropShadow();
            shadow.BlurRadius = 14;
            shadow.Offset = new Vector3(0, 6, 0);
            shadow.Color = Dark ? Color.FromArgb(115, 0, 0, 0) : Color.FromArgb(46, 0x2b, 0x26, 0x20);
            var sprite = compositor.CreateSpriteVisual();
            sprite.Brush = compositor.CreateColorBrush(Dark ? Colors.Black : Color.FromArgb(255, 0x2b, 0x26, 0x20));
            sprite.Shadow = shadow;
            ElementCompositionPreview.SetElementChildVisual(host, sprite);
            host.SizeChanged += (_, e) => sprite.Size = new Vector2((float)e.NewSize.Width, (float)e.NewSize.Height);
        }
        catch
        {
            // No shadow is fine.
        }
        return grid;
    }

    /// <summary>The plain cover's six colours (design/STYLE.md), picked by the title's UTF-8 bytes.</summary>
    private static readonly string[] PlainCovers = ["#8c3b2e", "#3d5a6c", "#5b6b3a", "#b07a2a", "#6b4a6e", "#2b3a55"];

    public static Color PlainCoverColor(string title)
    {
        var sum = 0L;
        foreach (var b in System.Text.Encoding.UTF8.GetBytes(title)) sum += b;
        return Hex(PlainCovers[sum % PlainCovers.Length]);
    }

    /// <summary>A book's cover at this size: its own picture, or the plain cover with its title in serif.</summary>
    public FrameworkElement Cover(string title, ImageSource? picture, double width, double titleSize)
    {
        var height = width * 1.5;
        var box = new Border
        {
            Width = width,
            Height = height,
            CornerRadius = new CornerRadius(CoverRadius),
            HorizontalAlignment = HorizontalAlignment.Left,
            VerticalAlignment = VerticalAlignment.Top,
        };
        if (HighContrast)
        {
            box.Background = Brush(Background);
            box.BorderBrush = Brush(Text);
            box.BorderThickness = new Thickness(1);
        }
        else
        {
            box.Background = Brush(PlainCoverColor(title));
        }
        box.Padding = new Thickness(width * 0.1, width * 0.14, width * 0.1, width * 0.1);
        box.Child = new TextBlock
        {
            Text = title,
            FontFamily = Serif,
            FontSize = titleSize,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = HighContrast ? Brush(Text) : Brush(Hex("#fbf8f2")),
            TextWrapping = TextWrapping.WrapWholeWords,
            TextTrimming = TextTrimming.WordEllipsis,
            TextAlignment = TextAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Center,
            // Sized to the cover, which doesn't grow with the text size.
            IsTextScaleFactorEnabled = false,
        };
        // The cover is a picture: screen readers hear the title from the card, not twice.
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetAccessibilityView(box.Child, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        if (picture is null) return box;
        // The book's own picture over the plain cover, which shows if the picture can't be read.
        var layers = new Grid { Width = width, Height = height, HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top };
        layers.Children.Add(box);
        layers.Children.Add(new Border
        {
            CornerRadius = new CornerRadius(CoverRadius),
            Background = new ImageBrush { ImageSource = picture, Stretch = Stretch.UniformToFill },
        });
        return layers;
    }

    /// <summary>A thin progress bar in the accent on the track colour.</summary>
    public FrameworkElement Progress(double fraction, double height = 4)
    {
        fraction = Math.Clamp(fraction, 0, 1);
        var grid = new Grid { Height = height, CornerRadius = new CornerRadius(height / 2), Background = Brush(Track) };
        if (HighContrast)
        {
            grid.BorderBrush = Brush(Text);
            grid.BorderThickness = new Thickness(1);
            grid.Height = height + 2;
        }
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(fraction, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1 - fraction, GridUnitType.Star) });
        var fill = new Border { Background = Brush(Accent), CornerRadius = new CornerRadius(height / 2) };
        grid.Children.Add(fill);
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetAccessibilityView(grid, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        return grid;
    }
}
