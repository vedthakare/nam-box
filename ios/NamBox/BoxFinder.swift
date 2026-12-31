import Foundation
import Network
import Observation

/// Where a box answers.
struct Address: Hashable {
    var host: String
    var port: UInt16 = 80

    init(_ text: String) {
        let parts = text.split(separator: ":", maxSplits: 1)
        host = parts.first.map(String.init) ?? ""
        if parts.count == 2, let port = UInt16(parts[1]) { self.port = port }
    }
    var url: URL? { URL(string: port == 80 ? "http://\(host)/" : "http://\(host):\(port)/") }
}

/// Finds the box, and notices when it goes away. No internet is needed at any point.
@MainActor @Observable
final class BoxFinder {
    private(set) var found: Address? { didSet { latest = found ?? latest } }
    /// Where the box was last seen.
    private(set) var latest: Address?
    /// Whether the iPhone is refusing this app the local network.
    private(set) var blocked = false

    /// The box's own Wi-Fi first, then its name on a home network. Launching the app with
    /// `-box host:port` looks there instead, for trying it in the simulator.
    private let places: [Address] = UserDefaults.standard.string(forKey: "box").map { [Address($0)] }
        ?? [Address("10.42.0.1"), Address("nam-box.local")]

    /// Runs until cancelled, which happens whenever the app leaves the screen.
    func watch() async {
        var misses = 0, refusals = 0
        while !Task.isCancelled {
            if let here = found {
                // One lost answer is only Wi-Fi being Wi-Fi. The page reconnects by itself then.
                misses = await Knock.on(here) == .box ? 0 : misses + 1
                if Task.isCancelled { return }
                if misses >= 3 { found = nil; misses = 0 }
            } else {
                let answers = await knockEverywhere()
                if Task.isCancelled { return }
                found = places.first { answers[$0] == .box }
                // The iPhone also refuses while its own question is still on the screen.
                refusals = answers.values.contains(.refused) ? refusals + 1 : 0
                blocked = refusals >= 3
            }
            try? await Task.sleep(for: .seconds(found == nil || misses > 0 ? 1 : 3))
        }
    }

    private func knockEverywhere() async -> [Address: Knock.Answer] {
        await withTaskGroup(of: (Address, Knock.Answer).self) { group in
            for place in places { group.addTask { (place, await Knock.on(place)) } }
            var answers: [Address: Knock.Answer] = [:]
            for await (place, answer) in group {
                answers[place] = answer
                if answer == .box { group.cancelAll(); break }
            }
            return answers
        }
    }
}

/// One `GET /hello`. It uses Network rather than URLSession because only Network says when the
/// iPhone itself is refusing the local network.
final class Knock: @unchecked Sendable { // everything happens on `queue`
    enum Answer { case box, nobody, refused }

    static func on(_ place: Address) async -> Answer {
        guard let port = NWEndpoint.Port(rawValue: place.port), !place.host.isEmpty else { return .nobody }
        let knock = Knock(place, port)
        return await withTaskCancellationHandler {
            await withCheckedContinuation { knock.start($0) }
        } onCancel: {
            knock.queue.async { knock.finish(.nobody) }
        }
    }

    private let queue = DispatchQueue(label: "knock")
    private let connection: NWConnection
    private let request: Data
    private var heard = Data()
    private var waiting: CheckedContinuation<Answer, Never>?
    private var over = false

    private init(_ place: Address, _ port: NWEndpoint.Port) {
        let how = NWParameters.tcp
        how.prohibitedInterfaceTypes = [.cellular] // the box is never out there
        connection = NWConnection(host: NWEndpoint.Host(place.host), port: port, using: how)
        request = Data("GET /hello HTTP/1.1\r\nHost: \(place.host)\r\nConnection: close\r\n\r\n".utf8)
    }

    private func start(_ continuation: CheckedContinuation<Answer, Never>) {
        queue.async { [self] in
            if over { return continuation.resume(returning: .nobody) }
            waiting = continuation
            connection.stateUpdateHandler = { [weak self] state in
                guard let self else { return }
                switch state {
                case .ready:
                    connection.send(content: request, completion: .idempotent)
                    listen()
                case .failed: finish(.nobody)
                default: break // it keeps trying by itself until the time is up
                }
            }
            connection.start(queue: queue)
            queue.asyncAfter(deadline: .now() + 2) { [self] in
                finish(connection.currentPath?.unsatisfiedReason == .localNetworkDenied ? .refused : .nobody)
            }
        }
    }

    private func listen() {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) { [weak self] data, _, ended, error in
            guard let self else { return }
            heard.append(data ?? Data())
            let text = String(decoding: heard, as: UTF8.self).filter { !$0.isWhitespace }
            if text.hasPrefix("HTTP/1.1200"), text.contains("\"box\":\"nam-box\"") { finish(.box) }
            else if ended || error != nil || heard.count > 4096 { finish(.nobody) }
            else { listen() }
        }
    }

    private func finish(_ answer: Answer) {
        guard !over else { return }
        over = true
        connection.cancel()
        waiting?.resume(returning: answer)
        waiting = nil
    }
}
