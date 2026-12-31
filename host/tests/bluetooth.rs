//! Pairs with a pretend Bluetooth speaker on a private D-Bus and checks that sound reaches it.
//! The speaker's sound card is ALSA's file plugin. Needs `dbus-daemon`.
#![cfg(target_os = "linux")]

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::fdo::ObjectManager;
use zbus::zvariant::{ObjectPath, OwnedValue};

const DEVICE: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF";

/// Ends a program when the test does.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Default)]
struct Speaker {
    paired: bool,
    connected: bool,
}

struct Adapter(zbus::Connection);

#[zbus::interface(name = "org.bluez.Adapter1")]
impl Adapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn set_powered(&self, _on: bool) {}
    fn set_discovery_filter(&self, _filter: std::collections::HashMap<String, OwnedValue>) {}
    /// The speaker turns up once somebody looks.
    async fn start_discovery(&self) {
        let server = self.0.object_server();
        server.at(DEVICE, Speaker::default()).await.unwrap();
    }
    fn stop_discovery(&self) {}
}

#[zbus::interface(name = "org.bluez.Device1")]
impl Speaker {
    #[zbus(property)]
    fn address(&self) -> &str {
        "AA:BB:CC:DD:EE:FF"
    }
    #[zbus(property)]
    fn alias(&self) -> &str {
        "Party Box"
    }
    #[zbus(property)]
    fn icon(&self) -> &str {
        "audio-headset"
    }
    #[zbus(property)]
    fn paired(&self) -> bool {
        self.paired
    }
    #[zbus(property)]
    fn connected(&self) -> bool {
        self.connected
    }
    #[zbus(property)]
    fn trusted(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn set_trusted(&self, _on: bool) {}
    async fn pair(&mut self) {
        self.paired = true;
    }
    async fn connect(&mut self) -> zbus::fdo::Result<()> {
        if !self.paired {
            return Err(zbus::fdo::Error::Failed("not paired".into()));
        }
        self.connected = true;
        Ok(())
    }
}

struct Agents(Arc<Mutex<Option<String>>>);

#[zbus::interface(name = "org.bluez.AgentManager1")]
impl Agents {
    fn register_agent(&self, _agent: ObjectPath<'_>, ability: String) {
        *self.0.lock().unwrap() = Some(ability);
    }
}

fn ask(port: u16, method: &str, path: &str, extra: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: box\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, body.into())
}

fn outputs(port: u16) -> Value {
    let (_, list) = ask(port, "GET", "/outputs", "", "");
    serde_json::from_str(&list).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_speaker_is_found_paired_and_played_through() {
    let folder = std::env::temp_dir().join(format!("nam-bluetooth-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let heard = folder.join("heard");
    std::fs::write(
        folder.join("asound.conf"),
        format!(
            "pcm.bluealsa {{ @args [ DEV PROFILE ] @args.DEV {{ type string }} \
             @args.PROFILE {{ type string }} \
             type file slave.pcm {{ type null }} file \"{}\" format raw }}\n",
            heard.display()
        ),
    )
    .unwrap();
    std::fs::write(folder.join("page.html"), "<html lang=\"en\">a page").unwrap();

    let config = folder.join("bus.conf");
    std::fs::write(
        &config,
        format!(
            "<busconfig><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context=\"default\">\
             <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/>\
             </policy></busconfig>",
            folder.join("bus").display()
        ),
    )
    .unwrap();
    let mut daemon = Command::new("dbus-daemon")
        .args(["--nofork", "--print-address=1", "--config-file"])
        .arg(&config)
        .stdout(Stdio::piped())
        .spawn()
        .expect("this test needs dbus-daemon");
    let mut bus = String::new();
    let mut said = BufReader::new(daemon.stdout.take().unwrap());
    said.read_line(&mut bus).unwrap();
    let _daemon = Running(daemon);

    let ability = Arc::new(Mutex::new(None));
    let bluez = zbus::connection::Builder::address(bus.trim())
        .unwrap()
        .build()
        .await
        .unwrap();
    let server = bluez.object_server();
    server.at("/", ObjectManager).await.unwrap();
    let agents = Agents(ability.clone());
    server.at("/org/bluez", agents).await.unwrap();
    let adapter = Adapter(bluez.clone());
    server.at("/org/bluez/hci0", adapter).await.unwrap();
    bluez.request_name("org.bluez").await.unwrap();

    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let audio =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/fixtures/audio/example.wav");
    let start = || {
        let program = Command::new(env!("CARGO_BIN_EXE_nam-host"))
            .args(["--port", &port.to_string(), "--pretend"])
            .arg(&audio)
            .arg("--page")
            .arg(folder.join("page.html"))
            .arg("--data")
            .arg(folder.join("data"))
            .env("DBUS_SYSTEM_BUS_ADDRESS", bus.trim())
            .env("ALSA_CONFIG_PATH", folder.join("asound.conf"))
            .spawn()
            .unwrap();
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        Running(program)
    };
    let checks = || {
        let program = start();
        let (status, page) = ask(port, "GET", "/", "", "");
        assert_eq!(
            (status, page.as_str()),
            (200, "<html lang=\"en\" data-box>a page")
        );
        let list = outputs(port);
        assert_eq!(list.as_array().unwrap().len(), 1, "{list}");

        // Another website may not touch anything.
        let foreign = "Origin: http://elsewhere\r\n";
        assert_eq!(ask(port, "POST", "/outputs/scan", foreign, "").0, 403);
        assert_eq!(ask(port, "POST", "/outputs/choose", "", "bt:00:00").0, 422);

        // It is listed as soon as it is found, before the search ends.
        let search = std::thread::spawn(move || ask(port, "POST", "/outputs/scan", "", ""));
        std::thread::sleep(Duration::from_millis(500));
        let speaker = outputs(port)[1].clone();
        assert_eq!(speaker["name"], "Party Box");
        assert_eq!(
            (&speaker["kind"], &speaker["state"]),
            (&"bluetooth".into(), &"found".into())
        );

        let own = "Origin: http://box\r\n";
        let id = speaker["id"].as_str().unwrap();
        let (status, why) = ask(port, "POST", "/outputs/choose", own, id);
        assert_eq!(status, 200, "{why}");
        let speaker = outputs(port)[1].clone();
        assert_eq!(
            (&speaker["state"], &speaker["current"]),
            (&"connected".into(), &true.into())
        );
        assert_eq!(outputs(port)[0]["current"], false);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(search.join().unwrap().0, 200);
        // Let it save which output it was using.
        std::thread::sleep(Duration::from_millis(500));
        drop(program);
        let sound: Vec<i32> = std::fs::read(&heard)
            .unwrap()
            .as_chunks()
            .0
            .iter()
            .map(|b| i32::from_le_bytes(*b))
            .collect();
        assert!(sound.len() > 48_000, "{} samples", sound.len());
        let loud = sound.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!(loud > 1 << 24, "too quiet: {loud}");
        assert!(sound
            .as_chunks()
            .0
            .iter()
            .all(|[left, right]| left == right));

        // Next time it goes back to the speaker by itself.
        let _program = start();
        for _ in 0..100 {
            if outputs(port)[1]["current"] == true {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("it did not go back to the speaker");
    };
    tokio::task::block_in_place(checks);
    assert_eq!(ability.lock().unwrap().as_deref(), Some("NoInputNoOutput"));
    std::fs::remove_dir_all(&folder).unwrap();
}
