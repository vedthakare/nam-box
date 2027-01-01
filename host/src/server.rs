//! Serves the touchscreen page to phones and carries their changes.
//!
//! Each phone holds one WebSocket. It sends changes with a number, and the box answers with
//! that number once they are done, so the phone knows which news is older than its own change.
//! Everything the box sends is one JSON object holding whatever is new. The picture of the
//! sound goes separately, as bytes, and only when asked for, so a slow phone gets fewer.

use crate::control::{Control, Leftovers, Sender, Shelf};
use crate::phones::Door;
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
    pub door: Arc<Door>,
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
        .route("/amps/{file}", get(amp).post(keep_amp))
        .route("/phones/add", post(add_phone))
        .route(
            "/captures",
            get(copy_capture).post(add_capture).delete(delete_capture),
        )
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

/// A ready-made amp, by its key. `None` if the box does not have it.
async fn ready_made(app: &App, file: String) -> Option<Vec<u8>> {
    let plain = |key: &str| key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    file.strip_suffix(".json").filter(|key| plain(key))?;
    let path = app.amps.as_ref()?.join(file);
    let read = tokio::task::spawn_blocking(|| std::fs::read(path)).await;
    read.ok()?.ok()
}

async fn amp(State(app): State<App>, Path(file): Path<String>) -> Response {
    match ready_made(&app, file).await {
        Some(amp) => ([(header::CONTENT_TYPE, "application/json")], amp).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Put a ready-made amp with the captures, without sending it to the phone and back.
async fn keep_amp(State(app): State<App>, Path(file): Path<String>) -> Answer {
    let key = format!("amp:{}", file.trim_end_matches(".json"));
    let missing = (StatusCode::NOT_FOUND, "the box does not have it".into());
    let bytes = ready_made(&app, file).await.ok_or(missing)?;
    aside(move || app.control.add(Shelf::Captures, &key, &bytes)).await
}

async fn add_phone(State(app): State<App>) {
    app.door.open();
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

/// A capture to keep elsewhere. Browsers save it rather than show it.
async fn copy_capture(State(app): State<App>, Query(q): Query<Key>) -> Response {
    let read = move || app.control.copy(Shelf::Captures, &q.key);
    match tokio::task::spawn_blocking(read).await {
        Ok(Ok(bytes)) => {
            let save = (header::CONTENT_DISPOSITION, "attachment");
            let kind = (header::CONTENT_TYPE, "application/octet-stream");
            ([save, kind], bytes).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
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
    /// Send a small one, for a slow connection.
    Sketch(Sketch),
}

/// The parts of a picture that a phone will draw.
#[derive(Deserialize)]
struct Sketch {
    /// Send every so many points.
    step: usize,
    /// Start where the sound rises, leaving this many points to draw, so that it stands still.
    shown: Option<usize>,
    /// Stages, each with its first point and the one after its last.
    parts: Vec<(usize, usize, usize)>,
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
    let mut wanted: Option<Want> = None;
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
                        Ok(letter) => wanted = obey(app, id, letter).or(wanted),
                        Err(why) => eprintln!("A phone sent something odd: {why}"),
                    },
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                    Some(Ok(_)) => {}
                }
                continue;
            }
            Ok(()) = pictures.changed(), if wanted.is_some() => {
                let picture = pictures.borrow_and_update().clone();
                Message::Binary(match wanted.take() {
                    Some(Want::Sketch(want)) => sketch(&picture, &want).into(),
                    _ => picture,
                })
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

/// A picture that a phone is waiting for.
enum Want {
    Whole,
    Sketch(Sketch),
}

/// Returns the picture the phone asked for, if it did.
fn obey(app: &App, id: u64, letter: Letter) -> Option<Want> {
    let control = &app.control;
    let from = letter.seq.map(|seq| Sender { phone: id, seq });
    match letter.ask {
        Ask::Set(stage, param, value) => control.set(from, stage, param, value),
        Ask::Rig(rig) => control.use_rig(from, *rig),
        Ask::Save(rig) => control.save_rig(*rig),
        Ask::Forget(name) => control.forget_rig(&name),
        Ask::Mute(on) => control.mute(id, on),
        Ask::Picture => return Some(Want::Whole),
        Ask::Sketch(sketch) => return Some(Want::Sketch(sketch)),
    }
    None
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

/// Cut a packed picture down to what one phone will draw: the number of stages; how hard each is
/// squashing; how loud the first peaks; then for each part, its peak and its points as 8-bit
/// shares of it.
fn sketch(picture: &[u8], want: &Sketch) -> Vec<u8> {
    let (words, _) = picture.as_chunks::<4>();
    let Some((stages, words)) = words.split_first() else {
        return Vec::new();
    };
    let stages = u32::from_le_bytes(*stages) as usize;
    let points = picture[4 + stages * 8..].as_chunks::<2>().0;
    let points = points.as_chunks::<POINTS>().0;
    let peak = |stage: usize| f32::from_le_bytes(words[stages + stage]);

    let first: usize = match (want.shown, points.first()) {
        (Some(shown), Some(guitar)) => rise(guitar, POINTS.saturating_sub(shown)),
        _ => 0,
    };
    let mut out = picture[..4 + stages * 4].to_vec();
    out.extend(words.get(stages).unwrap_or(&[0; 4]));
    for &(stage, from, to) in want.parts.iter().take(64) {
        let sound = points.get(stage).map_or(&[][..], |sound| &sound[..]);
        let from = first.saturating_add(from).min(sound.len());
        let to = first.saturating_add(to).clamp(from, sound.len());
        let part = || {
            let every = sound[from..to].iter().step_by(want.step.max(1));
            every.map(|point| i16::from_le_bytes(*point))
        };
        let loudest = part().map(i16::unsigned_abs).max().unwrap_or(0).max(1);
        let scale = if sound.is_empty() {
            0.0
        } else {
            peak(stage) / 32_767.0
        };
        out.extend((f32::from(loudest) * scale).to_le_bytes());
        out.extend(part().map(|point| {
            let share = f32::from(point) / f32::from(loudest);
            (share * 127.0).round() as i8 as u8
        }));
    }
    out
}

/// Where the sound crosses zero on the way to its highest crest, as the page would choose it.
fn rise(sound: &[[u8; 2]; POINTS], slack: usize) -> usize {
    let at = |i: usize| i16::from_le_bytes(sound[i]);
    let (mut first, mut tallest) = (0, -1.0);
    for i in 1..slack.min(POINTS - 60) {
        if at(i - 1) <= 0 && at(i) > 0 {
            let crest = (i..i + 60).map(at).max().map_or(0.0, f32::from);
            if crest > tallest * 1.02 {
                (first, tallest) = (i, crest);
            }
        }
    }
    first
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sketch_is_small_and_starts_on_the_rise() {
        let mut picture = Picture {
            stages: 2,
            points: vec![0.0; 2 * POINTS],
            squash: Default::default(),
        };
        picture.squash[1] = 6.0;
        let wave = |i: usize| ((i as f32 - 100.0) * std::f32::consts::TAU / 400.0).sin();
        for i in 0..POINTS {
            picture.points[i] = 0.5 * wave(i);
            picture.points[POINTS + i] = 0.1 * wave(i);
        }
        let want = |parts| Sketch {
            step: 2,
            shown: Some(1000),
            parts,
        };
        let out = sketch(&pack(&picture), &want(vec![(0, 0, 100), (1, 100, 200)]));
        let number = |at: usize| f32::from_le_bytes(out[at..at + 4].try_into().unwrap());
        assert_eq!(out.len(), 4 + 8 + 4 + 2 * (4 + 50));
        assert_eq!((out[0], number(8)), (2, 6.0));
        assert!((number(12) - 0.5).abs() < 1e-3);
        // The first part climbs from nothing to near the crest. The second starts at it.
        assert!((0..4).contains(&(out[20] as i8)));
        assert!(out[20..70].windows(2).all(|w| w[0] as i8 <= w[1] as i8));
        assert!((number(70) - 0.1).abs() < 2e-3);
        assert!(out[74] as i8 > 125);

        // Whatever a phone asks for, it only gets what there is.
        let odd = vec![(9, 0, 50), (1, 5000, 10), (1, 0, usize::MAX / 4)];
        assert!(sketch(&pack(&picture), &want(odd)).len() < 4000);
        assert!(sketch(&[], &want(vec![(0, 0, 9)])).is_empty());
    }
}
