import Foundation
import Network
import Observation

/// Where a box answers.
struct Address: Hashable {
    var host: String
    var port: UInt16 = 80
    enum Way { case wifi, bluetooth, cable }
    /// Without Wi-Fi this is the phone's own end of a tunnel, with a page of its own to load there.
    var way = Way.wifi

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
    /// Which side has to be updated before the two understand each other again.
    enum Outdated { case app, box }
    /// What the page inside this app speaks. See docs/bluetooth.md.
    private static let version = 1

    private(set) var found: Address? { didSet { latest = found ?? latest } }
    /// Where the box was last seen.
    private(set) var latest: Address?
    /// How it stands with Bluetooth, and with the cable.
    private(set) var line = LineState.off
    private var plugged = LineState.off
    private(set) var outdated: Outdated?
    /// Whether a box was ever paired, so that the app may look for it by itself.
    private(set) var paired = UserDefaults.standard.bool(forKey: "paired") {
        didSet { UserDefaults.standard.set(paired, forKey: "paired") }
    }
    /// Whether to look for the box on Wi-Fi as well. Off until somebody wants it, because looking
    /// makes the iPhone ask about the local network.
    private(set) var wifi = UserDefaults.standard.bool(forKey: "wifi") {
        didSet { UserDefaults.standard.set(wifi, forKey: "wifi") }
    }
    /// Whether the iPhone is refusing this app the local network.
    private(set) var blocked = false

    /// The box's own Wi-Fi first, then its name on a home network. Launching the app with
    /// `-box host:port` looks there instead, for trying it in the simulator.
    private let places: [Address] = UserDefaults.standard.string(forKey: "box").map { [Address($0)] }
        ?? [Address("10.42.0.1"), Address("nam-box.local")]
    private let airTunnel = Tunnel(port: 31416), cableTunnel = Tunnel(port: 31418)
    private let air: Line, plug: Line
    private var airPort: UInt16?
    private var cablePort: UInt16?
    private var trying = false // whether `air` is at work

    init() {
        var air: Line = Radio(airTunnel), plug = Plug(cableTunnel)
        #if DEBUG
        if let place = UserDefaults.standard.string(forKey: "link") { air = Stand(airTunnel, to: Address(place)) }
        // Another port is one where the stand-in box does not look.
        if let port = UserDefaults.standard.string(forKey: "plug").flatMap({ NWEndpoint.Port($0) }) { plug = Plug(cableTunnel, port: port) }
        #endif
        (self.air, self.plug) = (air, plug)
        air.tell = { [weak self] state in Task { @MainActor in self?.hear(state) } }
        plug.tell = { [weak self] state in Task { @MainActor in self?.plugged = state } }
    }

    /// Look for a box nearby. The iPhone asks to pair if it has not met that box yet.
    func pair() {
        outdated = nil
        trying = true
        air.start(anew: true)
    }
    func useWifi() { wifi = true }

    private func hear(_ state: LineState) {
        line = state
        switch state {
        case .up: paired = true
        case .refused, .forgotten: trying = false
        default: break
        }
    }

    private var bluetooth: Address? {
        line == .up ? airPort.map { inside($0, .bluetooth) } : nil
    }
    private var cable: Address? {
        plugged == .up ? cablePort.map { inside($0, .cable) } : nil
    }
    private func inside(_ port: UInt16, _ way: Address.Way) -> Address {
        var here = Address("127.0.0.1:\(port)")
        here.way = way
        return here
    }
    /// The box needs one way at a time, and its one radio has enough to do.
    private func rest() {
        if trying { trying = false; air.stop() }
    }

    /// Runs until cancelled, which happens whenever the app leaves the screen. The iPhone would
    /// stop the app then, and lose whatever the box sends, so every way is let go of properly.
    func watch() async {
        airPort = await airTunnel.listen()
        cablePort = await cableTunnel.listen()
        plug.start(anew: false)
        defer {
            air.stop()
            plug.stop()
            trying = false
            airTunnel.close()
            cableTunnel.close()
        }
        var misses = 0, refusals = 0
        while !Task.isCancelled {
            if let here = found {
                // The cable is the best way there is, so change to it as soon as it is plugged in.
                if here.way != .cable, let cable, fits(cable, await Knock.on(cable)) {
                    if Task.isCancelled { return }
                    found = cable
                    misses = 0
                    rest()
                    continue
                }
                // One lost answer is only the air being busy. The page reconnects by itself then.
                let near = here.way == .wifi ? await Knock.on(here).isBox : here == bluetooth || here == cable
                if Task.isCancelled { return }
                misses = near ? 0 : misses + 1
                if misses >= 3 { found = nil; misses = 0 }
            } else {
                if paired, !trying, line == .off { trying = true; air.start(anew: false) }
                let near = [cable, bluetooth].compactMap { $0 } + (wifi ? places : [])
                let answers = await knock(on: near)
                if Task.isCancelled { return }
                refusals = answers.values.contains(.refused) ? refusals + 1 : 0
                blocked = refusals >= 3 // it also refuses while its own question is on the screen
                found = near.first { fits($0, answers[$0]) }
                if let found, found.way != .bluetooth { rest() }
            }
            try? await Task.sleep(for: .seconds(found == nil || misses > 0 ? 1 : 3))
        }
    }

    /// Over Wi-Fi the page comes from the box, so any box fits. The page in this app may not.
    private func fits(_ place: Address, _ answer: Knock.Answer?) -> Bool {
        guard case .box(let version) = answer else { return false }
        guard place.way != .wifi, version != Self.version else { outdated = nil; return true }
        outdated = version > Self.version ? .app : .box
        return false
    }

    private func knock(on places: [Address]) async -> [Address: Knock.Answer] {
        await withTaskGroup(of: (Address, Knock.Answer).self) { group in
            for place in places { group.addTask { (place, await Knock.on(place)) } }
            var answers: [Address: Knock.Answer] = [:]
            for await (place, answer) in group {
                answers[place] = answer
                if answer.isBox { group.cancelAll(); break }
            }
            return answers
        }
    }
}

/// One `GET /hello`. It uses Network rather than URLSession because only Network says when the
/// iPhone itself is refusing the local network.
final class Knock: @unchecked Sendable { // everything happens on `queue`
    enum Answer: Equatable {
        case box(version: Int), nobody, refused
        var isBox: Bool { if case .box = self { true } else { false } }
    }
    private struct Hello: Decodable { var box: String, version: Int }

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
            // Only the braces matter, whether the answer comes whole or in chunks.
            if heard.starts(with: Data("HTTP/1.1 200".utf8)), let first = heard.firstIndex(of: UInt8(ascii: "{")),
               let last = heard.lastIndex(of: UInt8(ascii: "}")), first < last,
               let hello = try? JSONDecoder().decode(Hello.self, from: Data(heard[first...last])), hello.box == "nam-box" {
                finish(.box(version: hello.version))
            } else if ended || error != nil || heard.count > 4096 {
                finish(.nobody)
            } else {
                listen()
            }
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
