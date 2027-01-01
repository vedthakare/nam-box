//! An iPhone on a USB cable, through `usbmuxd`, which reaches ports that apps open inside the phone.
//! The box calls the app, because a phone cannot call over this. No network is involved.
//! docs/bluetooth.md describes what follows.

use crate::streams::{carry, Wire};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{sleep, timeout};

/// Where the app listens, inside the phone.
const APP: u16 = 31417;
const LONGEST: usize = 2048;

const RESULT: u32 = 1;
const CONNECT: u32 = 2;
const LISTEN: u32 = 3;
const ADDED: u32 = 4;
const REMOVED: u32 = 5;

/// Call every iPhone that is plugged in, for as long as the program runs.
pub async fn listen(port: u16) {
    // The same setting that usbmuxd's own programs use.
    let place = std::env::var("USBMUXD_SOCKET_ADDRESS").unwrap_or_default();
    let place = PathBuf::from(place.strip_prefix("UNIX:").unwrap_or("/var/run/usbmuxd"));
    loop {
        // usbmuxd only runs while something is plugged in.
        let _ = watch(&place, port).await;
        sleep(Duration::from_secs(1)).await;
    }
}

/// Hear about phones until usbmuxd stops.
async fn watch(place: &PathBuf, port: u16) -> io::Result<()> {
    let mut usbmuxd = UnixStream::connect(place).await?;
    ask(&mut usbmuxd, LISTEN, &[]).await?;
    let mut calls = JoinSet::new();
    let mut phones: HashMap<u32, AbortHandle> = HashMap::new();
    loop {
        let (kind, about) = hear(&mut usbmuxd).await?;
        let Some(&phone) = about.first_chunk() else {
            continue;
        };
        let phone = u32::from_le_bytes(phone);
        let call = match kind {
            ADDED => Some(calls.spawn(call(place.clone(), phone, port))),
            REMOVED => None,
            _ => continue,
        };
        let old = match call {
            Some(call) => phones.insert(phone, call),
            None => phones.remove(&phone),
        };
        if let Some(old) = old {
            old.abort();
        }
    }
}

/// Keep calling the app on one phone. It only answers while it is on the screen.
async fn call(place: PathBuf, phone: u32, port: u16) {
    loop {
        if let Ok(Ok(app)) = timeout(Duration::from_secs(5), dial(&place, phone)).await {
            println!("A phone is connected by cable.");
            talk(app, port).await;
        }
        sleep(Duration::from_secs(1)).await;
    }
}

async fn dial(place: &PathBuf, phone: u32) -> io::Result<UnixStream> {
    let mut app = UnixStream::connect(place).await?;
    // The port is the one number with its high byte first. Two spare bytes follow it.
    let [high, low] = APP.to_be_bytes();
    let whom = [&phone.to_le_bytes()[..], &[high, low, 0, 0]].concat();
    ask(&mut app, CONNECT, &whom).await?;
    match hear(&mut app).await? {
        (RESULT, answer) if answer == [0; 4] => Ok(app),
        _ => Err(io::ErrorKind::ConnectionRefused.into()),
    }
}

async fn talk(app: UnixStream, port: u16) {
    let (mut read, write) = app.into_split();
    let (packets, incoming) = mpsc::channel(16);
    let listening = async {
        while let Ok(length) = read.read_u16_le().await {
            let mut packet = vec![0; length.into()];
            if read.read_exact(&mut packet).await.is_err() || packets.send(packet).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        () = listening => {}
        () = carry(Cable(write), incoming, LONGEST, port) => {}
    }
}

struct Cable(OwnedWriteHalf);

impl Wire for Cable {
    async fn send(&mut self, packet: &[u8]) -> io::Result<()> {
        let length = packet.len() as u16;
        let whole = [&length.to_le_bytes(), packet].concat();
        self.0.write_all(&whole).await
    }
    /// `talk` stops when there is nothing more to read.
    async fn gone(&mut self) {
        std::future::pending().await
    }
}

/// Send usbmuxd a message: its whole length, a version, what it is, a number of our choice.
async fn ask(usbmuxd: &mut UnixStream, kind: u32, about: &[u8]) -> io::Result<()> {
    let length = 16 + about.len() as u32;
    let head = [length, 0, kind, 1].map(u32::to_le_bytes);
    usbmuxd
        .write_all(&[head.as_flattened(), about].concat())
        .await
}

async fn hear(usbmuxd: &mut (impl AsyncRead + Unpin)) -> io::Result<(u32, Vec<u8>)> {
    let mut head = [0; 4];
    for word in &mut head {
        *word = usbmuxd.read_u32_le().await?;
    }
    let [length, _, kind, _] = head;
    let rest = length.checked_sub(16).filter(|rest| *rest < 1 << 16);
    let mut about = vec![0; rest.ok_or(io::ErrorKind::InvalidData)? as usize];
    usbmuxd.read_exact(&mut about).await?;
    Ok((kind, about))
}
