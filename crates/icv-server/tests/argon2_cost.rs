//! How long argon2id takes with the default parameters and two cheaper
//! ones, on this machine. Not run by default; meant for release builds:
//!
//! ```sh
//! cargo test --release -p icv-server --test argon2_cost -- --ignored --nocapture
//! ```

use std::time::Instant;

use icv_server::PasswordParams;
use icv_server::password::hash_now;

#[test]
#[ignore = "a measurement; run in release with --ignored --nocapture"]
fn argon2id_cost() {
    let candidates = [
        ("default 64 MiB, t=3, p=1", PasswordParams::default()),
        (
            "46 MiB, t=1, p=1",
            PasswordParams {
                memory_kib: 46 * 1024,
                iterations: 1,
                parallelism: 1,
            },
        ),
        (
            "19 MiB, t=2, p=1",
            PasswordParams {
                memory_kib: 19 * 1024,
                iterations: 2,
                parallelism: 1,
            },
        ),
    ];
    for (name, params) in candidates {
        let mut times = Vec::new();
        for _ in 0..7 {
            let start = Instant::now();
            hash_now(params, "correct horse battery staple").unwrap();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "argon2id {name}: median {:.0} ms, min {:.0} ms, max {:.0} ms",
            times[times.len() / 2],
            times[0],
            times[times.len() - 1]
        );
    }
}
