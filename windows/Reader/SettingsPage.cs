using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.UI.ViewManagement;

namespace UntitledReader;

/// <summary>The "Settings" screen, opened from the library: the Appearance setting (design/STYLE.md, "Four looks").</summary>
internal sealed class SettingsPage : Grid
{
    private readonly List<(string Key, RadioButton Button)> choices = new();

    /// <param name="appearance">The saved setting: "auto", "paper", "night", "nordic" or "glass".</param>
    public SettingsPage(Palette look, string appearance, UISettings ui, Action<string> choose, Action back,
        bool updatesPossible = false, bool updatesOn = false, Action<bool>? setUpdates = null)
    {
        look.Apply(this);
        Background = Palette.Brush(look.Surface);

        var header = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Margin = new Thickness(20, 16, 20, 8) };
        var backButton = new Button
        {
            Content = new FontIcon { Glyph = "\uE72B", FontSize = 16 },
            Background = new SolidColorBrush(Colors.Transparent),
            BorderThickness = new Thickness(0),
            Foreground = Palette.Brush(look.Text),
            MinWidth = 44,
            MinHeight = 44,
            CornerRadius = new CornerRadius(Palette.ControlRadius),
        };
        AutomationProperties.SetName(backButton, "Library");
        ToolTipService.SetToolTip(backButton, "Library");
        backButton.Click += (_, _) => back();
        look.Focus(backButton);
        header.Children.Add(backButton);
        var title = new TextBlock
        {
            Text = "Settings",
            FontFamily = Palette.Serif,
            FontSize = 30,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = Palette.Brush(look.Text),
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level1);
        header.Children.Add(title);

        var body = new StackPanel { Spacing = 8, Padding = new Thickness(32, 8, 32, 32), MaxWidth = 640, HorizontalAlignment = HorizontalAlignment.Left };
        var section = new TextBlock { Text = "Appearance", FontSize = 15, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = Palette.Brush(look.Text) };
        AutomationProperties.SetHeadingLevel(section, AutomationHeadingLevel.Level2);
        body.Children.Add(section);
        body.Children.Add(new TextBlock
        {
            Text = "Books open in the look's page theme until you pick another while reading.",
            Foreground = Palette.Brush(look.Secondary),
            TextWrapping = TextWrapping.Wrap,
            Margin = new Thickness(0, 0, 0, 8),
        });

        var list = new StackPanel { Spacing = 6 };
        AutomationProperties.SetName(list, "Appearance");
        foreach (var (key, label) in Palette.Choices)
        {
            var description = key switch
            {
                "auto" => "Paper when Windows is light, Night when it's dark",
                "paper" => "Warm paper and ink",
                "night" => "Dark, for reading at night",
                "nordic" => "Cool greens and greys",
                "glass" => Palette.GlassAvailable(ui)
                    ? "See-through, with Windows 11's Mica and Acrylic"
                    : "Needs Windows 11 with transparency effects on; until then it looks like Paper",
                _ => "",
            };
            var b = Choice(look, key, label, description);
            b.IsChecked = key == appearance;
            b.Checked += (_, _) => choose(key);
            choices.Add((key, b));
            list.Children.Add(b);
        }
        body.Children.Add(list);

        if (updatesPossible && setUpdates is not null)
        {
            var upHead = new TextBlock { Text = "Updates", FontSize = 15, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = Palette.Brush(look.Text), Margin = new Thickness(0, 24, 0, 0) };
            AutomationProperties.SetHeadingLevel(upHead, AutomationHeadingLevel.Level2);
            body.Children.Add(upHead);
            var toggle = new CheckBox { Content = "Check for updates automatically", IsChecked = updatesOn, Foreground = Palette.Brush(look.Text) };
            toggle.Checked += (_, _) => setUpdates(true);
            toggle.Unchecked += (_, _) => setUpdates(false);
            body.Children.Add(toggle);
            body.Children.Add(new TextBlock
            {
                Text = $"Version {Updater.CurrentVersion}. Once a day the app asks GitHub for a newer version (GitHub sees your internet address and the app's version). Updates are checked against the app's signature and install when you close the app.",
                Foreground = Palette.Brush(look.Secondary),
                TextWrapping = TextWrapping.Wrap,
            });
        }

        RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        RowDefinitions.Add(new RowDefinition());
        Children.Add(header);
        var scroll = new ScrollViewer { Content = body };
        SetRow(scroll, 1);
        Children.Add(scroll);
    }

    /// <summary>Puts keyboard focus on the chosen look, e.g. after the screen was rebuilt in a new look.</summary>
    public void FocusChoice(string key)
    {
        var b = choices.FirstOrDefault(c => c.Key == key).Button ?? choices.FirstOrDefault().Button;
        b?.Focus(FocusState.Keyboard);
    }

    private static RadioButton Choice(Palette look, string key, string label, string description)
    {
        var row = new Grid { ColumnSpacing = 16 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition());
        var preview = Preview(look, key);
        row.Children.Add(preview);
        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(new TextBlock { Text = label, FontSize = 14, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        text.Children.Add(new TextBlock { Text = description, FontSize = 12, Foreground = Palette.Brush(look.Secondary), TextWrapping = TextWrapping.Wrap });
        SetColumn(text, 1);
        row.Children.Add(text);
        var b = Palette.PillButton(row, label, "Appearance", (rb, on) =>
        {
            // Chosen: a 2 px accent ring and the selected fill; never colour alone (screen
            // readers hear "selected", and the ring changes thickness).
            rb.Background = on ? Palette.Brush(look.Selected) : new SolidColorBrush(Colors.Transparent);
            rb.BorderBrush = Palette.Brush(on ? look.Accent : look.Separator);
            rb.BorderThickness = new Thickness(on ? 2 : 1);
            rb.Foreground = Palette.Brush(on && look.HighContrast ? look.OnAccent : look.Text);
        });
        AutomationProperties.SetHelpText(b, description);
        b.HorizontalAlignment = HorizontalAlignment.Stretch;
        b.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        b.Padding = new Thickness(12, 10, 12, 10);
        b.CornerRadius = new CornerRadius(Palette.CardRadius);
        look.Focus(b);
        return b;
    }

    /// <summary>A small picture of a look: its background, a surface card and an accent bar.</summary>
    private static FrameworkElement Preview(Palette look, string key)
    {
        var grid = new Grid { Width = 72, Height = 48, CornerRadius = new CornerRadius(8), BorderBrush = Palette.Brush(look.Separator), BorderThickness = new Thickness(1) };
        AutomationProperties.SetAccessibilityView(grid, AccessibilityView.Raw);
        if (look.HighContrast) return grid;
        if (key == "auto")
        {
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            grid.ColumnDefinitions.Add(new ColumnDefinition());
            var light = Swatch(LookStyle.Of("paper"));
            var dark = Swatch(LookStyle.Of("night"));
            SetColumn(dark, 1);
            grid.Children.Add(light);
            grid.Children.Add(dark);
            return grid;
        }
        grid.Children.Add(Swatch(LookStyle.Of(key)));
        return grid;
    }

    private static FrameworkElement Swatch(LookStyle s)
    {
        var g = new Grid { Background = Palette.Brush(Palette.Hex(s.Background)) };
        if (s.Glass)
        {
            // A hint of the blurred desktop behind glass.
            g.Background = new LinearGradientBrush
            {
                StartPoint = new Windows.Foundation.Point(0, 0),
                EndPoint = new Windows.Foundation.Point(1, 1),
                GradientStops =
                {
                    new GradientStop { Color = Palette.Hex("#c9b79c"), Offset = 0 },
                    new GradientStop { Color = Palette.Hex(s.Background), Offset = 0.55 },
                    new GradientStop { Color = Palette.Hex("#9fb3c8"), Offset = 1 },
                },
            };
        }
        var card = new Border
        {
            Background = Palette.Brush(Palette.Hex(s.Surface)),
            CornerRadius = new CornerRadius(4),
            Margin = new Thickness(8, 8, 8, 8),
        };
        var bar = new Border
        {
            Background = Palette.Brush(Palette.Hex(s.Accent)),
            CornerRadius = new CornerRadius(2),
            Height = 4,
            Width = 18,
            HorizontalAlignment = HorizontalAlignment.Left,
            VerticalAlignment = VerticalAlignment.Bottom,
            Margin = new Thickness(6, 0, 0, 6),
        };
        card.Child = bar;
        g.Children.Add(card);
        return g;
    }
}
