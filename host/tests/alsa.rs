//! Runs the real sound card code against ALSA's file plugin, which plays into one file and
//! records from another. It proves the plumbing, not the timing.
#![cfg(target_os = "linux")]

use host::sound::{Interface, Setup};
use std::io::Write;

#[test]
fn the_guitar_goes_in_one_input_and_out_of_every_output() {
    let folder = std::env::temp_dir().join(format!("nam-alsa-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = |name: &str| folder.join(name).display().to_string();
    // Two inputs: silence in the first, a ramp in the second.
    let mut recorded = Vec::new();
    for i in 0..48_000i32 {
        recorded.extend(0i32.to_le_bytes());
        recorded.extend(((i % 1000) << 16).to_le_bytes());
    }
    std::fs::write(path("in"), recorded).unwrap();
    let config = format!(
        "pcm.null {{ type null }}\nctl.null {{ type null }}\n\
         pcm.box {{ type asym\n\
         playback.pcm {{ type file slave.pcm null file \"{}\" format raw }}\n\
         capture.pcm {{ type file slave.pcm null file /dev/null infile \"{}\" format raw }} }}\n",
        path("out"),
        path("in"),
    );
    let mut file = std::fs::File::create(path("conf")).unwrap();
    file.write_all(config.as_bytes()).unwrap();
    std::env::set_var("ALSA_CONFIG_PATH", path("conf"));

    let setup = Setup {
        device: Some("box".into()),
        input: 1,
        block: 64,
        buffers: 3,
    };
    let mut interface = Interface::open(&setup).unwrap();
    assert_eq!(interface.running.block, 64);
    assert_eq!(interface.running.held, 64 * 4);
    let (mut blocks, mut heard) = (0, Vec::new());
    let each = |samples: &mut [f32]| {
        heard.extend_from_slice(samples);
        samples.iter_mut().for_each(|s| *s *= 0.5);
        blocks += 1;
        blocks < 100
    };
    interface.run(each, || panic!("a dropout")).unwrap();
    drop(interface);
    for (i, &x) in heard.iter().enumerate() {
        assert_eq!(x, ((i % 1000) as i32 * 65_536) as f32 / 2_147_483_648.0);
    }
    let played = std::fs::read(path("out")).unwrap();
    let played: Vec<i32> = played
        .chunks(4)
        .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    // Three blocks of silence to begin with, then the guitar at half level on both sides.
    assert!(played[..64 * 3 * 2].iter().all(|&s| s == 0));
    for (i, pair) in played[64 * 3 * 2..].chunks(2).enumerate() {
        let want = (i % 1000) as f64 * 32_768.0;
        assert!((f64::from(pair[0]) - want).abs() < 4.0, "{i}: {pair:?}");
        assert_eq!(pair[0], pair[1]);
    }

    let missing = Setup {
        device: Some("nothing".into()),
        ..setup.clone()
    };
    let why = Interface::open(&missing).err().unwrap();
    assert!(why.contains("not plugged in"), "{why}");
    let far = Setup { input: 5, ..setup };
    let why = Interface::open(&far).err().unwrap();
    assert!(why.contains("2 inputs"), "{why}");
    std::fs::remove_dir_all(&folder).unwrap();
}
