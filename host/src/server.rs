//! Serves the touchscreen page to phones and carries their changes.
//!
//! Each phone holds one WebSocket. It sends changes with a number, and the box answers with
//! that number once they are done, so the phone knows which news is older than its own change.
//! Everything the box sends is one JSON object holding whatever is new. The picture of the
//! sound goes separately, as bytes, and only when asked for, so a slow phone gets fewer.

use crate::control::{Control, Leftovers, Sender, Shelf};
use crate::player::{Picture, POINTS};
use crate::saved::SavedRig;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{interval, timeout, Instant};

/// Largest file a phone may send. A big capture is about 1 MB.
const MAX_UPLOAD: usize = 32 << 20;
/// A phone that has said nothing for this long is gone, even if the network has not noticed.
const SILENT: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct App {
    pub control: Arc<Control>,
    pub page: Arc<str>,
    /// Where the ready-made amps are, so that they work without the internet.
    pub amps: Option<Arc<PathBuf>>,
    pub pictures: watch::Receiver<Bytes>,
}

type Answer<T = ()> = Result<T, (StatusCode, String)>;

fn sorry(why: String) -> (StatusCode, String) {
    (StatusCode::UNPROCESSABLE_ENTITY, why)
}

pub fn routes(app: App) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/hello", get(hello))
        .route("/live", get(live))
        .route("/amps/{file}", get(amp))
        .route("/captures", post(add_capture).delete(delete_capture))
        .route("/cabs", post(add_cab).delete(delete_cab))
        .route("/outputs", get(outputs))
        .route("/outputs/{action}", post(output))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .layer(middleware::from_fn(same_site))
        .with_state(app)
}

/// Mark the page so that it controls this box instead of making its own sound.
pub fn box_page(page: &str) -> Result<String, String> {
    const START: &str = "<html lang=\"en\">";
    match page.contains(START) {
        true => Ok(page.replacen(START, "<html lang=\"en\" data-box>", 1)),
        false => Err("the page is not one this program knows".into()),
    }
}

/// Other websites open on your phone must not be able to turn the volume up.
async fn same_site(request: Request, next: Next) -> Response {
    let foreign = {
        let text = |name| request.headers().get(name).and_then(|v| v.to_str().ok());
        let from = text(header::ORIGIN).map(|o| o.split_once("://").map(|(_, host)| host));
        from.is_some_and(|from| from.is_none() || from != text(header::HOST))
    };
    match foreign {
        true => StatusCode::FORBIDDEN.into_response(),
        false => next.run(request).await,
    }
}

async fn page(State(app): State<App>) -> impl IntoResponse {
    let page = Html(app.page.to_string());
    ([(header::CACHE_CONTROL, "no-store")], page)
}

/// How the phone app tells the box from anything else at the same address.
async fn hello() -> impl IntoResponse {
    let hello = serde_json::json!({ "box": "nam-box", "version": 1 });
    ([(header::CACHE_CONTROL, "no-store")], Json(hello))
}

async fn amp(State(app): State<App>, Path(file): Path<String>) -> Response {
    let plain = |key: &str| key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let known = file.strip_suffix(".json").is_some_and(plain);
    let Some(path) = app.amps.filter(|_| known).map(|amps| amps.join(file)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::task::spawn_blocking(|| std::fs::read(path)).await {
        Ok(Ok(amp)) => ([(header::CONTENT_TYPE, "application/json")], amp).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct Key {
    key: String,
}

/// Do something slow without holding up the phones.
async fn aside(work: impl FnOnce() -> Result<(), String> + Send + 'static) -> Answer {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|e| sorry(e.to_string()))?.map_err(sorry)
}

async fn add_capture(State(app): State<App>, Query(q): Query<Key>, body: Bytes) -> Answer {
    aside(move || app.control.add(Shelf::Captures, &q.key, &body)).await
}

async fn delete_capture(State(app): State<App>, Query(q): Query<Key>) -> Answer {
    aside(move || app.control.delete(Shelf::Captures, &q.key)).await
}

async fn add_cab(State(app): State<App>, Query(q): Query<Key>, body: Bytes) -> Answer {
    aside(move || app.control.add(Shelf::Cabs, &q.key, &body)).await
}

async fn delete_cab(State(app): State<App>, Query(q): Query<Key>) -> Answer {
    aside(move || app.control.delete(Shelf::Cabs, &q.key)).await
}

async fn outputs(State(app): State<App>) -> impl IntoResponse {
    Json(app.control.outputs().await)
}

async fn output(State(app): State<App>, Path(action): Path<String>, body: String) -> Answer {
    // On a task of its own, so that a phone that goes to sleep does not leave it half done.
    let work = async move {
        match action.as_str() {
            "choose" => app.control.choose(&body).await,
            "scan" => app.control.scan().await,
            _ => Err("there is no such thing to do".into()),
        }
    };
    let done = tokio::spawn(work).await;
    done.map_err(|e| sorry(e.to_string()))?.map_err(sorry)
}

/// What a phone may ask for over its WebSocket.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Ask {
    /// A stage's id, which of its controls, and the value.
    Set(u32, usize, f32),
    Rig(Box<SavedRig>),
    Save(Box<SavedRig>),
    Forget(String),
    Mute(bool),
    /// Send the next picture of the sound.
    Picture,
}

#[derive(Deserialize)]
struct Letter {
    #[serde(default)]
    seq: Option<u64>,
    ask: Ask,
}

async fn live(State(app): State<App>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(1 << 20)
        .on_upgrade(|socket| async move {
            let (id, inbox) = app.control.join();
            talk(&app, socket, id, inbox).await;
            app.control.leave(id);
        })
}

async fn talk(
    app: &App,
    mut socket: WebSocket,
    id: u64,
    mut inbox: tokio::sync::mpsc::Receiver<Arc<str>>,
) {
    let mut pictures = app.pictures.clone();
    let mut wants_picture = false;
    let mut heard = Instant::now();
    let mut pulse = interval(Duration::from_secs(5));
    loop {
        let message = tokio::select! {
            // News first, so that it is never overtaken by a picture.
            biased;
            news = inbox.recv() => match news {
                Some(text) => Message::text(&*text),
                None => return,
            },
            letter = socket.recv() => {
                heard = Instant::now();
                match letter {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                        Ok(letter) => wants_picture |= obey(app, id, letter),
                        Err(why) => eprintln!("A phone sent something odd: {why}"),
                    },
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                    Some(Ok(_)) => {}
                }
                continue;
            }
            Ok(()) = pictures.changed(), if wants_picture => {
                wants_picture = false;
                Message::Binary(pictures.borrow_and_update().clone())
            }
            _ = pulse.tick() => {
                if heard.elapsed() > SILENT {
                    return;
                }
                Message::Ping(Bytes::new())
            }
        };
        if !matches!(timeout(SILENT, socket.send(message)).await, Ok(Ok(()))) {
            return;
        }
    }
}

/// Returns whether the phone asked for a picture.
fn obey(app: &App, id: u64, letter: Letter) -> bool {
    let control = &app.control;
    let from = letter.seq.map(|seq| Sender { phone: id, seq });
    match letter.ask {
        Ask::Set(stage, param, value) => control.set(from, stage, param, value),
        Ask::Rig(rig) => control.use_rig(from, *rig),
        Ask::Save(rig) => control.save_rig(*rig),
        Ask::Forget(name) => control.forget_rig(&name),
        Ask::Mute(on) => control.mute(id, on),
        Ask::Picture => return true,
    }
    false
}

/// Pack a picture small enough for Wi-Fi: the number of stages; how hard each is squashing;
/// how loud each peaks; then every stage's points as 16-bit shares of its peak.
pub fn pack(picture: &Picture) -> Vec<u8> {
    let stages = picture.stages;
    let mut out = Vec::with_capacity(4 + stages * (8 + POINTS * 2));
    out.extend((stages as u32).to_le_bytes());
    for squash in &picture.squash[..stages] {
        out.extend(squash.to_le_bytes());
    }
    let sounds = || picture.points.as_chunks::<POINTS>().0.iter().take(stages);
    let peak = |sound: &[f32]| sound.iter().fold(1e-9f32, |m, s| m.max(s.abs()));
    for sound in sounds() {
        out.extend(peak(sound).to_le_bytes());
    }
    for sound in sounds() {
        let scale = 32_767.0 / peak(sound);
        for point in sound {
            out.extend(((point * scale) as i16).to_le_bytes());
        }
    }
    out
}

/// Look after what the sound thread hands back: throw away what it is finished with, and
/// pass pictures on while anyone is watching. Never returns.
pub fn tidy_up(control: &Control, mut from: Leftovers, pictures: &watch::Sender<Bytes>) {
    let mut resting = Vec::new();
    let mut reported = std::time::Instant::now();
    loop {
        while from.trash.pop().is_ok() {}
        while let Ok(picture) = from.taken.pop() {
            if pictures.receiver_count() > 1 {
                pictures.send_replace(pack(&picture).into());
            }
            resting.push(picture);
        }
        // Without a blank picture the sound thread takes none. The app itself holds a receiver.
        if pictures.receiver_count() > 1 {
            while let Some(picture) = resting.pop() {
                let _ = from.blank.push(picture);
            }
        }
        if reported.elapsed() >= Duration::from_secs(1) {
            reported = std::time::Instant::now();
            control.report();
        }
        control.save(false);
        std::thread::sleep(Duration::from_millis(10));
    }
}
