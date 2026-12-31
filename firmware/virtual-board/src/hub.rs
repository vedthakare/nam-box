//! The USB controller of the pretend board, and the kernel's USB/IP protocol on the other side.
//! See Documentation/usb/usbip_protocol.rst in the Linux source.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::Poll;

use embassy_usb_driver::*;

const SUBMIT: u32 = 1;
const UNLINK: u32 = 2;
const ECONNRESET: i32 = 104;
const EPIPE: i32 = 32;

/// Something the kernel wants done.
struct Request {
    seq: u32,
    input: bool,
    endpoint: u8,
    length: usize,
    setup: [u8; 8],
    data: Vec<u8>,
    /// For sound: where each packet goes, how long it may be, and how long it was.
    packets: Vec<(usize, usize, usize)>,
    done: usize,
}

#[derive(Default)]
struct Control {
    setup: Option<[u8; 8]>,
    data: Vec<u8>,
    at: usize,
    /// The device's answer: whether it accepted.
    answer: Option<bool>,
}

#[derive(Default)]
pub struct Hub {
    queues: HashMap<u8, VecDeque<Request>>,
    control: Control,
    controlling: Option<Request>,
    enabled: HashMap<u8, bool>,
    sizes: HashMap<u8, u16>,
    /// Packets that have arrived and not been read, and those waiting to go.
    arrived: HashMap<u8, VecDeque<Vec<u8>>>,
    armed: HashMap<u8, Vec<u8>>,
    pub replies: Vec<u8>,
    steps: u8,
}

fn word(bytes: &[u8], n: usize) -> u32 {
    u32::from_be_bytes(bytes[n * 4..][..4].try_into().unwrap())
}

impl Hub {
    pub fn take_requests(&mut self, inbox: &mut Vec<u8>) {
        while inbox.len() >= 48 {
            let (command, seq) = (word(inbox, 0), word(inbox, 1));
            if command == UNLINK {
                self.unlink(seq, word(inbox, 5));
                inbox.drain(..48);
                continue;
            }
            assert_eq!(command, SUBMIT);
            let (input, endpoint) = (word(inbox, 3) == 1, word(inbox, 4) as u8);
            let length = word(inbox, 6) as usize;
            let packets = Some(word(inbox, 8)).filter(|&n| n != u32::MAX).unwrap_or(0) as usize;
            let data = if input { 0 } else { length };
            if inbox.len() < 48 + data + packets * 16 {
                return;
            }
            let packet = |n| {
                let at = &inbox[48 + data + n * 16..];
                (word(at, 0) as usize, word(at, 1) as usize, 0)
            };
            let request = Request {
                seq,
                input,
                endpoint: endpoint | if input { 0x80 } else { 0 },
                length,
                setup: inbox[40..48].try_into().unwrap(),
                data: inbox[48..48 + data].to_vec(),
                packets: (0..packets).map(packet).collect(),
                done: 0,
            };
            inbox.drain(..48 + data + packets * 16);
            self.queues
                .entry(if endpoint == 0 { 0 } else { request.endpoint })
                .or_default()
                .push_back(request);
        }
        self.control();
        self.bulk();
    }

    fn unlink(&mut self, seq: u32, target: u32) {
        let mut found = false;
        for queue in self.queues.values_mut() {
            queue.retain(|r| r.seq != target || std::mem::replace(&mut found, true));
        }
        if self.controlling.as_ref().is_some_and(|r| r.seq == target) {
            self.controlling = None;
            found = true;
        }
        let status = if found { -ECONNRESET } else { 0 };
        for value in [4, seq, 0, 0, 0, status as u32, 0, 0, 0, 0, 0, 0] {
            self.replies.extend(value.to_be_bytes());
        }
    }

    fn reply(&mut self, mut request: Request, status: i32, data: Vec<u8>) {
        let length = if request.input { data.len() } else { request.length };
        let packets = std::mem::take(&mut request.packets);
        let head = [
            3,
            request.seq,
            0,
            0,
            0,
            status as u32,
            length as u32,
            0,
            packets.len() as u32,
            0,
            0,
            0,
        ];
        self.replies.extend(head.iter().flat_map(|v| v.to_be_bytes()));
        if request.input {
            self.replies.extend(data);
        }
        for (at, size, actual) in packets {
            for value in [at, size, actual, 0] {
                self.replies.extend((value as u32).to_be_bytes());
            }
        }
    }

    /// Move control requests along.
    fn control(&mut self) {
        if let Some(accepted) = self.control.answer {
            let Some(request) = self.controlling.take() else {
                // Our own first request, or one that was unlinked.
                self.control = Control::default();
                return;
            };
            let mut data = std::mem::take(&mut self.control.data);
            data.truncate(request.length);
            self.control = Control::default();
            self.reply(request, if accepted { 0 } else { -EPIPE }, data);
        }
        if self.controlling.is_none() && self.control.setup.is_none() && self.steps == 3 {
            if let Some(mut request) = self.queues.get_mut(&0).and_then(VecDeque::pop_front) {
                let data = if request.setup[0] & 0x80 == 0 {
                    std::mem::take(&mut request.data)
                } else {
                    vec![]
                };
                self.control = Control {
                    setup: Some(request.setup),
                    data,
                    ..Default::default()
                };
                self.controlling = Some(request);
            }
        }
    }

    /// Move MIDI along.
    fn bulk(&mut self) {
        let ready: Vec<u8> = self
            .queues
            .iter()
            .filter(|(&n, q)| n != 0 && q.front().is_some_and(|r| r.packets.is_empty()))
            .map(|(&n, _)| n)
            .collect();
        for n in ready {
            if n & 0x80 == 0 {
                let mut request = self.queues.get_mut(&n).unwrap().pop_front().unwrap();
                let arrived = self.arrived.entry(n).or_default();
                arrived.extend(request.data.chunks(64).map(<[u8]>::to_vec));
                request.data.clear();
                self.reply(request, 0, vec![]);
            } else if let Some(data) = self.armed.remove(&n) {
                let request = self.queues.get_mut(&n).unwrap().pop_front().unwrap();
                self.reply(request, 0, data);
            }
        }
    }

    /// One millisecond of USB: each sound endpoint carries one packet.
    pub fn frame(&mut self) {
        let streams: Vec<u8> = self.queues.keys().copied().filter(|n| *n != 0).collect();
        for n in streams {
            let queue = self.queues.get_mut(&n).unwrap();
            let Some(request) = queue.front_mut().filter(|r| !r.packets.is_empty()) else {
                continue;
            };
            let (at, size, actual) = &mut request.packets[request.done];
            if n & 0x80 == 0 {
                *actual = *size;
                assert!(*size <= self.sizes[&n].into(), "the computer sent too much");
                self.arrived
                    .entry(n)
                    .or_default()
                    .push_back(request.data[*at..*at + *size].to_vec());
            } else if let Some(packet) = self.armed.remove(&n) {
                assert!(packet.len() <= *size, "the board sent too much");
                *actual = packet.len();
                request.data.extend(packet);
            }
            request.done += 1;
            if request.done == request.packets.len() {
                let mut request = queue.pop_front().unwrap();
                let data = std::mem::take(&mut request.data);
                self.reply(request, 0, data);
            }
        }
    }
}

/// Give the rest of the program a turn.
pub async fn next_poll() {
    let mut first = true;
    poll_fn(|_| {
        if std::mem::take(&mut first) {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await
}

#[derive(Clone, Default)]
pub struct Shared(Rc<RefCell<Hub>>);

impl Shared {
    pub fn with<R>(&self, f: impl FnOnce(&mut Hub) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }

    pub fn port(&self) -> Port {
        Port {
            hub: self.clone(),
            next: [1, 1],
        }
    }

    async fn wait<R>(&self, mut f: impl FnMut(&mut Hub) -> Option<R>) -> R {
        poll_fn(|_| self.with(&mut f).map_or(Poll::Pending, Poll::Ready)).await
    }
}

/// How the sound code sees the endpoints.
impl logic::sound::Port for Shared {
    fn receive(&mut self, address: EndpointAddress, packet: &mut [u8; 1024]) -> Option<usize> {
        let bytes = self.with(|h| h.arrived.get_mut(&address.into())?.pop_front())?;
        packet[..bytes.len()].copy_from_slice(&bytes);
        Some(bytes.len())
    }
    fn wants_packet(&self, address: EndpointAddress) -> bool {
        let n = address.into();
        self.with(|h| h.enabled.get(&n) == Some(&true) && !h.armed.contains_key(&n))
    }
    fn send(&mut self, address: EndpointAddress, packet: &[u8]) {
        self.with(|h| h.armed.insert(address.into(), packet.to_vec()));
    }
}

/// How the USB stack sees the controller.
pub struct Port {
    hub: Shared,
    next: [u8; 2],
}

pub struct End {
    hub: Shared,
    info: EndpointInfo,
}

impl Port {
    fn alloc(&mut self, way: Direction, ep_type: EndpointType, max_packet_size: u16, interval_ms: u8) -> End {
        let next = &mut self.next[way as usize];
        let addr = EndpointAddress::from_parts((*next).into(), way);
        *next += 1;
        self.hub.with(|h| h.sizes.insert(addr.into(), max_packet_size));
        End {
            hub: self.hub.clone(),
            info: EndpointInfo {
                addr,
                ep_type,
                max_packet_size,
                interval_ms,
            },
        }
    }
}

impl Driver<'_> for Port {
    type EndpointOut = End;
    type EndpointIn = End;
    type ControlPipe = Shared;
    type Bus = Shared;

    fn alloc_endpoint_out(
        &mut self,
        kind: EndpointType,
        _: Option<EndpointAddress>,
        size: u16,
        interval: u8,
    ) -> Result<End, EndpointAllocError> {
        Ok(self.alloc(Direction::Out, kind, size, interval))
    }

    fn alloc_endpoint_in(
        &mut self,
        kind: EndpointType,
        _: Option<EndpointAddress>,
        size: u16,
        interval: u8,
    ) -> Result<End, EndpointAllocError> {
        Ok(self.alloc(Direction::In, kind, size, interval))
    }

    fn start(self, _: u16) -> (Shared, Shared) {
        (self.hub.clone(), self.hub)
    }
}

impl Endpoint for End {
    fn info(&self) -> &EndpointInfo {
        &self.info
    }
    async fn wait_enabled(&mut self) {
        let n = self.info.addr.into();
        self.hub
            .wait(|h| (h.enabled.get(&n) == Some(&true)).then_some(()))
            .await
    }
}

impl EndpointOut for End {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, EndpointError> {
        let n = self.info.addr.into();
        let bytes = self.hub.wait(|h| h.arrived.get_mut(&n)?.pop_front()).await;
        buf[..bytes.len()].copy_from_slice(&bytes);
        Ok(bytes.len())
    }
}

impl EndpointIn for End {
    async fn write(&mut self, buf: &[u8]) -> Result<(), EndpointError> {
        let n = self.info.addr.into();
        self.hub.wait(|h| (!h.armed.contains_key(&n)).then_some(())).await;
        self.hub.with(|h| h.armed.insert(n, buf.to_vec()));
        Ok(())
    }
}

impl Bus for Shared {
    async fn enable(&mut self) {}
    async fn disable(&mut self) {}

    async fn poll(&mut self) -> Event {
        // The kernel's controller handles the reset and the address by itself, so pretend.
        self.wait(|h| {
            h.steps = (h.steps + 1).min(3);
            match h.steps {
                1 => Some(Event::PowerDetected),
                2 => {
                    h.control.setup = Some([0, 5, 1, 0, 0, 0, 0, 0]);
                    Some(Event::Reset)
                }
                _ => None,
            }
        })
        .await
    }

    fn endpoint_set_enabled(&mut self, address: EndpointAddress, enabled: bool) {
        let n = address.into();
        self.with(|h| {
            h.enabled.insert(n, enabled);
            h.armed.remove(&n);
            h.arrived.remove(&n);
        })
    }

    fn endpoint_set_stalled(&mut self, _: EndpointAddress, _: bool) {}

    fn endpoint_is_stalled(&mut self, _: EndpointAddress) -> bool {
        false
    }

    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        Err(Unsupported)
    }
}

impl ControlPipe for Shared {
    fn max_packet_size(&self) -> usize {
        64
    }

    async fn setup(&mut self) -> [u8; 8] {
        // Leave a placeholder until the answer, so that the next request waits its turn.
        self.wait(|h| {
            let setup = h.control.setup.filter(|s| *s != [0xff; 8])?;
            h.control.setup = Some([0xff; 8]);
            Some(setup)
        })
        .await
    }

    async fn data_out(&mut self, buf: &mut [u8], _: bool, _: bool) -> Result<usize, EndpointError> {
        self.with(|h| {
            let rest = &h.control.data[h.control.at..];
            let length = rest.len().min(buf.len()).min(64);
            buf[..length].copy_from_slice(&rest[..length]);
            h.control.at += length;
            Ok(length)
        })
    }

    async fn data_in(&mut self, data: &[u8], _: bool, last: bool) -> Result<(), EndpointError> {
        self.with(|h| {
            h.control.data.extend(data);
            if last {
                h.control.answer = Some(true);
            }
        });
        Ok(())
    }

    async fn accept(&mut self) {
        self.with(|h| h.control.answer = Some(true));
    }

    async fn reject(&mut self) {
        self.with(|h| h.control.answer = Some(false));
    }

    async fn accept_set_address(&mut self, _: u8) {
        self.accept().await
    }
}
