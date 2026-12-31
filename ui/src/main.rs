//! Builds the touchscreen page into one file and serves it to this computer.
//!
//!     cargo run -p ui              build, then serve http://localhost:8080
//!     cargo run -p ui -- --build   build target/nam-box.html only

use base64::{prelude::BASE64_STANDARD, Engine};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const WASM: &str = "wasm32-unknown-unknown";
const ADDRESS: &str = "127.0.0.1:8080";

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("the ui folder has no parent")?
        .to_path_buf();
    let page = build(&root)?;
    let file = root.join("target/nam-box.html");
    std::fs::create_dir_all(root.join("target"))?;
    std::fs::write(&file, &page)?;
    println!("Built {}", file.display());
    if std::env::args().any(|a| a == "--build") {
        return Ok(());
    }
    let listener =
        TcpListener::bind(ADDRESS).map_err(|e| format!("could not listen on {ADDRESS}: {e}"))?;
    println!("Open http://localhost:8080 in a browser. Press Ctrl+C to stop.");
    for stream in listener.incoming() {
        // A browser that hangs up early is not a reason to stop.
        let _ = stream.and_then(|stream| serve(stream, page.as_bytes()));
    }
    Ok(())
}

fn build(root: &Path) -> Result<String> {
    // A folder of its own, because cargo is already holding the usual one.
    let target: PathBuf = root.join("target/web");
    let done = Command::new(std::env::var("CARGO").unwrap_or("cargo".into()))
        .current_dir(root)
        .args(["build", "--release", "-p", "rig-wasm", "--target", WASM])
        .arg("--target-dir")
        .arg(&target)
        .env("RUSTFLAGS", "-C target-feature=+simd128")
        .status()?;
    if !done.success() {
        return Err(format!(
            "The browser build failed. If {WASM} is missing, run: rustup target add {WASM}"
        )
        .into());
    }
    let web = root.join("ui/web");
    let models = root.join("engine/tests/fixtures/models");
    let text = |path: PathBuf| {
        std::fs::read_to_string(&path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))
    };
    let base64 = |path: PathBuf| std::fs::read(path).map(|bytes| BASE64_STANDARD.encode(bytes));
    let mut page = text(web.join("index.html"))?;
    for (mark, content) in [
        ("style.css", text(web.join("style.css"))?),
        ("font", base64(web.join("anybody.woff2"))?),
        ("engine.js", text(web.join("engine.js"))?),
        ("riff.js", text(web.join("riff.js"))?),
        ("box.js", text(web.join("box.js"))?),
        ("app.js", text(web.join("app.js"))?),
        ("amps.json", text(web.join("amps.json"))?),
        ("a2.nam", text(models.join("A2.nam"))?),
        ("a1.nam", text(models.join("wavenet_a1_standard.nam"))?),
        (
            "wasm",
            base64(target.join(WASM).join("release/rig_wasm.wasm"))?,
        ),
    ] {
        let mark = format!("{{{{{mark}}}}}");
        if !page.contains(&mark) {
            return Err(format!("index.html has no {mark}").into());
        }
        page = page.replacen(&mark, &content, 1);
    }
    Ok(page)
}

fn serve(mut stream: TcpStream, page: &[u8]) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut request = [0; 1024];
    let len = stream.read(&mut request)?;
    let home = request[..len].starts_with(b"GET / ");
    let (status, body) = if home {
        ("200 OK", page)
    } else {
        ("404 Not Found", &b"Not found"[..])
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}
