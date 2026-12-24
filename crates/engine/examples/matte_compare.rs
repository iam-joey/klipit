//! Compares the person cut-out of Apple's Vision with the open networks on still pictures: `cargo run --release -p clipkit-engine --example matte_compare -- a.png b.jpg`.
//! For each picture it prints the share of the picture that is a person, the time each took, and how much the two agree (intersection over union at 50%), and
//! writes `<picture>.vision.png`, `<picture>.modnet.png` and `<picture>.selfie.png` mattes beside it. Mac only for the Vision column; the networks are fetched on first use.
use std::path::Path;
use std::time::Instant;

use clipkit_engine::matte::{cut_out_still, onnx::Model};
use clipkit_engine::vision::Backend;

fn share(matte: &[u8]) -> f64 {
    matte.iter().map(|v| f64::from(*v)).sum::<f64>() / 255.0 / matte.len() as f64
}

fn iou(a: &[u8], b: &[u8]) -> f64 {
    let (mut both, mut either) = (0u64, 0u64);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (*x >= 128, *y >= 128);
        both += u64::from(x && y);
        either += u64::from(x || y);
    }
    if either == 0 {
        1.0
    } else {
        both as f64 / either as f64
    }
}

fn save(picture: &Path, name: &str, size: (usize, usize), matte: &[u8]) {
    let out = picture.with_extension(format!("{name}.png"));
    let mut ffmpeg = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-s",
            &format!("{}x{}", size.0, size.1),
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
        ])
        .arg(out)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    std::io::Write::write_all(&mut ffmpeg.stdin.take().unwrap(), matte).unwrap();
    ffmpeg.wait().unwrap();
}

fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    for name in std::env::args().skip(1) {
        let picture = Path::new(&name);
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "csv=p=0:s=x",
            ])
            .arg(picture)
            .output()
            .unwrap();
        let shape = String::from_utf8_lossy(&probe.stdout);
        let (w, h) = shape.trim().split_once('x').expect("ffprobe size");
        let shape = (w.parse().unwrap(), h.parse().unwrap());
        let mut found: Vec<(&str, (usize, usize), Vec<u8>, f64)> = Vec::new();
        #[cfg(target_os = "macos")]
        {
            let began = Instant::now();
            let (w, h, matte) = cut_out_still(picture, shape, Backend::Vision).expect("vision");
            found.push(("vision", (w, h), matte, began.elapsed().as_secs_f64()));
        }
        for model in [Model::Modnet, Model::Selfie] {
            std::env::set_var("CLIPKIT_MATTE_MODEL", model.spec().id);
            // The network is read the first time: time the second picture, which is what a clip's frames cost.
            let _ = cut_out_still(picture, shape, Backend::Onnx).expect("onnx");
            let began = Instant::now();
            let (w, h, matte) = cut_out_still(picture, shape, Backend::Onnx).expect("onnx");
            found.push((
                model.spec().id,
                (w, h),
                matte,
                began.elapsed().as_secs_f64(),
            ));
        }
        println!("{name} ({}x{})", shape.0, shape.1);
        for (label, size, matte, took) in &found {
            let against = found
                .first()
                .filter(|first| first.1 == *size && first.0 != *label)
                .map(|first| iou(&first.2, matte));
            println!(
                "  {label:7} person {:5.1}%  {:6.0} ms (with ffmpeg)  vs {}: {}",
                share(matte) * 100.0,
                took * 1000.0,
                found[0].0,
                against.map_or("-".into(), |v| format!("IoU {v:.3}"))
            );
            save(picture, label, *size, matte);
        }
    }
}
