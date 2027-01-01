import SwiftUI

/// What to do while the box is out of reach.
struct Search: View {
    let finder: BoxFinder
    let playAlone: () -> Void
    @State private var slow = false // whether it is taking long enough to explain
    @Environment(\.openURL) private var openURL

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                Signal().frame(height: 150).padding(.horizontal, -24)
                Text(title).font(.largeTitle.bold())
                if let trouble { Text(trouble.text).foregroundStyle(Color.warn).font(.title3) } else { advice }
                if offersPairing { main(finder.paired || trouble != nil ? "Pair again" : "Pair", finder.pair) }
                if trouble?.settings == true { main("Open Settings", settings) }
                if finder.wifi {
                    if slow || !finder.paired { wifi }
                } else if !searching || slow {
                    Button("Use Wi-Fi instead", action: finder.useWifi).fontWeight(.semibold).frame(minHeight: 44)
                }
            }
            .padding(24)
            .frame(maxWidth: 560, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .safeAreaInset(edge: .bottom) {
            Button(action: playAlone) {
                Text("Play without the box").fontWeight(.semibold).frame(maxWidth: 512, minHeight: 50)
            }
            .background(Color.slab, in: .rect(cornerRadius: 14))
            .padding(.horizontal, 24)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
            .background(Color.deep)
        }
        .foregroundStyle(Color.paper)
        .task(id: searching) {
            slow = false
            guard searching else { return }
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { withAnimation { slow = true } }
        }
    }

    private var searching: Bool { finder.paired || finder.wifi || [.looking, .pairing, .up].contains(finder.line) }
    private var title: String { searching ? "Looking for your box" : "Connect your box" }
    private var offersPairing: Bool {
        switch finder.line {
        case .off: !finder.paired
        case .refused, .forgotten: true
        case .looking: finder.paired && slow
        default: false
        }
    }

    /// What is in the way, and whether Settings is the place to fix it.
    private var trouble: (text: String, settings: Bool)? {
        switch finder.outdated {
        case .app: return ("The box is newer than this app. Install the app again from your Mac.", false)
        case .box: return ("This app is newer than the box. Update the box, or use its Wi-Fi.", false)
        case nil: break
        }
        switch finder.line {
        case .refused: return ("Pairing did not work. Tap Pair again and say yes when your iPhone asks. If another phone is already paired, open Live on that phone and tap Pair another phone first.", false)
        case .forgotten: return ("The box has forgotten this iPhone. In Settings > Bluetooth, tap the (i) beside Nam box, then Forget This Device. Then pair again.", false)
        case .switchedOff: return ("Bluetooth is off. Turn it on in Control Center or Settings.", false)
        case .denied: return ("Your iPhone is not letting this app use Bluetooth. Turn it on for Nam box in Settings.", true)
        case .unsupported where !finder.wifi: return ("This device has no Bluetooth that the box can use. Use Wi-Fi instead.", false)
        default: break
        }
        if finder.blocked { return ("Your iPhone is not letting this app reach the box. Turn on Local Network for Nam box in Settings.", true) }
        return nil
    }

    @ViewBuilder private var advice: some View {
        if finder.line == .pairing {
            note("Say yes when your iPhone asks to pair.")
        } else if !searching {
            note("Turn the box on, give it a minute, and hold your iPhone near it. You only pair once. Or plug the iPhone into the box with a USB cable.")
        } else if slow || !finder.paired {
            note(finder.paired ? "Turn the box on. It needs about a minute to start, and then your iPhone connects by itself."
                : "Turn the box on if it is off. It needs about a minute to start.")
        }
    }
    private func note(_ text: String) -> some View {
        Text(text).foregroundStyle(Color.soft).font(.title3)
    }

    private var wifi: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("On Wi-Fi").fontWeight(.semibold)
            Text("In Settings > Wi-Fi, pick the network that starts with nam-box. The password is only needed the first time. The box has no internet, so if your iPhone asks, keep using its Wi-Fi.")
                .foregroundStyle(Color.soft)
        }
        .font(.title3)
        .accessibilityElement(children: .combine)
    }

    private func main(_ name: String, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            Text(name).fontWeight(.bold).foregroundStyle(Color.deep).frame(maxWidth: .infinity, minHeight: 50)
        }
        .background(Color.paper, in: .rect(cornerRadius: 14))
    }
    private func settings() {
        if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
    }
}

/// The amp screen's pipe, with a signal looking for somewhere to go.
private struct Signal: View {
    @Environment(\.accessibilityReduceMotion) private var calm

    var body: some View {
        TimelineView(.animation(paused: calm)) { time in
            let now = calm ? 0.8 : time.date.timeIntervalSinceReferenceDate
            Canvas { pen, size in
                let middle = size.height / 2
                // Narrow at the guitar, wide at the speaker.
                func half(_ x: Double) -> Double {
                    let t = min(1, max(0, (x / size.width - 0.2) / 0.6))
                    return middle * (0.16 + 0.72 * t * t * (3 - 2 * t))
                }
                let steps = Array(stride(from: 0.0, through: size.width, by: 2))
                var pipe = Path()
                pipe.move(to: CGPoint(x: 0, y: middle - half(0)))
                for x in steps { pipe.addLine(to: CGPoint(x: x, y: middle - half(x))) }
                for x in steps.reversed() { pipe.addLine(to: CGPoint(x: x, y: middle + half(x))) }
                pipe.closeSubpath()
                let heat = Gradient(colors: [
                    Color(red: 0.663, green: 0.737, blue: 0.796), Color(red: 0.925, green: 0.259, blue: 0.290),
                    Color(red: 1, green: 0.439, blue: 0.110), Color(red: 1, green: 0.863, blue: 0.361),
                ])
                pen.fill(pipe, with: .linearGradient(heat, startPoint: .zero, endPoint: CGPoint(x: size.width, y: 0)))

                let pulse = (now / 2.4).truncatingRemainder(dividingBy: 1) * 1.6 - 0.3
                var wave = Path()
                for x in steps {
                    let far = (x / size.width - pulse) / 0.16
                    let y = sin(x / 7 - now * 9) * exp(-far * far) * half(x) * 0.85
                    if x == 0 { wave.move(to: CGPoint(x: x, y: middle + y)) } else { wave.addLine(to: CGPoint(x: x, y: middle + y)) }
                }
                pen.stroke(wave, with: .color(Color(red: 0.10, green: 0.05, blue: 0.04)), lineWidth: 2.4)
            }
        }
        .accessibilityHidden(true)
    }
}
