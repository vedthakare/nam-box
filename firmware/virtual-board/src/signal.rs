//! A signal in which every sample is different, so that a lost or repeated one shows.

use std::io::Write;

/// Write 24-bit samples that count up from 1. SEND, the fifth channel, counts down.
pub fn make(channels: i32, seconds: i32) {
    let mut bytes = Vec::new();
    for n in 1..=seconds * logic::RATE as i32 {
        for channel in 0..channels {
            let sample = if channel == 4 { -n } else { n };
            bytes.extend(&sample.to_le_bytes()[..3]);
        }
    }
    std::io::stdout().write_all(&bytes).expect("somewhere to write");
}

/// Check a two-channel recording of it that came back through the cables: LEFT on GUITAR, and SEND
/// on RETURN, which must be silent when only two channels were played.
pub fn check(file: &str, channels: i32, seconds: i32) {
    let bytes = std::fs::read(file).expect("a recording");
    let sample = |b: &[u8]| i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
    let frames: Vec<_> = bytes
        .as_chunks::<6>()
        .0
        .iter()
        .map(|f| (sample(f), sample(&f[3..])))
        .collect();
    let (mut best, mut run, mut breaks) = (0, 0, 0);
    for pair in frames.windows(2) {
        let ((before, _), (guitar, returned)) = (pair[0], pair[1]);
        let sent = if channels > 4 { -guitar } else { 0 };
        if before > 0 && guitar == before + 1 && returned == sent {
            run += 1;
        } else {
            // The fades at each end also land here, so only a long run that ends counts.
            breaks += usize::from(run > 1000);
            run = 0;
        }
        best = best.max(run);
    }
    println!(
        "check: {} frames recorded, longest perfect run {best}, long runs {breaks}",
        frames.len()
    );
    // The fade in takes 64.
    let good = best >= seconds * logic::RATE as i32 - 100;
    println!("check: {}", if good { "GOOD" } else { "BAD" });
}
