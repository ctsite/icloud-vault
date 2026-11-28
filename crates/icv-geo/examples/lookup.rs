//! Names positions with the place data built into the program, one per
//! line of standard input (`label|latitude|longitude`), to see what a
//! snapshot gives:
//!
//! ```sh
//! cargo run -p icv-geo --example lookup < positions.txt
//! ```

use std::io::BufRead;

use icv_geo::{Geocoder, Names};

fn zh(n: &Names<'_>) -> String {
    n.zh_hant.unwrap_or(n.en).to_owned()
}

fn main() {
    let g = Geocoder::embedded();
    let [c, r, l, p] = g.counts();
    println!(
        "data {}: {c} countries, {r} regions, {l} localities, {p} points",
        g.version()
    );
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let f: Vec<&str> = line.split('|').collect();
        let [label, lat, lon] = f[..] else { continue };
        let (Ok(lat), Ok(lon)) = (lat.trim().parse::<f64>(), lon.trim().parse::<f64>()) else {
            continue;
        };
        match g.lookup(lat, lon) {
            None => println!("{label} | - | - | -"),
            Some(p) => {
                let parts = [p.locality, p.region, Some(p.country)];
                let en: Vec<&str> = parts.iter().flatten().map(|n| n.en).collect();
                let zh: Vec<String> = parts.iter().rev().flatten().map(zh).collect();
                println!(
                    "{label} | {:.1} km | {} | {} | {}",
                    p.distance_km,
                    zh.join(" "),
                    en.join(", "),
                    p.key()
                );
            }
        }
    }
}
