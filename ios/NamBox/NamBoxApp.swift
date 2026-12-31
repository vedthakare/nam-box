import SwiftUI

@main
struct NamBoxApp: App {
    var body: some Scene {
        WindowGroup {
            Home()
                .preferredColorScheme(.dark)
                .tint(.paper)
        }
    }
}

extension Color {
    static let deep = Color("Deep")
    static let slab = Color(red: 0.118, green: 0.145, blue: 0.173)
    static let paper = Color(red: 0.953, green: 0.965, blue: 0.973)
    static let soft = Color(red: 0.639, green: 0.690, blue: 0.729)
    static let warn = Color(red: 1, green: 0.690, blue: 0.541)
}

/// The box's own screen while it is in reach, and a search for it while it is not.
struct Home: View {
    @State private var finder = BoxFinder()
    @State private var alone = false // playing on the phone, without a box
    @Environment(\.scenePhase) private var phase

    var body: some View {
        ZStack {
            Color.deep.ignoresSafeArea()
            if alone {
                VStack(spacing: 0) {
                    aloneBar
                    AmpScreen(page: .builtIn).ignoresSafeArea(edges: [.bottom, .horizontal])
                }
            } else if let address = finder.found {
                AmpScreen(page: .box(address)).id(address).ignoresSafeArea()
            } else {
                Search(blocked: finder.blocked) { alone = true }
            }
        }
        .animation(.easeOut(duration: 0.25), value: finder.found)
        .task(id: phase) { if phase == .active { await finder.watch() } }
        .onChange(of: finder.found != nil && !alone, initial: true) { _, on in
            UIApplication.shared.isIdleTimerDisabled = on // it sits in the box's dock as a control panel
        }
    }

    private var aloneBar: some View {
        HStack {
            Text(finder.found == nil ? "Playing on this phone" : "Your box is on").foregroundStyle(Color.soft)
            Spacer()
            Button(finder.found == nil ? "Look for the box" : "Use the box") { alone = false }.fontWeight(.semibold)
        }
        .font(.subheadline)
        .padding(.horizontal, 16)
        .frame(minHeight: 44)
        .background(Color.slab.ignoresSafeArea())
    }
}
