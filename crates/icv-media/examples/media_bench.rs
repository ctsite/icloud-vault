//! Measures how long thumbnails, previews, posters and web videos take,
//! and the tools' peak memory, on synthetic media: a 12 MP JPEG and HEIC,
//! and 10-second 1080p and 4K HEVC (10-bit, HLG) clips. Needs libvips,
//! ffmpeg (with libx265 to make the clips) and ffprobe; run it in the
//! development container:
//!
//! ```sh
//! scripts/container-test.sh --run cargo run --release -p icv-media --example media_bench -- \
//!     --samples /target/bench-samples --runs 3
//! ```
//!
//! The samples are made once and kept in `--samples`. Times are of the
//! tool runs; memory is each run's peak resident size, sampled from
//! `/proc` (Linux).

#[path = "../tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use icv_media::{Derivative, MediaConfig, Purpose};

struct Args {
    samples: PathBuf,
    runs: usize,
    threads: u32,
    skip_4k: bool,
}

fn args() -> Args {
    let mut a = Args {
        samples: std::env::temp_dir().join("icv-bench-samples"),
        runs: 3,
        threads: 2,
        skip_4k: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--samples" => a.samples = it.next().expect("--samples DIR").into(),
            "--runs" => a.runs = it.next().expect("--runs N").parse().expect("a number"),
            "--threads" => a.threads = it.next().expect("--threads N").parse().expect("a number"),
            "--skip-4k" => a.skip_4k = true,
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|_| "n/a".into())
}

/// A noisy test pattern, so the encoders and decoders do work close to a
/// photo's.
fn photo_jpeg(dir: &Path) -> PathBuf {
    let p = dir.join("photo-12mp.jpg");
    if !p.exists() {
        tool(
            "ffmpeg",
            &[
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=4032x3024",
                "-vf",
                "noise=alls=12:allf=t",
                "-frames:v",
                "1",
                "-q:v",
                "2",
                "-f",
                "image2",
                "-update",
                "1",
                &format!("file:{}", s(&p)),
            ],
        );
        let with_exif = jpeg_with_exif(&std::fs::read(&p).unwrap(), &ExifSpec::phone(1));
        std::fs::write(&p, with_exif).unwrap();
    }
    p
}

fn photo_heic(dir: &Path, jpeg: &Path) -> PathBuf {
    let p = dir.join("photo-12mp.heic");
    if !p.exists() {
        vips_copy(jpeg, &p, "[compression=hevc,Q=50]");
    }
    p
}

fn hevc_clip(dir: &Path, name: &str, w: u32, h: u32, hdr: bool) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        let size = format!("testsrc2=size={w}x{h}:rate=30:duration=10");
        tool(
            "ffmpeg",
            &[
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &size,
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=10",
                "-vf",
                if hdr {
                    "noise=alls=6:allf=t,setparams=color_trc=arib-std-b67:color_primaries=bt2020:colorspace=bt2020nc"
                } else {
                    "noise=alls=6:allf=t"
                },
                "-c:v",
                "libx265",
                "-preset",
                "ultrafast",
                "-crf",
                "24",
                "-x265-params",
                "log-level=error",
                "-pix_fmt",
                if hdr { "yuv420p10le" } else { "yuv420p" },
                "-tag:v",
                "hvc1",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                &format!("file:{}", s(&p)),
            ],
        );
    }
    p
}

struct Row {
    what: String,
    times: Vec<Duration>,
    rss: Option<u64>,
    note: String,
}

fn measure(what: &str, runs: usize, mut f: impl FnMut() -> Derivative) -> Row {
    let mut times = Vec::new();
    let mut rss = None;
    let mut note = String::new();
    for _ in 0..runs {
        let start = Instant::now();
        let d = f();
        times.push(start.elapsed());
        rss = rss.max(d.peak_rss);
        note = format!(
            "{}×{} {} {} KiB",
            d.width,
            d.height,
            d.format,
            d.size / 1024
        );
        if d.tonemapped {
            note.push_str(" tone-mapped");
        }
        let _ = std::fs::remove_file(&d.path);
    }
    times.sort();
    Row {
        what: what.into(),
        times,
        rss,
        note,
    }
}

fn main() {
    let a = args();
    std::fs::create_dir_all(&a.samples).unwrap();
    let mut config = MediaConfig::default();
    config.limits.threads = a.threads;
    let Some(p) = processor_with("media_bench", config) else {
        eprintln!("media_bench: needs libvips, ffmpeg and ffprobe");
        std::process::exit(2);
    };
    for line in p.capabilities().summary() {
        println!("{line}");
    }
    println!(
        "threads per tool run: {}, nice: {:?}",
        a.threads,
        p.config().limits.nice
    );
    println!("load average before samples: {}", loadavg());
    let gen_start = Instant::now();
    let jpeg = photo_jpeg(&a.samples);
    let heic = photo_heic(&a.samples, &jpeg);
    let clip1080 = hevc_clip(&a.samples, "clip-1080p-hevc-hlg.mov", 1920, 1080, true);
    let clip4k =
        (!a.skip_4k).then(|| hevc_clip(&a.samples, "clip-4k-hevc-hlg.mov", 3840, 2160, true));
    // For comparing RAW support of other builds; not measured here.
    let dng = a.samples.join("raw-synthetic.dng");
    if !dng.exists() {
        std::fs::write(&dng, synthetic_dng(640, 480, &ExifSpec::phone(1))).unwrap();
    }
    println!("samples ready in {:?}", gen_start.elapsed());
    for f in [Some(&jpeg), Some(&heic), Some(&clip1080), clip4k.as_ref()]
        .into_iter()
        .flatten()
    {
        println!(
            "  {} {} KiB",
            f.file_name().unwrap().to_string_lossy(),
            std::fs::metadata(f).unwrap().len() / 1024
        );
    }
    println!("load average before runs: {}", loadavg());

    let out = tempfile::tempdir().unwrap();
    let o = out.path().to_path_buf();
    let mut rows = Vec::new();
    for (name, src) in [("JPEG 12 MP", &jpeg), ("HEIC 12 MP", &heic)] {
        rows.push(measure(&format!("{name} → thumb"), a.runs, || {
            p.still(src, &o, Purpose::Thumb, None).unwrap()
        }));
        rows.push(measure(&format!("{name} → preview"), a.runs, || {
            p.still(src, &o, Purpose::Preview, None).unwrap()
        }));
        let start = Instant::now();
        for _ in 0..a.runs {
            p.metadata(src, None).unwrap();
        }
        println!(
            "{name} metadata (pure Rust): {:?} per file",
            start.elapsed() / a.runs as u32
        );
    }
    // What tone mapping and the output size cost: an SDR clip, and the
    // HDR clip made into 720p.
    let sdr = hevc_clip(&a.samples, "clip-1080p-hevc-sdr.mov", 1920, 1080, false);
    rows.push(measure(
        "1080p HEVC SDR 10 s → web video",
        a.runs.min(2),
        || p.web_video(&sdr, &o, None, &mut |_| {}).unwrap().unwrap(),
    ));
    let mut small = p.config().clone();
    small.video.max_short_side = 720;
    let p720 = icv_media::MediaProcessor::new(small, p.capabilities().clone());
    rows.push(measure(
        "1080p HEVC HLG 10 s → web video at 720p",
        a.runs.min(2),
        || {
            p720.web_video(&clip1080, &o, None, &mut |_| {})
                .unwrap()
                .unwrap()
        },
    ));
    let mut clips = vec![("1080p HEVC HLG 10 s", clip1080.clone())];
    if let Some(c) = &clip4k {
        clips.push(("4K HEVC HLG 10 s", c.clone()));
    }
    for (name, src) in &clips {
        rows.push(measure(&format!("{name} → poster"), a.runs, || {
            p.poster(src, &o).unwrap()
        }));
        rows.push(measure(&format!("{name} → video thumb"), a.runs, || {
            p.video_thumb(src, &o).unwrap()
        }));
        rows.push(measure(
            &format!("{name} → web video"),
            a.runs.min(2),
            || p.web_video(src, &o, None, &mut |_| {}).unwrap().unwrap(),
        ));
    }
    println!("load average after runs: {}", loadavg());
    if let Ok(peak) = std::fs::read_to_string("/sys/fs/cgroup/memory/memory.max_usage_in_bytes") {
        println!(
            "container memory peak (cgroup v1, whole container incl. sample making): {} MiB",
            peak.trim().parse::<u64>().unwrap_or(0) >> 20
        );
    }
    println!();
    println!("| work | median | min | max | peak RSS | output |");
    println!("|---|---|---|---|---|---|");
    for r in rows {
        let med = r.times[r.times.len() / 2];
        println!(
            "| {} | {:.2} s | {:.2} s | {:.2} s | {} | {} |",
            r.what,
            med.as_secs_f64(),
            r.times[0].as_secs_f64(),
            r.times[r.times.len() - 1].as_secs_f64(),
            r.rss.map_or("n/a".into(), |b| format!("{} MiB", b >> 20)),
            r.note
        );
    }
}
