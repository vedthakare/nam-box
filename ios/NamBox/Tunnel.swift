import Foundation
import Network

/// Something that carries packets to the box one at a time. Used on `Tunnel.queue` only.
protocol Wire: AnyObject {
    /// The longest packet it takes, in bytes.
    var room: Int { get }
    /// Returns false if it is not ready. It then calls `Tunnel.pump` once it is.
    func send(_ packet: Data) -> Bool
}

/// Lets the page reach the box over Bluetooth or the cable as if the box were on this phone. It listens on
/// 127.0.0.1, and each connection the page makes becomes one stream of packets. The packets are
/// described in docs/bluetooth.md.
final class Tunnel: @unchecked Sendable { // everything happens on `queue`
    static let queue = DispatchQueue(label: "tunnel")
    private let usualPort: NWEndpoint.Port

    private enum Kind: UInt8 { case open, data, end, received }

    private var listener: NWListener?
    private weak var wire: Wire?
    private var streams: [UInt32: NWConnection] = [:]
    private var waiting: [(packet: Data, then: () -> Void)] = []
    private var had: UInt32 = 0  // bytes that came since the wire was joined
    private var told: UInt32 = 0 // how many of them the box knows about

    init(port: NWEndpoint.Port) { usualPort = port }

    /// Something to hear connections from this phone alone.
    static func listener(on port: NWEndpoint.Port) -> NWListener? {
        let how = NWParameters.tcp
        how.allowLocalEndpointReuse = true
        how.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: port)
        return try? NWListener(using: how)
    }

    // MARK: The page's side

    /// Start listening. Returns the port, or nil if the phone allows none.
    func listen() async -> UInt16? {
        await withCheckedContinuation { answer in
            Self.queue.async { self.listen(on: self.usualPort) { answer.resume(returning: $0) } }
        }
    }

    private func listen(on port: NWEndpoint.Port, _ done: @escaping (UInt16?) -> Void) {
        listener?.cancel()
        listener = Self.listener(on: port)
        guard let listener else { return done(nil) }
        var settled = false
        listener.newConnectionHandler = { [weak self] in self?.accept($0) }
        listener.stateUpdateHandler = { [weak self, weak listener] state in
            guard !settled else { return }
            switch state {
            case .ready:
                settled = true
                done(listener?.port?.rawValue)
            case .failed, .cancelled:
                settled = true
                if port == .any || self == nil { done(nil) } else { self?.listen(on: .any, done) }
            default: break
            }
        }
        listener.start(queue: Self.queue)
    }

    func close() {
        Self.queue.async { [self] in
            listener?.cancel()
            listener = nil
        }
    }

    private func accept(_ connection: NWConnection) {
        guard wire != nil else { return connection.cancel() }
        var id = UInt32.random(in: 1...UInt32.max)
        while streams[id] != nil { id = UInt32.random(in: 1...UInt32.max) }
        streams[id] = connection
        connection.stateUpdateHandler = { [weak self] state in
            if case .failed = state { self?.finish(id) }
        }
        connection.start(queue: Self.queue)
        queue(id, .open)
        read(id)
    }

    /// Take a little from the page, and more only once that is on its way, so that streams share
    /// the link and nothing piles up here.
    private func read(_ id: UInt32) {
        guard let connection = streams[id], let wire else { return }
        connection.receive(minimumIncompleteLength: 1, maximumLength: wire.room - 5) { [weak self] data, _, ended, error in
            guard let self, streams[id] === connection else { return }
            let over = ended || error != nil
            let next: () -> Void = { [weak self] in if over { self?.finish(id) } else { self?.read(id) } }
            if let data, !data.isEmpty { queue(id, .data, data, then: next) } else { next() }
        }
    }

    private func finish(_ id: UInt32) {
        guard let connection = streams.removeValue(forKey: id) else { return }
        connection.cancel()
        queue(id, .end)
    }

    // MARK: The box's side

    /// The box can be reached through this now.
    func join(_ wire: Wire) {
        leave()
        self.wire = wire
    }

    /// The box is out of reach. The page notices, and tries again by itself.
    func leave() {
        wire = nil
        waiting = []
        had = 0
        told = 0
        for connection in streams.values { connection.cancel() }
        streams = [:]
    }

    func hear(_ packet: Data) {
        guard wire != nil else { return }
        had &+= UInt32(packet.count)
        if had &- told >= 2048 {
            told = had
            // Ahead of the rest, because the box waits for it.
            waiting.insert((Self.packet(0, .received, Self.bytes(had)), {}), at: 0)
            pump()
        }
        guard packet.count >= 5 else { return }
        let head = [UInt8](packet.prefix(5))
        let id = head[..<4].reversed().reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
        guard let connection = streams[id] else { return } // it may be another phone's
        switch Kind(rawValue: head[4]) {
        case .data:
            connection.send(content: Data(packet.dropFirst(5)), completion: .contentProcessed { _ in })
        case .end:
            streams[id] = nil
            connection.send(content: nil, contentContext: .finalMessage, isComplete: true, completion: .contentProcessed { _ in connection.cancel() })
        default: break
        }
    }

    /// Send what is waiting, for as long as the wire takes it.
    func pump() {
        while let wire, let first = waiting.first, wire.send(first.packet) {
            waiting.removeFirst()
            first.then()
        }
    }

    private func queue(_ id: UInt32, _ kind: Kind, _ data: Data = Data(), then: @escaping () -> Void = {}) {
        waiting.append((Self.packet(id, kind, data), then))
        pump()
    }

    private static func packet(_ id: UInt32, _ kind: Kind, _ data: Data) -> Data {
        bytes(id) + [kind.rawValue] + data
    }
    private static func bytes(_ number: UInt32) -> Data {
        withUnsafeBytes(of: number.littleEndian) { Data($0) }
    }
}
