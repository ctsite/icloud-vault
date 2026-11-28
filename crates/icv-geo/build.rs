//! Compiles the place table (`data/places.tsv`) into the compact form the
//! program reads (`OUT_DIR/places.bin`), checking it on the way: a table
//! that does not compile fails the build. `ICV_GEO_TABLE` names another
//! table (a test of a new snapshot, say).

#[path = "src/compile.rs"]
#[allow(dead_code)]
mod compile;

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/compile.rs");
    println!("cargo:rerun-if-env-changed=ICV_GEO_TABLE");
    let table = match std::env::var_os("ICV_GEO_TABLE").filter(|t| !t.is_empty()) {
        Some(t) => PathBuf::from(t),
        None => PathBuf::from("data/places.tsv"),
    };
    println!("cargo:rerun-if-changed={}", table.display());
    let text = std::fs::read_to_string(&table)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", table.display()));
    let bytes = compile::compile(&text).unwrap_or_else(|e| panic!("{}: {e}", table.display()));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(out.join("places.bin"), bytes).expect("cannot write OUT_DIR/places.bin");
}
