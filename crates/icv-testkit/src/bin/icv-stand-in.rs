//! Stand-ins for Apple and GitHub, run as a program for tests driven from
//! outside (the website's full-stack tests): Apple's sign-in service and
//! iCloud Photos with a deterministic synthetic library on one loopback
//! port, GitHub's releases API on another. Not part of the service or its
//! image.
//!
//! ```text
//! icv-stand-in [--items N] [--apple-id ID]... [--password PW] [--code CODE]
//!              [--gone N] [--failure KIND]... [--release VERSION]
//!              [--github normal|failing|rate-limited] [--png N] [--any-session]
//!              [--drive] [--shared-albums]
//! ```
//!
//! It prints the environment for `icloud-vault serve` (a debug build),
//! then a line of JSON with the same and the accounts, and runs until it
//! is stopped:
//!
//! ```text
//! ICV_TEST_ICLOUD_BASE=http://127.0.0.1:50001
//! ICV_TEST_GITHUB_API=http://127.0.0.1:50002
//! {"icloud":"http://127.0.0.1:50001","github":"http://127.0.0.1:50002",...}
//! ```
//!
//! The code an Apple ID's devices show is `GET <icloud>/_stand-in/code?appleId=<id>`
//! (or always `--code`). See `docs/testing-stand-in.md`.

use std::process::ExitCode;
use std::time::Duration;

use icv_testkit::AppleAccount;
use icv_testkit::apple::{AuthFault, AuthStep};
use icv_testkit::github::{FakeGithub, GithubMode};
use icv_testkit::icloud::{Endpoint, Fake, Fault};
use icv_testkit::library;
use serde_json::json;

const USAGE: &str =
    "usage: icv-stand-in [--items N] [--apple-id ID]... [--password PW] [--code CODE]
                    [--gone N] [--failure KIND]... [--release VERSION]
                    [--github normal|failing|rate-limited] [--png N] [--any-session]
                    [--drive] [--shared-albums]

  --items N         items of the synthetic library (default 60)
  --apple-id ID     an Apple ID that signs in (default ann@example.invalid; repeat for more,
                    all see the same library)
  --password PW     their password (default: stand-in password)
  --code CODE       the code the devices always show (default: a new random one each time,
                    readable at <icloud>/_stand-in/code?appleId=ID)
  --gone N          N items leave iCloud once the first sync has listed and downloaded
                    the library (half to Recently Deleted, half for good)
  --failure KIND    locked, security-key, adp, web-access-off, sms-only, repair-needed,
                    sign-in-throttled, photos-throttled, photos-unavailable, bad-downloads
  --release VER     GitHub lists a release VER of the service and the package
  --github MODE     how GitHub answers: normal (default), failing, rate-limited
  --png N           N more items: PNG screenshots
  --any-session     /validate takes any session (for probes run with a made-up one)
  --drive           iCloud Drive holds a small sample (folders, files, two app libraries)
  --shared-albums   two shared albums (one the account shares, one shared with it)";

struct Options {
    items: usize,
    apple_ids: Vec<String>,
    password: String,
    code: Option<String>,
    gone: usize,
    failures: Vec<String>,
    release: Option<String>,
    github: GithubMode,
    png: usize,
    any_session: bool,
    drive: bool,
    shared_albums: bool,
}

fn parse() -> Result<Options, String> {
    let mut o = Options {
        items: 60,
        apple_ids: Vec::new(),
        password: "stand-in password".into(),
        code: None,
        gone: 0,
        failures: Vec::new(),
        release: None,
        github: GithubMode::Normal,
        png: 0,
        any_session: false,
        drive: false,
        shared_albums: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--items" => o.items = value()?.parse().map_err(|_| "--items is a number")?,
            "--apple-id" => o.apple_ids.push(value()?),
            "--password" => o.password = value()?,
            "--code" => {
                let c = value()?;
                if c.len() != 6 || !c.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("--code is six digits".into());
                }
                o.code = Some(c);
            }
            "--gone" => o.gone = value()?.parse().map_err(|_| "--gone is a number")?,
            "--failure" => o.failures.push(value()?),
            "--release" => o.release = Some(value()?),
            "--png" => o.png = value()?.parse().map_err(|_| "--png is a number")?,
            "--any-session" => o.any_session = true,
            "--drive" => o.drive = true,
            "--shared-albums" => o.shared_albums = true,
            "--github" => {
                o.github = match value()?.as_str() {
                    "normal" => GithubMode::Normal,
                    "failing" => GithubMode::Failing,
                    "rate-limited" => GithubMode::RateLimited {
                        reset_epoch_s: 4_102_444_800,
                    },
                    other => return Err(format!("unknown --github {other}")),
                }
            }
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if o.apple_ids.is_empty() {
        o.apple_ids.push("ann@example.invalid".into());
    }
    Ok(o)
}

/// Makes items leave iCloud once the first sync has listed the library
/// and downloaded its files (nothing more asked for a few seconds).
fn leave_later(fake: Fake, assets: Vec<String>) {
    std::thread::spawn(move || {
        let mut last = (0, 0);
        let mut quiet = 0;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = (
                fake.count(Endpoint::ZoneChanges),
                fake.count(Endpoint::Download),
            );
            if now.0 > 0 && now == last {
                quiet += 1;
            } else {
                quiet = 0;
            }
            last = now;
            if quiet >= 5 {
                break;
            }
        }
        let half = assets.len() / 2;
        for (i, a) in assets.iter().enumerate() {
            if i < half {
                fake.trash(a);
            } else {
                fake.expunge(a);
            }
        }
        eprintln!("icv-stand-in: {} items left iCloud", assets.len());
    });
}

fn main() -> ExitCode {
    let o = match parse() {
        Ok(o) => o,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("icv-stand-in: {e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let fake = Fake::start();
    let synthetic = library::populate(&fake, 0, o.items);
    for n in 0..o.png {
        let mut item = icv_testkit::NewItem::photo(900_000 + n as u64);
        item.uti = "public.png";
        item.filename = format!("Screenshot {n}.png");
        item.screenshot = true;
        // Their numbers are far from the library's: dates of their own,
        // a few a day from the start of 2025 (not a century ahead).
        item.taken_ms = 1_735_689_600_000 + n as i64 * 6 * 3_600_000;
        fake.add(900_000 + n as u64, item);
    }
    if o.drive {
        fake.drive_sample();
    }
    if o.shared_albums {
        fake.shared_albums_sample();
    }
    fake.apple(|i| {
        // A session must come from a sign-in, as with Apple.
        i.strict = true;
        i.fixed_code.clone_from(&o.code);
    });
    for id in &o.apple_ids {
        let mut a = AppleAccount::new(id, &o.password);
        for f in &o.failures {
            match f.as_str() {
                "locked" => a.locked = true,
                "security-key" => a.security_keys = true,
                "adp" => a.adp = true,
                "web-access-off" => a.web_access = false,
                "sms-only" => a.trusted_devices = 0,
                "repair-needed" => a.repair_needed = true,
                _ => {}
            }
        }
        fake.add_apple_account(a);
    }
    if o.any_session {
        fake.apple(|i| i.strict = false);
    }
    for f in &o.failures {
        match f.as_str() {
            "locked" | "security-key" | "adp" | "web-access-off" | "sms-only" | "repair-needed" => {
            }
            "sign-in-throttled" => {
                fake.apple(|i| i.fail_next(AuthStep::SignInInit, AuthFault::Throttled(60)));
            }
            "photos-throttled" => {
                fake.fail_next(
                    Endpoint::ZoneChanges,
                    Fault::Status(503, "THROTTLED", Some(30)),
                );
            }
            "photos-unavailable" => {
                for _ in 0..20 {
                    fake.fail_next(Endpoint::Zones, Fault::Status(500, "INTERNAL_ERROR", None));
                }
            }
            "bad-downloads" => {
                for item in synthetic.items.iter().step_by(7) {
                    let key = fake.item(&item.asset).original;
                    fake.fail_file(&key, Fault::Corrupt);
                }
            }
            other => {
                eprintln!("icv-stand-in: unknown --failure {other}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if o.gone > 0 {
        let assets: Vec<String> = synthetic
            .items
            .iter()
            .filter(|i| !i.hidden)
            .take(o.gone)
            .map(|i| i.asset.clone())
            .collect();
        leave_later(fake.clone(), assets);
    }
    let github = FakeGithub::start();
    github.set_mode(o.github);
    if let Some(v) = &o.release {
        for repo in ["ctsite/icloud-vault", "ctsite/icloud-vault-qnap"] {
            github.set_releases(
                repo,
                vec![FakeGithub::release(
                    v,
                    false,
                    "A release of the stand-in.",
                    Some(&format!("ghcr.io/ctsite/icloud-vault:{v}")),
                )],
            );
        }
    }
    println!("ICV_TEST_ICLOUD_BASE={}", fake.base());
    println!("ICV_TEST_GITHUB_API={}", github.base());
    let kinds = |k: library::Kind| synthetic.items.iter().filter(|i| i.kind == k).count();
    println!(
        "{}",
        json!({
            "icloud": fake.base(),
            "github": github.base(),
            "codeUrl": format!("{}/_stand-in/code?appleId=", fake.base()),
            "appleIds": o.apple_ids,
            "password": o.password,
            "code": o.code,
            "items": synthetic.items.len(),
            "hidden": synthetic.items.iter().filter(|i| i.hidden).count(),
            "videos": kinds(library::Kind::Video),
            "livePhotos": kinds(library::Kind::LivePhoto),
            "heic": kinds(library::Kind::Heic),
            "screenshots": kinds(library::Kind::Screenshot),
            "albums": synthetic.albums.iter().map(|(_, n, m)| json!({"name": n, "items": m.len()})).collect::<Vec<_>>(),
            // Named people and how many items not hidden show them.
            "people": synthetic.people.iter().filter_map(|(_, n, shown)| {
                let n = n.as_ref()?;
                let visible = shown.iter().filter(|a| synthetic.items.iter().any(|i| &i.asset == *a && !i.hidden)).count();
                Some(json!({"name": n, "items": visible}))
            }).collect::<Vec<_>>(),
            "gone": o.gone,
        })
    );
    loop {
        std::thread::park();
    }
}
