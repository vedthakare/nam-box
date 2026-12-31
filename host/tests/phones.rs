//! Controls the box as a phone would over Bluetooth, with this test in BlueZ's place on a private
//! D-Bus. Needs `dbus-daemon`.
#![cfg(target_os = "linux")]

mod shared;

use shared::{ask, Running};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
use zbus::fdo::ObjectManager;
use zbus::message::Header;
use zbus::zvariant::{ObjectPath, OwnedFd, OwnedObjectPath, OwnedValue, Value};

const PHONE: &str = "/org/bluez/hci0/dev_11_22_33_44_55_66";

/// Says who registered what.
struct Adapter;
struct Manager(Arc<UnboundedSender<(String, String, OwnedObjectPath)>>);
struct Adverts(Arc<UnboundedSender<(String, String, OwnedObjectPath)>>);
struct Agents(Arc<UnboundedSender<(String, String, OwnedObjectPath)>>);
struct Phone;

#[zbus::interface(name = "org.bluez.Adapter1")]
impl Adapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn set_powered(&self, _on: bool) {}
    #[zbus(property)]
    fn pairable(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn set_pairable(&self, _on: bool) {}
    #[zbus(property)]
    fn alias(&self) -> &str {
        "pi"
    }
    #[zbus(property)]
    fn set_alias(&self, _name: String) {}
}

type Settings = HashMap<String, OwnedValue>;
fn note(
    to: &UnboundedSender<(String, String, OwnedObjectPath)>,
    what: &str,
    from: &Header<'_>,
    path: OwnedObjectPath,
) {
    let from = from.sender().unwrap().to_string();
    let _ = to.send((what.into(), from, path));
}

#[zbus::interface(name = "org.bluez.GattManager1")]
impl Manager {
    fn register_application(
        &self,
        #[zbus(header)] from: Header<'_>,
        path: OwnedObjectPath,
        _options: Settings,
    ) {
        note(&self.0, "service", &from, path);
    }
}
#[zbus::interface(name = "org.bluez.LEAdvertisingManager1")]
impl Adverts {
    fn register_advertisement(
        &self,
        #[zbus(header)] from: Header<'_>,
        path: OwnedObjectPath,
        _options: Settings,
    ) {
        note(&self.0, "advert", &from, path);
    }
}
#[zbus::interface(name = "org.bluez.AgentManager1")]
impl Agents {
    fn register_agent(&self, _path: OwnedObjectPath, ability: String) {
        assert_eq!(ability, "NoInputNoOutput");
    }
    fn request_default_agent(&self, #[zbus(header)] from: Header<'_>, path: OwnedObjectPath) {
        note(&self.0, "agent", &from, path);
    }
}
#[zbus::interface(name = "org.bluez.Device1")]
impl Phone {
    #[zbus(property)]
    fn address(&self) -> &str {
        "11:22:33:44:55:66"
    }
    #[zbus(property)]
    fn paired(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn icon(&self) -> &str {
        "phone"
    }
}

const OPEN: u8 = 0;
const DATA: u8 = 1;
const END: u8 = 2;
const RECEIVED: u8 = 3;

/// The phone's end of the characteristic.
struct Link {
    write: UnixStream,
    notify: UnixStream,
    total: u32,
}

impl Link {
    fn send(&mut self, stream: u32, kind: u8, data: &[u8]) {
        let packet = [&stream.to_le_bytes(), &[kind][..], data].concat();
        assert_eq!(self.write.write(&packet).unwrap(), packet.len());
    }
    /// The next packet, or `None` if nothing comes.
    fn hear(&mut self) -> Option<(u32, u8, Vec<u8>)> {
        let mut packet = [0; 600];
        let length = self.notify.read(&mut packet).ok()?;
        assert!((5..=182).contains(&length), "a packet of {length}");
        self.total += length as u32;
        let stream = u32::from_le_bytes(packet[..4].try_into().unwrap());
        Some((stream, packet[4], packet[5..length].to_vec()))
    }
    fn confirm(&mut self) {
        self.send(0, RECEIVED, &self.total.to_le_bytes());
    }
    /// Everything on one stream until it ends.
    fn all(&mut self, stream: u32) -> String {
        let mut all = Vec::new();
        loop {
            let (from, kind, data) = self.hear().expect("the stream did not end");
            self.confirm();
            match (from == stream, kind) {
                (true, END) => return String::from_utf8(all).unwrap(),
                (true, _) => all.extend(data),
                _ => {}
            }
        }
    }
}

fn get(path: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:9\r\nConnection: close\r\n\r\n").into()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_controls_the_box_over_bluetooth() {
    let folder = std::env::temp_dir().join(format!("nam-phones-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("amps")).unwrap();
    std::fs::write(folder.join("page.html"), "<html lang=\"en\">a page").unwrap();
    let amp = "0123456789".repeat(5_000);
    std::fs::write(folder.join("amps/big.json"), &amp).unwrap();
    let (_daemon, bus) = shared::bus(&folder);

    let bluez = zbus::connection::Builder::address(bus.as_str())
        .unwrap()
        .build()
        .await
        .unwrap();
    let (said, mut registered) = unbounded_channel();
    let said = Arc::new(said);
    let server = bluez.object_server();
    let hci = "/org/bluez/hci0";
    server.at("/", ObjectManager).await.unwrap();
    server.at("/org/bluez", Agents(said.clone())).await.unwrap();
    server.at(hci, Adapter).await.unwrap();
    server.at(hci, Manager(said.clone())).await.unwrap();
    server.at(hci, Adverts(said)).await.unwrap();
    bluez.request_name("org.bluez").await.unwrap();

    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let audio = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../engine/tests/fixtures/audio/example.wav"
    );
    let program = Command::new(env!("CARGO_BIN_EXE_nam-host"))
        .args(["--bluetooth", "--port", &port.to_string()])
        .args(["--pretend", audio, "--page"])
        .arg(folder.join("page.html"))
        .arg("--amps")
        .arg(folder.join("amps"))
        .arg("--data")
        .arg(folder.join("data"))
        .env("DBUS_SYSTEM_BUS_ADDRESS", &bus)
        .spawn()
        .unwrap();
    let _program = Running(program);

    let mut paths = HashMap::new();
    let mut owner = String::new();
    while paths.len() < 3 {
        let next = tokio::time::timeout(Duration::from_secs(10), registered.recv());
        let (what, from, path) = next.await.expect("it did not register").unwrap();
        paths.insert(what, path);
        owner = from;
    }

    // What the phone sees.
    let call = |path: &str, interface: &'static str, method: &'static str| {
        (path.to_string(), interface, method)
    };
    let (path, interface, method) = call(
        &paths["service"],
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
    );
    let reply = bluez
        .call_method(
            Some(owner.as_str()),
            path.as_str(),
            Some(interface),
            method,
            &(),
        )
        .await
        .unwrap();
    let objects: HashMap<OwnedObjectPath, HashMap<String, Settings>> =
        reply.body().deserialize().unwrap();
    let gatt = "org.bluez.GattCharacteristic1";
    let (pipe, has) = objects
        .iter()
        .find(|(_, has)| has.contains_key(gatt))
        .unwrap();
    let flags = Vec::<String>::try_from(has[gatt]["Flags"].try_clone().unwrap()).unwrap();
    assert!(flags.contains(&"encrypt-write".into()) && flags.contains(&"encrypt-notify".into()));
    assert!(!flags.contains(&"write".into()) && !flags.contains(&"notify".into()));

    // The first phone may pair. After that nobody may, until somebody asks for it.
    let stranger = ObjectPath::try_from("/org/bluez/hci0/dev_66").unwrap();
    let may_pair = async || {
        let method = "RequestAuthorization";
        let agent = paths["agent"].as_str();
        bluez
            .call_method(
                Some(owner.as_str()),
                agent,
                Some("org.bluez.Agent1"),
                method,
                &stranger,
            )
            .await
    };
    may_pair().await.unwrap();
    server.at(PHONE, Phone).await.unwrap();
    let no = may_pair().await.unwrap_err().to_string();
    assert!(no.contains("org.bluez.Error.Rejected"), "{no}");
    let add = move || ask(port, "POST", "/phones/add", "", "").0;
    assert_eq!(tokio::task::spawn_blocking(add).await.unwrap(), 200);
    may_pair().await.unwrap();

    let connect = async || {
        let phone = Value::from(ObjectPath::try_from(PHONE).unwrap());
        let options = HashMap::from([("device", phone), ("mtu", Value::from(185u16))]);
        let mut ends = Vec::new();
        for method in ["AcquireNotify", "AcquireWrite"] {
            let reply = bluez
                .call_method(
                    Some(owner.as_str()),
                    pipe.as_str(),
                    Some(gatt),
                    method,
                    &options,
                )
                .await
                .unwrap();
            let (fd, mtu): (OwnedFd, u16) = reply.body().deserialize().unwrap();
            assert_eq!(mtu, 185);
            let end = UnixStream::from(std::os::fd::OwnedFd::from(fd));
            end.set_nonblocking(false).unwrap();
            end.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            ends.push(end);
        }
        let write = ends.pop().unwrap();
        Link {
            write,
            notify: ends.pop().unwrap(),
            total: 0,
        }
    };

    let mut link = connect().await;
    let checks = || {
        // Two requests at once, one split in the middle.
        let hello = get("/hello");
        link.send(7, OPEN, &[]);
        link.send(7, DATA, &hello[..9]);
        link.send(7, DATA, &hello[9..]);
        let answer = link.all(7);
        assert!(
            answer.ends_with(r#"{"box":"nam-box","version":1}"#),
            "{answer}"
        );

        // The live connection, and something big that waits until the phone keeps up.
        link.send(8, OPEN, &[]);
        let upgrade =
            "GET /live HTTP/1.1\r\nHost: a:9\r\nOrigin: http://a:9\r\nConnection: Upgrade\r\n\
                       Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                       Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
        for part in upgrade.as_bytes().chunks(177) {
            link.send(8, DATA, part);
        }
        let (stream, _, data) = link.hear().unwrap();
        assert_eq!(stream, 8);
        assert!(data.starts_with(b"HTTP/1.1 101"));
        while link.hear().is_some() {
            link.confirm();
        }
        let before = link.total;
        link.send(9, OPEN, &[]);
        link.send(9, DATA, &get("/amps/big.json"));
        let mut big = Vec::new();
        while let Some((stream, _, data)) = link.hear() {
            if stream == 9 {
                big.extend(data);
            }
        }
        let waiting = link.total - before;
        assert!((8192..8192 + 183).contains(&waiting), "{waiting}");
        link.confirm();
        big.extend(link.all(9).bytes());
        assert!(String::from_utf8(big).unwrap().ends_with(&amp));

        // Nothing answers for a stream that was never opened, or a broken packet.
        link.send(99, DATA, b"lost");
        link.write.write_all(b"?").unwrap();
        link.send(10, OPEN, &[]);
        link.send(10, DATA, &get("/hello"));
        assert!(link.all(10).contains("nam-box"));
    };
    tokio::task::block_in_place(checks);

    // Out of reach, and back.
    drop(link);
    let mut link = connect().await;
    tokio::task::block_in_place(|| {
        link.send(7, OPEN, &[]);
        link.send(7, DATA, &get("/hello"));
        assert!(link.all(7).contains("nam-box"));
    });
    std::fs::remove_dir_all(&folder).unwrap();
}
