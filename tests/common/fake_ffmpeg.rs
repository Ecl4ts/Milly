//! Stands in for ffmpeg and ffprobe in `tests/ffmpeg.rs`, which compiles it.

use std::io::{Write, copy, stdin, stdout};

fn page(packet: &[u8]) {
    let mut page = b"OggS".to_vec();
    page.extend([0; 22]);
    page.push((packet.len() / 255 + 1) as u8);
    page.extend(vec![255; packet.len() / 255]);
    page.push((packet.len() % 255) as u8);
    page.extend(packet);
    stdout().write_all(&page).unwrap();
}

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    if args.contains("-show_streams") {
        if !args.contains("song") {
            std::process::exit(1);
        }
        println!(r#"{{"streams": [{{"codec_name": "opus", "bit_rate": "96000"}}]}}"#);
    } else if args.contains("-hide_banner") {
        eprintln!("  Stream #0:0: Audio: vorbis, 48000 Hz, stereo, fltp, 160 kb/s");
    } else if args.contains("broken") {
        eprintln!("broken: No such file or directory");
        std::process::exit(3);
    } else if args.contains("-f opus") {
        page(b"OpusHead");
        page(b"OpusTags");
        page(args.as_bytes());
    } else {
        copy(&mut stdin(), &mut stdout()).unwrap();
    }
}
