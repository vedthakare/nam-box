//! Many connections over one link to a phone. Each stream becomes a connection to the box's own
//! server. docs/bluetooth.md describes the packets.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::Ipv4Addr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

const OPEN: u8 = 0;
const DATA: u8 = 1;
const END: u8 = 2;
const RECEIVED: u8 = 3;
const HEADER: usize = 5;
/// Bytes sent that the phone has not confirmed. More would make knobs feel late.
const ON_THE_WAY: u32 = 8192;

/// Takes packets to a phone.
pub trait Wire: Send {
    fn send(&mut self, packet: &[u8]) -> impl Future<Output = io::Result<()>> + Send;
    /// Returns once the phone is gone, if this is how one finds out.
    fn gone(&mut self) -> impl Future<Output = ()> + Send;
}

fn packet(stream: u32, kind: u8, data: &[u8]) -> Vec<u8> {
    [&stream.to_le_bytes(), &[kind][..], data].concat()
}

/// Carry one phone's streams until it goes. Everything it had open ends with this.
pub async fn carry(
    mut phone: impl Wire,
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
            () = phone.gone() => return,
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
