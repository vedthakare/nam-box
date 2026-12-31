import SwiftUI

/// What to do while the box is out of reach.
struct Search: View {
    let blocked: Bool
    let playAlone: () -> Void
    @State private var slow = false // whether it is taking long enough to explain

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                Signal().frame(height: 150).padding(.horizontal, -24)
                Text("Looking for your box").font(.largeTitle.bold())
                if blocked { refused } else if slow { steps }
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
        .task {
            try? await Task.sleep(for: .seconds(3))
            withAnimation { slow = true }
        }
    }

    private var steps: some View {
        VStack(alignment: .leading, spacing: 20) {
            step(1, "Turn the box on", "It needs about a minute to start.")
            step(2, "Join its Wi-Fi", "In Settings > Wi-Fi, pick the network that starts with nam-box. The password is only needed the first time.")
            Text("The box has no internet, and it doesn't need any. If your iPhone asks, keep using its Wi-Fi.")
                .foregroundStyle(Color.soft)
        }
        .transition(.opacity)
    }

    private var refused: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Your iPhone is not letting this app reach the box. Turn on Local Network for Nam box in Settings.")
                .foregroundStyle(Color.warn)
            Button("Open Settings") {
                if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
            }
            .fontWeight(.semibold)
            .frame(minHeight: 44)
        }
    }

    private func step(_ number: Int, _ title: String, _ about: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Text("\(number)").foregroundStyle(Color.soft).monospacedDigit()
            VStack(alignment: .leading, spacing: 3) {
                Text(title).fontWeight(.semibold)
                Text(about).foregroundStyle(Color.soft)
            }
        }
        .font(.title3)
        .accessibilityElement(children: .combine)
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
