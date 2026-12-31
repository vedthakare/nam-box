import CoreBluetooth
import Network

/// How it stands with the way to the box that needs no Wi-Fi.
enum LineState: Equatable {
    case off, looking, pairing, up
    /// The iPhone or the box said no to pairing.
    case refused
    /// The box no longer knows this iPhone, but the iPhone still knows the box.
    case forgotten
    case switchedOff, denied, unsupported
}

/// A way to the box that joins the tunnel by itself whenever it can.
protocol Line: AnyObject {
    var tell: (@Sendable (LineState) -> Void)? { get set }
    /// Look for the box from now on. With `anew`, forget the one used before.
    func start(anew: Bool)
    func stop()
}

/// Bluetooth. The iPhone asks to pair the first time, and never again.
final class Radio: NSObject, Line, Wire, @unchecked Sendable { // everything happens on `Tunnel.queue`
    private static let service = CBUUID(string: "6E616D00-B0C5-4D1A-9F3E-5A0C1E7B2D10")
    private static let pipe = CBUUID(string: "6E616D01-B0C5-4D1A-9F3E-5A0C1E7B2D10")

    var tell: (@Sendable (LineState) -> Void)?
    private let tunnel: Tunnel
    private var manager: CBCentralManager?
    private var box: CBPeripheral?
    private var pipe: CBCharacteristic?
    private var wanted = false
    private var asking = false // whether the iPhone may be showing its question about pairing
    private var known: UUID? {
        get { UserDefaults.standard.string(forKey: "bluetooth box").flatMap(UUID.init) }
        set { UserDefaults.standard.set(newValue?.uuidString, forKey: "bluetooth box") }
    }

    init(_ tunnel: Tunnel) { self.tunnel = tunnel }

    func start(anew: Bool) {
        Tunnel.queue.async { [self] in
            if anew { drop(); known = nil }
            guard !wanted || anew else { return }
            wanted = true
            // Making the manager is what makes the iPhone ask about Bluetooth.
            if let manager { centralManagerDidUpdateState(manager) } else { manager = CBCentralManager(delegate: self, queue: Tunnel.queue) }
        }
    }

    func stop() {
        Tunnel.queue.async { [self] in
            drop()
            tell?(.off)
        }
    }

    private func drop() {
        wanted = false
        asking = false
        down()
        if manager?.state == .poweredOn {
            manager?.stopScan()
            if let box { manager?.cancelPeripheralConnection(box) }
        }
        box = nil
    }
    private func give(_ why: LineState) {
        drop()
        tell?(why)
    }
    private func down() {
        pipe = nil
        tunnel.leave()
    }

    private func seek() {
        guard wanted, let manager, manager.state == .poweredOn else { return }
        tell?(.looking)
        if let known, let box = manager.retrievePeripherals(withIdentifiers: [known]).first {
            connect(box) // waits for as long as it takes
        } else if let box = manager.retrieveConnectedPeripherals(withServices: [Self.service]).first {
            connect(box)
        } else {
            manager.scanForPeripherals(withServices: [Self.service])
        }
    }
    private func connect(_ box: CBPeripheral) {
        manager?.stopScan()
        self.box = box
        box.delegate = self
        manager?.connect(box)
    }
    private func tryAgain() {
        Tunnel.queue.asyncAfter(deadline: .now() + 1) { [weak self] in
            guard let self, wanted, box == nil else { return }
            seek()
        }
    }
    /// Something on the way to the box did not work.
    private func failed(_ error: Error?) {
        let wasAsking = asking
        if (error as? CBError)?.code == .peerRemovedPairingInformation { return give(.forgotten) }
        let codes: [CBATTError.Code] = [.insufficientAuthentication, .insufficientAuthorization, .insufficientEncryption]
        if let code = (error as? CBATTError)?.code, codes.contains(code) { return give(.refused) }
        // Asking over and over would only annoy.
        if wasAsking { return give(.refused) }
        down()
        if let box { manager?.cancelPeripheralConnection(box) }
        box = nil
        if wanted { tell?(.looking); tryAgain() }
    }

    // MARK: Wire

    var room: Int { min(512, max(20, box?.maximumWriteValueLength(for: .withoutResponse) ?? 20)) }

    func send(_ packet: Data) -> Bool {
        guard let box, let pipe, box.canSendWriteWithoutResponse else { return false }
        box.writeValue(packet, for: pipe, type: .withoutResponse)
        return true
    }
}

extension Radio: CBCentralManagerDelegate {
    func centralManagerDidUpdateState(_ manager: CBCentralManager) {
        guard wanted else { return }
        switch manager.state {
        case .poweredOn: seek()
        case .poweredOff: lose(.switchedOff)
        case .unauthorized: lose(.denied)
        case .unsupported: lose(.unsupported)
        default: lose(.looking) // it says more in a moment
        }
    }
    private func lose(_ why: LineState) {
        down()
        box = nil
        asking = false
        tell?(why)
    }

    func centralManager(_ manager: CBCentralManager, didDiscover box: CBPeripheral, advertisementData: [String: Any], rssi: NSNumber) {
        if self.box == nil { connect(box) }
    }
    func centralManager(_ manager: CBCentralManager, didConnect box: CBPeripheral) {
        if box == self.box { box.discoverServices([Self.service]) }
    }
    func centralManager(_ manager: CBCentralManager, didFailToConnect box: CBPeripheral, error: Error?) {
        if box == self.box { failed(error) }
    }
    func centralManager(_ manager: CBCentralManager, didDisconnectPeripheral box: CBPeripheral, error: Error?) {
        if box == self.box { failed(error) }
    }
}

extension Radio: CBPeripheralDelegate {
    func peripheral(_ box: CBPeripheral, didDiscoverServices error: Error?) {
        guard box == self.box else { return }
        guard let service = box.services?.first(where: { $0.uuid == Self.service }) else { return failed(error) }
        box.discoverCharacteristics([Self.pipe], for: service)
    }
    func peripheral(_ box: CBPeripheral, didDiscoverCharacteristicsFor service: CBService, error: Error?) {
        guard box == self.box else { return }
        guard let pipe = service.characteristics?.first(where: { $0.uuid == Self.pipe }) else { return failed(error) }
        if known == nil { asking = true; tell?(.pairing) }
        self.pipe = pipe
        box.setNotifyValue(true, for: pipe)
    }
    func peripheral(_ box: CBPeripheral, didUpdateNotificationStateFor pipe: CBCharacteristic, error: Error?) {
        guard box == self.box else { return }
        guard error == nil, pipe.isNotifying else { return failed(error) }
        asking = false
        known = box.identifier
        tunnel.join(self)
        tell?(.up)
    }
    func peripheral(_ box: CBPeripheral, didUpdateValueFor pipe: CBCharacteristic, error: Error?) {
        if box == self.box, let packet = pipe.value { tunnel.hear(packet) }
    }
    func peripheralIsReady(toSendWriteWithoutResponse box: CBPeripheral) {
        tunnel.pump()
    }
    /// The box's program restarted.
    func peripheral(_ box: CBPeripheral, didModifyServices gone: [CBService]) {
        guard box == self.box, gone.contains(where: { $0.uuid == Self.service }) else { return }
        down()
        tell?(.looking)
        box.discoverServices([Self.service])
    }
}

#if DEBUG
/// Stands in for Bluetooth in the simulator, which has none. It carries the same packets over TCP
/// to ios/test/box.js, each after its length in 2 bytes.
final class Cable: Line, Wire, @unchecked Sendable { // everything happens on `Tunnel.queue`
    var tell: (@Sendable (LineState) -> Void)?
    let room = 182 // what an iPhone usually gets
    private let tunnel: Tunnel, place: Address
    private var connection: NWConnection?
    private var busy = false

    init(_ tunnel: Tunnel, to place: Address) { (self.tunnel, self.place) = (tunnel, place) }

    func start(anew: Bool) {
        Tunnel.queue.async { [self] in
            guard connection == nil, let port = NWEndpoint.Port(rawValue: place.port) else { return }
            tell?(.looking)
            let link = NWConnection(host: NWEndpoint.Host(place.host), port: port, using: .tcp)
            connection = link
            link.stateUpdateHandler = { [weak self] state in
                guard let self, connection === link else { return }
                switch state {
                case .ready: tunnel.join(self); tell?(.up); listen(link)
                case .failed, .waiting: lost(link)
                default: break
                }
            }
            link.start(queue: Tunnel.queue)
        }
    }
    func stop() {
        Tunnel.queue.async { [self] in end(); tell?(.off) }
    }
    private func end() {
        connection?.cancel()
        connection = nil
        busy = false
        tunnel.leave()
    }
    private func lost(_ link: NWConnection) {
        guard connection === link else { return }
        end()
        tell?(.looking)
        Tunnel.queue.asyncAfter(deadline: .now() + 1) { [weak self] in self?.start(anew: false) }
    }
    private func listen(_ link: NWConnection) {
        link.receive(minimumIncompleteLength: 2, maximumLength: 2) { [weak self] head, _, _, _ in
            guard let self, let head, head.count == 2 else { self?.lost(link); return }
            let length = Int(head[head.startIndex]) | Int(head[head.startIndex + 1]) << 8
            link.receive(minimumIncompleteLength: length, maximumLength: length) { [weak self] packet, _, _, _ in
                guard let self, let packet, packet.count == length, connection === link else { self?.lost(link); return }
                tunnel.hear(packet)
                listen(link)
            }
        }
    }
    func send(_ packet: Data) -> Bool {
        guard let connection, !busy else { return false }
        busy = true // one at a time, so that waiting for the wire gets used too
        connection.send(content: Data([UInt8(packet.count & 255), UInt8(packet.count >> 8)]) + packet, completion: .contentProcessed { [weak self] _ in
            guard let self, self.connection === connection else { return }
            busy = false
            tunnel.pump()
        })
        return true
    }
}
#endif
