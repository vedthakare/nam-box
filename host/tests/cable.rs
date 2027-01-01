//! Controls the box as an iPhone would on a cable, with this test in usbmuxd's place.
#![cfg(unix)]

mod shared;

use shared::Running;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::time::Duration;

const MODEL: &[u8] = include_bytes!("../../engine/tests/fixtures/models/lstm.nam");

/// A message in usbmuxd's own form.
fn tell(to: &mut UnixStream, kind: u32, about: &[u8]) {
    let head = [16 + about.len() as u32, 0, kind, 0].map(u32::to_le_bytes);
    to.write_all(&[head.as_flattened(), about].concat())
        .unwrap();
}
/// The next request: what it is, and the rest.
fn asked(from: &mut UnixStream) -> (u32, Vec<u8>) {
    let mut head = [0; 16];
    from.read_exact(&mut head).unwrap();
    let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
    let mut about = vec![0; word(0) as usize - 16];
    from.read_exact(&mut about).unwrap();
    (word(8), about)
}

fn send(app: &mut UnixStream, stream: u32, kind: u8, data: &[u8]) {
    let length = (data.len() + 5) as u16;
    let packet = [
        &length.to_le_bytes()[..],
        &stream.to_le_bytes(),
        &[kind],
        data,
    ]
    .concat();
    app.write_all(&packet).unwrap();
}

/// Make one request and return the answer, telling the box what came like the app does.
fn request(app: &mut UnixStream, total: &mut u32, stream: u32, head: &str, body: &[u8]) -> Vec<u8> {
    send(app, stream, 0, &[]);
    let length = body.len();
    let head = format!(
        "{head} HTTP/1.1\r\nHost: 127.0.0.1:31418\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    for part in [head.as_bytes(), body].concat().chunks(2043) {
        send(app, stream, 1, part);
    }
    let mut answer = Vec::new();
    loop {
        let mut length = [0; 2];
        app.read_exact(&mut length).unwrap();
        let mut packet = vec![0; u16::from_le_bytes(length).into()];
        assert!((5..=2048).contains(&packet.len()));
        app.read_exact(&mut packet).unwrap();
        *total += packet.len() as u32;
        send(app, 0, 3, &total.to_le_bytes());
        assert_eq!(packet[..4], stream.to_le_bytes());
        match packet[4] {
            1 => answer.extend(&packet[5..]),
            2 => return answer,
            other => panic!("kind {other}"),
        }
    }
}

#[test]
fn an_iphone_on_a_cable_keeps_and_copies_amps() {
    let folder = std::env::temp_dir().join(format!("nam-cable-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("page.html"), "<html lang=\"en\">a page").unwrap();
    let socket = folder.join("usbmuxd");
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let audio = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../engine/tests/fixtures/audio/example.wav"
    );
    // Nothing is plugged in at first, so usbmuxd is not there.
    let program = Command::new(env!("CARGO_BIN_EXE_nam-host"))
        .args(["--cable", "--port", &port.to_string()])
        .args(["--pretend", audio, "--page"])
        .arg(folder.join("page.html"))
        .arg("--data")
        .arg(folder.join("data"))
        .env(
            "USBMUXD_SOCKET_ADDRESS",
            format!("UNIX:{}", socket.display()),
        )
        .spawn()
        .unwrap();
    let _program = Running(program);
    std::thread::sleep(Duration::from_millis(300));
    let usbmuxd = UnixListener::bind(&socket).unwrap();
    let accept = || {
        let (stream, _) = usbmuxd.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
    };

    let mut news = accept();
    assert_eq!(asked(&mut news).0, 3);
    tell(&mut news, 1, &0u32.to_le_bytes());
    let plug = |news: &mut UnixStream, phone: u32| {
        let mut about = vec![0; 268];
        about[..4].copy_from_slice(&phone.to_le_bytes());
        tell(news, 4, &about);
    };
    plug(&mut news, 5);

    // The app is not open yet, so the phone refuses. Then it is.
    let call = |phone: u32, answer: u32| {
        let mut app = accept();
        let (kind, about) = asked(&mut app);
        assert_eq!(kind, 2);
        assert_eq!(
            about,
            [&phone.to_le_bytes()[..], &31417u16.to_be_bytes(), &[0, 0]].concat()
        );
        tell(&mut app, 1, &answer.to_le_bytes());
        app
    };
    drop(call(5, 3));
    let mut app = call(5, 0);
    let mut total = 0;
    let mut ask = |app: &mut UnixStream, stream, head: &str, body: &[u8]| {
        request(app, &mut total, stream, head, body)
    };
    let text = |answer: &[u8]| String::from_utf8_lossy(answer).into_owned();
    let hello = ask(&mut app, 1, "GET /hello", b"");
    assert!(text(&hello).ends_with(r#"{"box":"nam-box","version":1}"#));

    // An amp goes in and comes back the same.
    let amp = "/captures?key=file%3AMy%20amp.nam";
    let kept = ask(&mut app, 2, &format!("POST {amp}"), MODEL);
    assert!(text(&kept).starts_with("HTTP/1.1 200"), "{}", text(&kept));
    let copy = ask(&mut app, 3, &format!("GET {amp}"), b"");
    assert!(text(&copy).contains("content-disposition: attachment"));
    assert!(copy.ends_with(MODEL));
    let bad = ask(
        &mut app,
        4,
        "POST /captures?key=file%3Abad.nam",
        b"not an amp",
    );
    assert!(text(&bad).starts_with("HTTP/1.1 422"));
    for missing in ["a2", "file%3Anone.nam", "file%3A..%2Fnow.json"] {
        let answer = ask(&mut app, 5, &format!("GET /captures?key={missing}"), b"");
        assert!(text(&answer).starts_with("HTTP/1.1 404"), "{missing}");
    }

    // Pulled out, the box hangs up. Plugged in again, it calls again.
    tell(&mut news, 5, &5u32.to_le_bytes());
    assert_eq!(app.read(&mut [0; 9]).unwrap(), 0);
    plug(&mut news, 6);
    let mut app = call(6, 0);
    let hello = request(&mut app, &mut 0, 1, "GET /hello", b"");
    assert!(text(&hello).contains("nam-box"));
    std::fs::remove_dir_all(&folder).unwrap();
}
