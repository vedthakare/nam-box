import Foundation
import Observation

/// Captures that were opened with this app, from Files, a message or AirDrop. Each goes to the box
/// as soon as the box is in reach.
@MainActor @Observable
final class Inbox {
    private struct Item { var name: String, data: Data }
    struct Note { var text: String, stays: Bool }
    private var items: [Item] = []
    /// What to tell the person, and whether it stays until they have read it.
    private(set) var note: Note?
    var count: Int { items.count }

    func take(_ file: URL) {
        let name = file.lastPathComponent
        let mine = file.startAccessingSecurityScopedResource()
        defer { if mine { file.stopAccessingSecurityScopedResource() } }
        guard file.pathExtension.lowercased() == "nam", let data = try? Data(contentsOf: file) else {
            note = Note(text: "\(name) is not a .nam file this app can open.", stays: true)
            return
        }
        // iOS leaves a copy for this app alone, and nobody else clears it away.
        if file.deletingLastPathComponent().lastPathComponent == "Inbox" { try? FileManager.default.removeItem(at: file) }
        items.append(Item(name: name, data: data))
        note = Note(text: "\(name) goes to the box once it is connected.", stays: true)
    }
    func dismiss() { note = nil }

    /// Runs until everything is on the box, or until cancelled because the way to it changed.
    func send(to box: Address) async {
        while let item = items.first {
            note = Note(text: "Sending \(item.name) to the box\u{2026}", stays: true)
            let refusal: String?
            do { refusal = try await post(item, to: box) } catch {
                if Task.isCancelled { return }
                try? await Task.sleep(for: .seconds(2))
                if Task.isCancelled { return }
                continue // the box went away for a moment
            }
            items.removeFirst()
            note = refusal.map { Note(text: "\(item.name) will not load: \($0)", stays: true) }
                ?? Note(text: "\(item.name) is on the box. Find it in Amps > Yours.", stays: false)
            // Leave the reason up long enough to read before the next file replaces it.
            if refusal != nil, !items.isEmpty { try? await Task.sleep(for: .seconds(4)) }
        }
    }

    /// Returns why the box will not have it, or nil.
    private func post(_ item: Item, to box: Address) async throws -> String? {
        // The same as encodeURIComponent, which the page uses.
        let plain = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.!~*'()")
        guard let key = "file:\(item.name)".addingPercentEncoding(withAllowedCharacters: plain),
              let url = box.url.flatMap({ URL(string: "captures?key=\(key)", relativeTo: $0) }) else { return "its name cannot be used." }
        var ask = URLRequest(url: url, timeoutInterval: 120) // a large one takes a while over Bluetooth
        ask.httpMethod = "POST"
        let (data, answer) = try await URLSession.shared.upload(for: ask, from: item.data)
        if (answer as? HTTPURLResponse)?.statusCode == 200 { return nil }
        let why = String(decoding: data.prefix(300), as: UTF8.self)
        return why.isEmpty ? "the box said no." : why
    }
}
