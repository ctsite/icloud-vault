//! Makes the place table from GeoNames' dumps and OpenCC's tables (run by
//! `scripts/geodata.sh`, which downloads them):
//!
//! ```sh
//! cargo run --release -p icv-geo --example geodata -- \
//!     --geonames DIR --opencc DIR --version 20261128 \
//!     [--source TEXT]... --out crates/icv-geo/data/places.tsv
//! ```
//!
//! `--geonames` holds `countryInfo.txt`, `allCountries.txt` and
//! `alternateNamesV2.txt` (unzipped); `--opencc` holds `STCharacters.txt`,
//! `STPhrases.txt`, `JPShinjitaiCharacters.txt` and `JPShinjitaiPhrases.txt`.

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::process::ExitCode;

use icv_geo::generate::{Conversions, Options, generate};

fn main() -> ExitCode {
    let mut geonames = None;
    let mut opencc = None;
    let mut out = None;
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_default();
        match a.as_str() {
            "--geonames" => geonames = Some(PathBuf::from(value())),
            "--opencc" => opencc = Some(PathBuf::from(value())),
            "--out" => out = Some(PathBuf::from(value())),
            "--version" => options.version = value().parse().unwrap_or(0),
            "--source" => options.sources.push(value()),
            _ => {
                eprintln!("geodata: unknown argument {a}");
                return ExitCode::from(2);
            }
        }
    }
    let (Some(geonames), Some(opencc), Some(out)) = (geonames, opencc, out) else {
        eprintln!("geodata: --geonames, --opencc and --out are needed");
        return ExitCode::from(2);
    };
    if options.version < 20000101 {
        eprintln!("geodata: --version is the snapshot date, YYYYMMDD");
        return ExitCode::from(2);
    }
    let read = |name: &str| {
        std::fs::read_to_string(opencc.join(name))
            .unwrap_or_else(|e| panic!("cannot read {name}: {e}"))
    };
    let conversions = Conversions::from_opencc(
        &read("STCharacters.txt"),
        &read("STPhrases.txt"),
        &read("JPShinjitaiCharacters.txt"),
        &read("JPShinjitaiPhrases.txt"),
    );
    let open = |name: &str| {
        let f =
            File::open(geonames.join(name)).unwrap_or_else(|e| panic!("cannot open {name}: {e}"));
        BufReader::with_capacity(1 << 20, f)
    };
    let table = match generate(
        open("countryInfo.txt"),
        open("allCountries.txt"),
        open("alternateNamesV2.txt"),
        &conversions,
        &options,
    ) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("geodata: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = icv_geo::Geocoder::from_table(&table) {
        eprintln!("geodata: the table does not compile: {e}");
        return ExitCode::FAILURE;
    }
    if let Err(e) = std::fs::write(&out, table) {
        eprintln!("geodata: cannot write {}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
