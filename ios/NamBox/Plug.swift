import Foundation
import Network

/// The USB cable. The box reaches a port this app listens on inside the phone, so there is nothing
/// to pair and no network involved. It works only while the app is on the screen.
final class Plug: Line, @unchecked Sendable { // everything happens on `Tunnel.queue`
    var tell: (@Sendable (LineState) -> Void)?
    private let tunnel: Tunnel, port: NWEndpoint.Port
    private var listener: NWListener?
    private var cord: Cord?
    private var wanted = false

    init(_ tunnel: Tunnel, port: NWEndpoint.Port = 31417) { (self.tunnel, self.port) = (tunnel, port) }

    func start(anew: Bool) {
        Tunnel.queue.async { [self] in
            guard !wanted else { return }
            wanted = true
            tell?(.looking)
            listen()
        }
    }
    func stop() {
        Tunnel.queue.async { [self] in
            wanted = false
            listener?.cancel()
            listener = nil
            cord?.cut()
            cord = nil
            tell?(.off)
        }
    }

    private func listen() {
        guard wanted else { return }
        listener?.cancel()
        let listener = Tunnel.listener(on: port)
        self.listener = listener
        listener?.newConnectionHandler = { [weak self] in self?.accept($0) }
        listener?.stateUpdateHandler = { [weak self, weak listener] state in
            guard let self, let listener, self.listener === listener, case .failed = state else { return }
            listener.cancel()
            later()
        }
        if let listener { listener.start(queue: Tunnel.queue) } else { later() }
    }
    private func later() {
        Tunnel.queue.asyncAfter(deadline: .now() + 1) { [weak self] in self?.listen() }
    }

    /// The newest connection is the one that works: the box makes another only once it lost the last.
    private func accept(_ connection: NWConnection) {
        cord?.cut()
        cord = Cord(connection, room: 2048, tunnel) { [weak self] up in
            if !up { self?.cord = nil }
            self?.tell?(up ? .up : .looking)
        }
    }
}

/// Packets over a connection, each after its length in 2 bytes.
final class Cord: Wire, @unchecked Sendable { // everything happens on `Tunnel.queue`
    let room: Int
    private let connection: NWConnection, tunnel: Tunnel
    private let changed: (_ up: Bool) -> Void
    private var busy = false
    private var over = false

    /// `changed` is told once it is up, and once when it is lost, but not after `cut`.
    init(_ connection: NWConnection, room: Int, _ tunnel: Tunnel, changed: @escaping (_ up: Bool) -> Void) {
        (self.connection, self.room, self.tunnel, self.changed) = (connection, room, tunnel, changed)
        connection.stateUpdateHandler = { [weak self] state in
            guard let self, !over else { return }
            switch state {
            case .ready:
                tunnel.join(self)
                changed(true)
                listen()
            case .failed, .waiting: lost()
            default: break
            }
        }
        connection.start(queue: Tunnel.queue)
    }

    func cut() {
        guard !over else { return }
        over = true
        connection.cancel()
        tunnel.leave()
    }
    private func lost() {
        guard !over else { return }
        cut()
        changed(false)
    }

    private func listen() {
        connection.receive(minimumIncompleteLength: 2, maximumLength: 2) { [weak self] head, _, _, _ in
            guard let self, !over else { return }
            guard let head, head.count == 2 else { return lost() }
            let length = Int(head[head.startIndex]) | Int(head[head.startIndex + 1]) << 8
            guard length > 0 else { return lost() }
            connection.receive(minimumIncompleteLength: length, maximumLength: length) { [weak self] packet, _, _, _ in
                guard let self, !over else { return }
                guard let packet, packet.count == length else { return lost() }
                tunnel.hear(packet)
                listen()
            }
        }
    }

    func send(_ packet: Data) -> Bool {
        guard !over, !busy else { return false }
        busy = true // one at a time, so that what matters most can go ahead of the rest
        connection.send(content: Data([UInt8(packet.count & 255), UInt8(packet.count >> 8)]) + packet, completion: .contentProcessed { [weak self] _ in
            guard let self, !over else { return }
            busy = false
            tunnel.pump()
        })
        return true
    }
}
