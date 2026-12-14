import SwiftUI

extension Color {
    /// A colour from `#rrggbb` or `#rrggbbaa`, as the core gives them.
    init(hex: String) {
        let digits = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        var v = UInt64(digits, radix: 16) ?? 0
        var alpha = 1.0
        if digits.count == 8 {
            alpha = Double(v & 0xff) / 255
            v >>= 8
        }
        self.init(.sRGB, red: Double((v >> 16) & 0xff) / 255, green: Double((v >> 8) & 0xff) / 255,
                  blue: Double(v & 0xff) / 255, opacity: alpha)
    }
}
