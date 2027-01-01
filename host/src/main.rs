use axum::body::Bytes;
use host::control::Control;
use host::player::{player, Player};
use host::sound::{cards, hurry, idle, stay_in_memory, Interface, Running, Setup};
use host::{midi, outputs, phones, server, RATE};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::thread;
use tokio::sync::watch;

const HELP: &str = "\
Plays your guitar through a rig and lets a phone control it.

    nam-host [options]            play
    nam-host --list               show the sound cards
    nam-host --measure-delay      measure the delay, with a cable from an output to the input

Options:
    --device NAME     the audio interface, as --list shows it (default: the first with an input)
    --input N         which of its inputs the guitar is in (default: 1)
    --block N         samples handled at a time (default: 64). Smaller is quicker, bigger is safer
    --buffers N       blocks waiting to be played (default: 3)
    --port N          where phones connect (default: 8080)
    --data FOLDER     where rigs and captures are kept (default: nam-box-data)
    --page FILE       the page for phones (default: target/nam-box.html)
    --amps FOLDER     ready-made amps, so that phones need no internet to choose one
    --bluetooth       let phones connect over Bluetooth too
    --cable           let an iPhone connect with a USB cable too
    --pretend FILE    play this WAV over and over instead of using a sound card";

struct Options {
    setup: Setup,
    port: u16,
    data: PathBuf,
    page: PathBuf,
    amps: Option<PathBuf>,
    bluetooth: bool,
    cable: bool,
    pretend: Option<PathBuf>,
    task: Task,
}

enum Task {
    Play,
    List,
    Measure,
    Help,
}

fn options(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        setup: Setup {
            device: None,
            input: 0,
            block: 64,
            buffers: 3,
        },
        port: 8080,
        data: "nam-box-data".into(),
        page: "target/nam-box.html".into(),
        amps: None,
        bluetooth: false,
        cable: false,
        pretend: None,
        task: Task::Play,
    };
    while let Some(name) = args.next() {
        let mut value = || args.next().ok_or(format!("{name} needs a value"));
        let number = |text: String, least: usize, most: usize| match text.parse() {
            Ok(n) if (least..=most).contains(&n) => Ok(n),
            _ => Err(format!("{name} must be from {least} to {most}")),
        };
        match name.as_str() {
            "--device" => options.setup.device = Some(value()?),
            "--input" => options.setup.input = number(value()?, 1, 64)? - 1,
            "--block" => options.setup.block = number(value()?, 16, 2048)?,
            "--buffers" => options.setup.buffers = number(value()?, 2, 16)?,
            "--port" => options.port = number(value()?, 1, 65_535)? as u16,
            "--data" => options.data = value()?.into(),
            "--page" => options.page = value()?.into(),
            "--amps" => options.amps = Some(value()?.into()),
            "--bluetooth" => options.bluetooth = true,
            "--cable" => options.cable = true,
            "--pretend" => options.pretend = Some(value()?.into()),
            "--list" => options.task = Task::List,
            "--measure-delay" => options.task = Task::Measure,
            "--help" | "-h" => options.task = Task::Help,
            _ => return Err(format!("unknown option {name}\n\n{HELP}")),
        }
    }
    Ok(options)
}

fn main() {
    let done = options(std::env::args().skip(1)).and_then(|options| match options.task {
        Task::Play => play(options),
        Task::Measure => measure(&options.setup),
        Task::Help => {
            println!("{HELP}");
            Ok(())
        }
        Task::List => {
            let cards = cards();
            for card in &cards {
                let input = if card.records {
                    "in and out"
                } else {
                    "out only"
                };
                println!("{:<28} {input:<12} {}", card.pcm, card.name);
            }
            if cards.is_empty() {
                println!("No sound cards found.");
            }
            Ok(())
        }
    });
    if let Err(why) = done {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

fn play(options: Options) -> Result<(), String> {
    let page = std::fs::read_to_string(&options.page).map_err(|e| {
        let page = options.page.display();
        format!("could not read {page}: {e}\nTo build it, run: cargo run -p ui -- --build")
    })?;
    let page = server::box_page(&page)?;
    let guitar = match &options.pretend {
        Some(path) => {
            let wav = amp_engine::wav::read_mono(path).map_err(|e| e.to_string())?;
            if wav.sample_rate != RATE || wav.samples.is_empty() {
                return Err(format!("{} must be a {RATE} Hz recording", path.display()));
            }
            Some(wav.samples)
        }
        None => None,
    };

    let (player, remote) = player();
    let (control, chores, leftovers) = Control::new(&options.data, remote)?;
    if let Err(why) = stay_in_memory() {
        eprintln!("Memory may be swapped out, which can cause dropouts: {why}");
    }
    let last_output = control.last_output();

    let on_sound = control.clone();
    let setup = options.setup.clone();
    let sound = move || match guitar {
        Some(guitar) => {
            let name = "a recording, not a guitar".into();
            on_sound.interface(Ok(Running {
                name,
                pcm: String::new(),
                block: setup.block,
                held: 0,
            }));
            pretend(player, &guitar, setup.block);
        }
        None => keep_playing(&on_sound, player, &setup),
    };
    spawn("sound", sound);
    let c = control.clone();
    spawn("output", move || {
        let (opened, failed) = (c.clone(), c);
        outputs::run(
            chores.side,
            chores.targets,
            |result| opened.output_opened(result),
            |why| failed.output_failed(&why),
        );
    });
    let c = control.clone();
    spawn("captures", move || c.load_amps(chores.load));
    let c = control.clone();
    thread::spawn(move || midi::listen(move |event| c.midi(event)));
    let (show, pictures) = watch::channel(Bytes::new());
    let c = control.clone();
    spawn("tidying", move || server::tidy_up(&c, leftovers, &show));

    let keep = control.clone();
    let door = Arc::new(phones::Door::default());
    let app = server::App {
        control: control.clone(),
        page: page.into(),
        amps: options.amps.map(Arc::new),
        pictures,
        door: door.clone(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let done = runtime.block_on(async move {
        let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, options.port));
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .map_err(|e| format!("could not use port {}: {e}", options.port))?;
        println!("On your phone, open {}", address_for_phones(options.port));
        if options.bluetooth {
            tokio::spawn(phones::listen(door, options.port));
        }
        #[cfg(unix)]
        if options.cable {
            tokio::spawn(host::cable::listen(options.port));
        }
        if let Some(id) = last_output {
            tokio::spawn(async move { control.resume_output(&id).await });
        }
        tokio::select! {
            done = axum::serve(listener, server::routes(app)) => done.map_err(|e| e.to_string()),
            () = asked_to_stop() => Ok(()),
        }
    });
    // The other threads end with the program. Only unsaved settings need finishing.
    keep.save(true);
    done
}

/// Start a thread the program cannot do without. If it ends, so does the program, and the
/// system starts it afresh.
fn spawn(name: &'static str, work: impl FnOnce() + Send + 'static) {
    thread::spawn(move || {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
        eprintln!("The {name} thread stopped.");
        std::process::exit(1);
    });
}

async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let (Ok(mut term), Ok(mut int)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        ) {
            tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
            return;
        }
    }
    std::future::pending::<()>().await;
}

/// The address of this computer on the network phones are on.
fn address_for_phones(port: u16) -> String {
    // Sends nothing: it only asks which way traffic would leave.
    let ip = UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        socket.connect("192.0.2.1:9")?;
        socket.local_addr()
    });
    let host = ip.map_or("this computer's address".into(), |a| a.ip().to_string());
    match port {
        80 => format!("http://{host}"),
        _ => format!("http://{host}:{port}"),
    }
}

fn pretend(mut player: Player, guitar: &[f32], block: usize) {
    let mut sound = guitar.iter().copied().cycle();
    idle(block, |samples| {
        for (sample, x) in samples.iter_mut().zip(&mut sound) {
            *sample = x;
        }
        player.process(samples);
        true
    });
}

/// Run the interface whenever there is one, however often it is unplugged.
fn keep_playing(control: &Arc<Control>, mut player: Player, setup: &Setup) {
    if let Err(why) = hurry(80) {
        eprintln!("Sound cannot go ahead of other programs, which can cause dropouts: {why}");
    }
    let stats = player.stats();
    loop {
        let why = match Interface::open(setup) {
            Ok(mut interface) => {
                control.interface(Ok(interface.running.clone()));
                let each = |samples: &mut [f32]| {
                    player.process(samples);
                    true
                };
                interface.run(each, || {
                    stats.dropouts.fetch_add(1, Relaxed);
                })
            }
            Err(why) => Err(why),
        };
        if let Err(why) = why {
            control.interface(Err(why));
        }
        // Keep time without it, so that the page works and changes are not lost.
        let mut left = 2 * RATE as usize / setup.block;
        idle(setup.block, |samples| {
            player.process(samples);
            left = left.saturating_sub(1);
            left > 0
        });
    }
}

/// Send clicks out and time how long they take to come back.
fn measure(setup: &Setup) -> Result<(), String> {
    const APART: usize = RATE as usize / 2;
    const CLICKS: usize = 10;
    let mut interface = Interface::open(setup)?;
    println!(
        "Connect an output of {} to input {}. Turn off its direct monitoring.",
        interface.running.name,
        setup.input + 1
    );
    let _ = hurry(80);
    let mut heard = vec![0f32; APART * (CLICKS + 1)];
    let mut at = 0;
    let mut dropouts = 0;
    let each = |samples: &mut [f32]| {
        for sample in samples {
            if let Some(spot) = heard.get_mut(at) {
                *spot = *sample;
            }
            *sample = if at % APART == 0 { 0.5 } else { 0.0 };
            at += 1;
        }
        at < APART * (CLICKS + 1)
    };
    interface.run(each, || dropouts += 1)?;
    let mut delays: Vec<usize> = heard.chunks(APART).skip(1).filter_map(find_click).collect();
    delays.sort_unstable();
    if delays.len() < CLICKS / 2 {
        return Err("No clicks came back. Check the cable and turn both levels up.".into());
    }
    let middle = delays[delays.len() / 2];
    println!(
        "Round trip: {:.2} ms ({middle} samples). {} of {CLICKS} clicks heard, {dropouts} dropouts.",
        middle as f64 * 1000.0 / f64::from(RATE),
        delays.len(),
    );
    Ok(())
}

/// Where the click is, if it stands out from the noise.
fn find_click(sound: &[f32]) -> Option<usize> {
    let mean = sound.iter().map(|s| s.abs()).sum::<f32>() / sound.len() as f32;
    let (at, peak) = sound
        .iter()
        .map(|s| s.abs())
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    (peak > 0.01 && peak > mean * 30.0).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_are_told_from_noise() {
        let mut sound: Vec<f32> = (0..24_000)
            .map(|i| ((i * 7919) % 101) as f32 * 1e-5)
            .collect();
        assert_eq!(find_click(&sound), None);
        sound[431] = -0.2;
        assert_eq!(find_click(&sound), Some(431));
    }

    #[test]
    fn options_are_checked() {
        let read = |text: &str| options(text.split_whitespace().map(String::from));
        let good = read("--block 32 --input 2 --device hw:1").unwrap();
        assert_eq!((good.setup.block, good.setup.input), (32, 1));
        for bad in [
            "--block 0",
            "--block",
            "--input 0",
            "--loud",
            "--port 99999",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
