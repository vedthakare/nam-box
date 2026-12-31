//! Phones that control the box over Bluetooth. docs/bluetooth.md describes how they talk.
//!
//! Each phone carries many streams over one characteristic, and each stream becomes a
//! connection to the box's own server. BlueZ hands over a socket for each direction, which keeps
//! packets whole.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long another phone may pair after somebody asks for it.
const WINDOW: Duration = Duration::from_secs(120);

/// Whether another phone may pair now.
#[derive(Default)]
pub struct Door(Mutex<Option<Instant>>);

impl Door {
    pub fn open(&self) {
        *crate::control::held(&self.0) = Some(Instant::now());
    }
    pub fn is_open(&self) -> bool {
        crate::control::held(&self.0).is_some_and(|since| since.elapsed() < WINDOW)
    }
}

#[cfg(target_os = "linux")]
pub use linux::listen;

#[cfg(not(target_os = "linux"))]
pub async fn listen(_door: std::sync::Arc<Door>, _port: u16) {
    eprintln!("Phones can use Bluetooth only on Linux, such as Raspberry Pi OS.");
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Door;
    use crate::bluetooth::{speaker, Objects, ADAPTER, DEVICE};
    use futures_util::StreamExt;
    use std::collections::HashMap;
    use std::io;
    use std::net::Ipv4Addr;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::unix::AsyncFd;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::{mpsc, Mutex};
    use tokio::task::JoinSet;
    use zbus::fdo::{DBusProxy, ObjectManager};
    use zbus::zvariant::{self, ObjectPath, OwnedValue, Value};
    use zbus::{Connection, Proxy};

    const SERVICE: &str = "6e616d00-b0c5-4d1a-9f3e-5a0c1e7b2d10";
    const PIPE: &str = "6e616d01-b0c5-4d1a-9f3e-5a0c1e7b2d10";
    const SERVICE_PATH: &str = "/nambox/phones/service";
    const PIPE_PATH: &str = "/nambox/phones/service/pipe";
    const NAME: &str = "Nam box";

    const OPEN: u8 = 0;
    const DATA: u8 = 1;
    const END: u8 = 2;
    const RECEIVED: u8 = 3;
    const HEADER: usize = 5;
    /// The most BlueZ takes in one piece.
    const LONGEST: usize = 512;
    /// Bytes sent that the phone has not confirmed. More would make knobs feel late.
    const ON_THE_WAY: u32 = 8192;

    /// Let phones connect, for as long as the program runs.
    pub async fn listen(door: Arc<Door>, port: u16) {
        let mut said = String::new();
        loop {
            if let Err(why) = offer(&door, port).await {
                // It may still be starting. Say so once, not every time.
                let why = why.to_string();
                if why != said {
                    eprintln!("Phones cannot use Bluetooth yet: {why}");
                    said = why;
                }
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    /// Offer the service until BlueZ goes away.
    async fn offer(door: &Arc<Door>, port: u16) -> zbus::Result<()> {
        let bus = Connection::system().await?;
        let dbus = DBusProxy::new(&bus).await?;
        let mut owners = dbus
            .receive_name_owner_changed_with_args(&[(0, "org.bluez")])
            .await?;

        let adapter = objects(&bus)
            .await?
            .into_iter()
            .find(|(_, has)| has.contains_key(ADAPTER))
            .ok_or_else(|| zbus::Error::Failure("this box has no Bluetooth".into()))?
            .0;
        let radio = Proxy::new(&bus, "org.bluez", &adapter, ADAPTER).await?;
        radio.set_property("Powered", true).await?;
        // Without this a phone would pair but be forgotten at once. `Agent` turns others away.
        radio.set_property("Pairable", true).await?;
        radio.set_property("Alias", NAME).await?;

        let path = ObjectPath::from_static_str_unchecked;
        let (root, service, pipe) = (path("/nambox/phones"), path(SERVICE_PATH), path(PIPE_PATH));
        let (agent, advert) = (path("/nambox/door"), path("/nambox/advert"));
        let server = bus.object_server();
        server.at(&root, ObjectManager).await?;
        server.at(&service, Service).await?;
        let links = Arc::default();
        server.at(&pipe, Pipe { port, links }).await?;
        server.at(&advert, Advert).await?;
        let door = door.clone();
        server
            .at(
                &agent,
                Agent {
                    door,
                    bus: bus.clone(),
                },
            )
            .await?;

        let agents = "org.bluez.AgentManager1";
        let agents = Proxy::new(&bus, "org.bluez", "/org/bluez", agents).await?;
        let _: () = agents
            .call("RegisterAgent", &(&agent, "NoInputNoOutput"))
            .await?;
        let _: () = agents.call("RequestDefaultAgent", &(&agent,)).await?;
        let none = HashMap::<&str, Value>::new();
        let gatt = Proxy::new(&bus, "org.bluez", &adapter, "org.bluez.GattManager1").await?;
        let _: () = gatt.call("RegisterApplication", &(&root, &none)).await?;
        let adverts = "org.bluez.LEAdvertisingManager1";
        let adverts = Proxy::new(&bus, "org.bluez", &adapter, adverts).await?;
        let _: () = adverts
            .call("RegisterAdvertisement", &(&advert, &none))
            .await?;
        println!("Phones can connect over Bluetooth.");

        // When BlueZ restarts it has forgotten all of this.
        owners.next().await;
        Ok(())
    }

    async fn objects(bus: &Connection) -> zbus::Result<Objects> {
        let manager = "org.freedesktop.DBus.ObjectManager";
        let all = Proxy::new(bus, "org.bluez", "/", manager).await?;
        all.call("GetManagedObjects", &()).await
    }

    /// Decides who may pair.
    struct Agent {
        door: Arc<Door>,
        bus: Connection,
    }

    #[derive(Debug, zbus::DBusError)]
    #[zbus(prefix = "org.bluez.Error")]
    enum No {
        #[zbus(error)]
        ZBus(zbus::Error),
        Rejected(String),
        NotSupported(String),
    }

    impl Agent {
        async fn welcome(&self) -> Result<(), No> {
            if self.door.is_open() {
                return Ok(());
            }
            let taken = objects(&self.bus).await?.into_values().any(|has| {
                has.get(DEVICE).is_some_and(|device| {
                    let paired = device.get("Paired").map(bool::try_from);
                    matches!(paired, Some(Ok(true))) && speaker(device).is_none()
                })
            });
            match taken {
                true => Err(No::Rejected("another phone is paired".into())),
                false => Ok(()),
            }
        }
    }

    #[zbus::interface(name = "org.bluez.Agent1")]
    impl Agent {
        fn release(&self) {}
        async fn request_confirmation(&self, _d: ObjectPath<'_>, _key: u32) -> Result<(), No> {
            self.welcome().await
        }
        async fn request_authorization(&self, _device: ObjectPath<'_>) -> Result<(), No> {
            self.welcome().await
        }
        /// BlueZ only asks this about devices that have paired.
        fn authorize_service(&self, _device: ObjectPath<'_>, _uuid: String) {}
        fn cancel(&self) {}
    }

    struct Advert;

    #[zbus::interface(name = "org.bluez.LEAdvertisement1")]
    impl Advert {
        fn release(&self) {}
        #[zbus(property, name = "Type")]
        fn kind(&self) -> &str {
            "peripheral"
        }
        #[zbus(property, name = "ServiceUUIDs")]
        fn services(&self) -> Vec<&str> {
            vec![SERVICE]
        }
        #[zbus(property)]
        fn local_name(&self) -> &str {
            NAME
        }
    }

    struct Service;

    #[zbus::interface(name = "org.bluez.GattService1")]
    impl Service {
        #[zbus(property, name = "UUID")]
        fn uuid(&self) -> &str {
            SERVICE
        }
        #[zbus(property)]
        fn primary(&self) -> bool {
            true
        }
    }

    /// The one characteristic, and where each connected phone's packets go.
    struct Pipe {
        port: u16,
        links: Arc<Mutex<HashMap<String, mpsc::Sender<Vec<u8>>>>>,
    }

    type Options = HashMap<String, OwnedValue>;

    /// Which phone this is, and the longest packet it takes.
    fn phone(options: &Options) -> Result<(String, u16), No> {
        let device = options.get("device").map(<&ObjectPath>::try_from);
        let mtu = options.get("mtu").map(u16::try_from);
        match (device, mtu) {
            (Some(Ok(device)), Some(Ok(mtu))) if mtu >= 23 => Ok((device.to_string(), mtu)),
            _ => Err(No::NotSupported("BlueZ did not say which phone".into())),
        }
    }

    #[zbus::interface(name = "org.bluez.GattCharacteristic1")]
    impl Pipe {
        #[zbus(property, name = "UUID")]
        fn uuid(&self) -> &str {
            PIPE
        }
        #[zbus(property)]
        fn service(&self) -> ObjectPath<'_> {
            ObjectPath::from_static_str_unchecked(SERVICE_PATH)
        }
        #[zbus(property)]
        fn flags(&self) -> Vec<&str> {
            vec!["encrypt-write", "write-without-response", "encrypt-notify"]
        }
        // BlueZ hands over sockets only if these exist.
        #[zbus(property)]
        fn write_acquired(&self) -> bool {
            false
        }
        #[zbus(property)]
        fn notify_acquired(&self) -> bool {
            false
        }

        /// The phone subscribed. Whatever it was doing before is over.
        async fn acquire_notify(&self, options: Options) -> Result<(zvariant::OwnedFd, u16), No> {
            let (device, mtu) = phone(&options)?;
            let (ours, theirs) = pair().map_err(|e| No::NotSupported(e.to_string()))?;
            let (packets, incoming) = mpsc::channel(16);
            let old = self.links.lock().await.insert(device, packets);
            drop(old); // which ends its task
            let longest = LONGEST.min(usize::from(mtu) - 3);
            tokio::spawn(carry(ours, incoming, longest, self.port));
            Ok((theirs.into(), mtu))
        }

        /// The phone is about to write.
        async fn acquire_write(&self, options: Options) -> Result<(zvariant::OwnedFd, u16), No> {
            let (device, mtu) = phone(&options)?;
            let (ours, theirs) = pair().map_err(|e| No::NotSupported(e.to_string()))?;
            let links = self.links.clone();
            tokio::spawn(async move {
                while let Ok(Some(packet)) = ours.receive().await {
                    let link = links.lock().await.get(&device).cloned();
                    if let Some(link) = link {
                        let _ = link.send(packet).await;
                    }
                }
            });
            Ok((theirs.into(), mtu))
        }
    }

    /// One end of a pair of sockets that keep packets whole.
    struct Packets(AsyncFd<OwnedFd>);

    fn pair() -> io::Result<(Packets, OwnedFd)> {
        let mut fds = [0; 2];
        let kind = libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
        // SAFETY: `fds` has room for the two descriptors, which nothing else owns.
        let (ours, theirs) = unsafe {
            if libc::socketpair(libc::AF_UNIX, kind, 0, fds.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))
        };
        // SAFETY: the descriptor stays the same, and open, for as long as `AsyncFd` holds it.
        Ok((Packets(unsafe { AsyncFd::register(ours) }?), theirs))
    }

    /// What a system call says: how many bytes, or why not.
    fn count(result: isize) -> io::Result<usize> {
        usize::try_from(result).map_err(|_| io::Error::last_os_error())
    }

    impl Packets {
        /// The next packet, or `None` when the other end is closed.
        async fn receive(&self) -> io::Result<Option<Vec<u8>>> {
            let mut packet = vec![0; LONGEST];
            let read = |fd: &AsyncFd<OwnedFd>, packet: &mut [u8]| {
                // SAFETY: the pointer and length are those of `packet`.
                count(unsafe {
                    libc::recv(fd.as_raw_fd(), packet.as_mut_ptr().cast(), packet.len(), 0)
                })
            };
            loop {
                let mut ready = self.0.readable().await?;
                if let Ok(length) = ready.try_io(|fd| read(fd, &mut packet)) {
                    packet.truncate(length?);
                    return Ok((!packet.is_empty()).then_some(packet));
                }
            }
        }
        async fn send(&self, packet: &[u8]) -> io::Result<()> {
            let write = |fd: &AsyncFd<OwnedFd>| {
                // SAFETY: the pointer and length are those of `packet`.
                count(unsafe {
                    libc::send(
                        fd.as_raw_fd(),
                        packet.as_ptr().cast(),
                        packet.len(),
                        libc::MSG_NOSIGNAL,
                    )
                })
            };
            loop {
                let mut ready = self.0.writable().await?;
                if let Ok(sent) = ready.try_io(write) {
                    return sent.map(drop);
                }
            }
        }
    }

    fn packet(stream: u32, kind: u8, data: &[u8]) -> Vec<u8> {
        [&stream.to_le_bytes(), &[kind][..], data].concat()
    }

    /// Carry one phone's streams until it goes. Everything it had open ends with this.
    async fn carry(
        phone: Packets,
        mut incoming: mpsc::Receiver<Vec<u8>>,
        longest: usize,
        port: u16,
    ) {
        // The phone cannot be made to wait here, or a stream waiting to answer could hold up
        // the very packets it needs. The server limits how much it takes.
        let mut streams: HashMap<u32, mpsc::UnboundedSender<Vec<u8>>> = HashMap::new();
        let mut tasks = JoinSet::new();
        let (answer, mut answers) = mpsc::channel::<Vec<u8>>(4);
        let (mut sent, mut received) = (0u32, 0u32);
        loop {
            tokio::select! {
                from_phone = incoming.recv() => {
                    let Some(mut from_phone) = from_phone else { return };
                    let Some((head, data)) = from_phone.split_first_chunk::<HEADER>() else { continue };
                    let [a, b, c, d, kind] = *head;
                    let stream = u32::from_le_bytes([a, b, c, d]);
                    match kind {
                        OPEN => {
                            let (to_box, from_phone) = mpsc::unbounded_channel();
                            streams.insert(stream, to_box);
                            tasks.spawn(join(stream, from_phone, answer.clone(), longest, port));
                        }
                        DATA => if let Some(to_box) = streams.get(&stream) {
                            let _ = to_box.send(from_phone.split_off(HEADER));
                        },
                        END => drop(streams.remove(&stream)),
                        RECEIVED => if let Ok(total) = data.try_into() {
                            received = u32::from_le_bytes(total);
                        },
                        _ => {}
                    }
                }
                Some(packet) = answers.recv(), if sent.wrapping_sub(received) < ON_THE_WAY => {
                    if packet[4] == END {
                        streams.remove(&u32::from_le_bytes([packet[0], packet[1], packet[2], packet[3]]));
                    }
                    if phone.send(&packet).await.is_err() {
                        return;
                    }
                    sent = sent.wrapping_add(packet.len() as u32);
                }
                // The phone never writes here, so anything means that it is gone.
                _ = phone.receive() => return,
                Some(_) = tasks.join_next() => {}
            }
        }
    }

    /// Join one stream to the box's own server.
    async fn join(
        stream: u32,
        mut from_phone: mpsc::UnboundedReceiver<Vec<u8>>,
        to_phone: mpsc::Sender<Vec<u8>>,
        longest: usize,
        port: u16,
    ) {
        if let Ok(mut server) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
            let _ = server.set_nodelay(true);
            let (mut read, mut write) = server.split();
            let there = async {
                while let Some(data) = from_phone.recv().await {
                    if write.write_all(&data).await.is_err() {
                        break;
                    }
                }
            };
            let back = async {
                let mut data = vec![0; longest - HEADER];
                while let Ok(length @ 1..) = read.read(&mut data).await {
                    let packet = packet(stream, DATA, &data[..length]);
                    if to_phone.send(packet).await.is_err() {
                        break;
                    }
                }
            };
            // Whichever side finishes first ends it. The phone's last words are written by then.
            tokio::select! { () = there => {}, () = back => {} }
        }
        let _ = to_phone.send(packet(stream, END, &[])).await;
    }
}

#[cfg(test)]
mod tests {
    use super::Door;

    #[test]
    fn the_door_starts_closed() {
        let door = Door::default();
        assert!(!door.is_open());
        door.open();
        assert!(door.is_open());
    }
}
