import SwiftUI

/// The Appearance setting (design/STYLE.md, "Look: Paper & Shelf"): Automatic follows the
/// system (Paper in light mode, Night in dark mode), or one of the four looks.
enum AppearanceChoice: String, CaseIterable, Identifiable, Sendable {
    case automatic, paper, night, nordic, glass

    static let storageKey = "appearance"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .automatic: "Automatic"
        default: LookStyle.named(rawValue).label
        }
    }

    var hint: String {
        switch self {
        case .automatic: "Paper in light mode, Night in dark mode"
        case .paper: "Warm paper, terracotta accent"
        case .night: "Dark, easy on the eyes at night"
        case .nordic: "Cool green-grey"
        case .glass: "See-through Liquid Glass"
        }
    }

    /// The look to draw. Glass falls back to Paper when Reduce Transparency is on.
    func look(colorScheme: ColorScheme, reduceTransparency: Bool) -> LookStyle {
        switch self {
        case .automatic: LookStyle.named(colorScheme == .dark ? "night" : "paper")
        case .glass where reduceTransparency: LookStyle.named("paper")
        default: LookStyle.named(rawValue)
        }
    }

    /// The colour scheme the system controls should use, or nil to follow the system.
    var colorScheme: ColorScheme? {
        switch self {
        case .automatic: nil
        default: LookStyle.named(rawValue).dark ? .dark : .light
        }
    }
}

extension EnvironmentValues {
    /// The current look, for views that draw the app's chrome.
    @Entry var look: LookStyle = .fallback
}

extension LookStyle {
    var backgroundColor: Color { Color(hex: background) }
    var surfaceColor: Color { Color(hex: surface) }
    var raisedColor: Color { Color(hex: surfaceRaised) }
    var selectedColor: Color { Color(hex: selected) }
    var textColor: Color { Color(hex: text) }
    var secondaryColor: Color { Color(hex: secondary) }
    var accentColor: Color { Color(hex: accent) }
    var onAccentColor: Color { Color(hex: onAccent) }
    var separatorColor: Color { Color(hex: separator) }
    var trackColor: Color { Color(hex: track) }
    var positiveColor: Color { Color(hex: positive) }
    var colorScheme: ColorScheme { dark ? .dark : .light }
    var coverShadow: Color { dark ? Color.black.opacity(0.45) : Color(hex: "#2b2620").opacity(0.18) }
}

/// Which surface a view sits on (design/STYLE.md, tokens).
enum LookSurface { case surface, raised, selected }

private struct LookSurfaceModifier<S: Shape>: ViewModifier {
    let kind: LookSurface
    let shape: S
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        if look.glass {
            // Real Liquid Glass, lightly tinted with the look's see-through colour.
            content.glassEffect(.regular.tint(color.opacity(kind == .selected ? 0.5 : 0.25)), in: shape)
        } else {
            content.background(color, in: shape)
        }
    }

    private var color: Color {
        switch kind {
        case .surface: look.surfaceColor
        case .raised: look.raisedColor
        case .selected: look.selectedColor
        }
    }
}

extension View {
    /// Fills the view with a surface of the current look; Glass uses Liquid Glass.
    func lookSurface<S: Shape>(_ kind: LookSurface, in shape: S) -> some View {
        modifier(LookSurfaceModifier(kind: kind, shape: shape))
    }

    func lookSurface(_ kind: LookSurface, cornerRadius: CGFloat) -> some View {
        lookSurface(kind, in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
    }
}

/// What everything sits on: the look's background. Glass adds two soft colour fields, so the
/// glass above has something to show through.
struct LookBackground: View {
    @Environment(\.look) private var look

    var body: some View {
        ZStack {
            look.backgroundColor
            if look.glass {
                GeometryReader { geo in
                    Circle().fill(look.accentColor.opacity(0.35))
                        .frame(width: geo.size.width * 0.7)
                        .blur(radius: 90)
                        .position(x: geo.size.width * 0.85, y: geo.size.height * 0.15)
                    Circle().fill(Color(hex: "#3d5a6c").opacity(0.30))
                        .frame(width: geo.size.width * 0.6)
                        .blur(radius: 90)
                        .position(x: geo.size.width * 0.1, y: geo.size.height * 0.8)
                }
            }
        }
        .ignoresSafeArea()
        .accessibilityHidden(true)
    }
}

/// Applies the chosen look to a whole screen: environment, accent and the system controls'
/// light or dark mode.
struct LookRoot<Content: View>: View {
    @AppStorage(AppearanceChoice.storageKey) private var choice: AppearanceChoice = .automatic
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @ViewBuilder let content: () -> Content

    var body: some View {
        let look = choice.look(colorScheme: colorScheme, reduceTransparency: reduceTransparency)
        content()
            .environment(\.look, look)
            .tint(look.accentColor)
            .preferredColorScheme(choice.colorScheme)
    }
}

/// Settings → Appearance: the five choices, each with a small preview of its colours.
struct AppearanceSettingsView: View {
    @AppStorage(AppearanceChoice.storageKey) private var choice: AppearanceChoice = .automatic
    @Environment(\.dismiss) private var dismiss
    @Environment(\.look) private var look
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    ForEach(AppearanceChoice.allCases) { option in
                        Button {
                            choice = option
                        } label: {
                            HStack(spacing: 12) {
                                swatch(option)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(option.label).foregroundStyle(look.textColor)
                                    Text(option.hint).font(.footnote).foregroundStyle(look.secondaryColor)
                                }
                                Spacer()
                                if option == choice {
                                    Image(systemName: "checkmark")
                                        .fontWeight(.semibold)
                                        .foregroundStyle(look.accentColor)
                                }
                            }
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(option == choice ? .isSelected : [])
                        .listRowBackground(look.glass ? nil : look.surfaceColor)
                    }
                } footer: {
                    if choice == .glass && reduceTransparency {
                        Text("Reduce Transparency is on, so Glass shows as Paper.")
                    } else {
                        Text("Books open in a matching page theme until you pick one while reading.")
                    }
                }
                if Updates.possible {
                    Section {
                        Toggle("Check for updates automatically", isOn: Binding(
                            get: { Updates.shared.automatic == true },
                            set: { Updates.shared.automatic = $0 }))
                        .listRowBackground(look.glass ? nil : look.surfaceColor)
                    } header: {
                        Text("Updates")
                    } footer: {
                        Text("Version \(Updates.current). Once a day the app asks GitHub for a newer version (GitHub sees your internet address and the app's version) and tells you when one is out.")
                    }
                }
            }
            .formStyle(.grouped)
            .scrollContentBackground(.hidden)
            .background(LookBackground())
            .navigationTitle("Appearance")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
        #if os(macOS)
        .frame(minWidth: 420, minHeight: 400)
        #endif
    }

    /// Two-tone preview: background with a surface card and an accent dot. Automatic shows
    /// Paper and Night side by side.
    @ViewBuilder private func swatch(_ option: AppearanceChoice) -> some View {
        Group {
            if option == .automatic {
                HStack(spacing: 0) {
                    mini(LookStyle.named("paper"))
                    mini(LookStyle.named("night"))
                }
            } else {
                mini(LookStyle.named(option.rawValue))
            }
        }
        .frame(width: 44, height: 32)
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(look.separatorColor))
        .accessibilityHidden(true)
    }

    private func mini(_ l: LookStyle) -> some View {
        ZStack {
            Color(hex: l.background)
            RoundedRectangle(cornerRadius: 3).fill(Color(hex: l.surface)).padding(5)
            Circle().fill(Color(hex: l.accent)).frame(width: 8, height: 8)
        }
    }
}
