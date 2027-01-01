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
    @State private var inbox = Inbox()
    @State private var alone = false // playing on the phone, without a box
    @State private var loaded: Address? // the box whose screen has arrived
    @Environment(\.scenePhase) private var phase

    var body: some View {
        ZStack {
            Color.deep.ignoresSafeArea()
            if alone {
                VStack(spacing: 0) {
                    aloneBar
                    AmpScreen(page: .builtIn).ignoresSafeArea(edges: [.bottom, .horizontal])
                }
            } else {
                // The page stays put behind the search, so a box that comes back is there at once. It
                // also stays in sight while the way to the box changes, until the next page is in.
                if let address = finder.latest {
                    AmpScreen(page: .box(address), covered: !here) { loaded = address }
                        .ignoresSafeArea()
                }
                if !here {
                    Search(finder: finder) { alone = true }
                        .background(Color.deep.ignoresSafeArea())
                        .transition(.opacity)
                }
            }
        }
        .overlay(alignment: .bottom) { if let note = inbox.note { banner(note.text) } }
        .animation(.easeOut(duration: 0.25), value: here)
        .animation(.easeOut(duration: 0.25), value: inbox.note?.text)
        .onOpenURL { inbox.take($0) }
        .task(id: Errand(box: finder.found, files: inbox.count > 0)) { if let box = finder.found { await inbox.send(to: box) } }
        .task(id: inbox.note?.text) {
            guard inbox.note?.stays == false else { return }
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { inbox.dismiss() }
        }
        #if DEBUG
        // Stands in for a file opened from Files, which the simulator cannot be made to do reliably.
        .task {
            guard let name = UserDefaults.standard.string(forKey: "open") else { return }
            let file = FileManager.default.temporaryDirectory.appending(path: name)
            try? Data("{}".utf8).write(to: file)
            inbox.take(file)
        }
        #endif
        .task(id: phase == .background) { if phase != .background { await finder.watch() } }
        .onChange(of: here && !alone, initial: true) { _, on in
            UIApplication.shared.isIdleTimerDisabled = on // it sits in the box's dock as a control panel
        }
    }

    private struct Errand: Equatable { var box: Address?, files: Bool }

    private func banner(_ text: String) -> some View {
        Button { inbox.dismiss() } label: {
            Text(text).font(.subheadline.weight(.semibold)).foregroundStyle(Color.deep)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: 480, minHeight: 28, alignment: .leading)
                .padding(.horizontal, 16).padding(.vertical, 10)
        }
        .background(Color.paper, in: .rect(cornerRadius: 14))
        .padding(.horizontal, 16).padding(.bottom, 8)
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    private var here: Bool { finder.found != nil && loaded != nil }

    private var aloneBar: some View {
        HStack {
            Text(finder.found == nil ? "Playing on this phone" : "Your box is on").foregroundStyle(Color.soft)
            Spacer()
            Button(finder.found == nil ? "Look for the box" : "Use the box") { loaded = nil; alone = false }.fontWeight(.semibold)
        }
        .font(.subheadline)
        .padding(.horizontal, 16)
        .frame(minHeight: 44)
        .background(Color.slab.ignoresSafeArea())
    }
}
