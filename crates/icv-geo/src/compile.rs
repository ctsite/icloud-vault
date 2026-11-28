//! The place table (`data/places.tsv`, text) compiled into the compact form
//! the program reads (bytes, little-endian). Used by the build script and,
//! for tests, by the library itself; it needs nothing beyond `std`.
//!
//! # The table
//!
//! UTF-8, one record per line, fields separated by tabs. Empty lines and
//! lines starting with `#` are comments.
//!
//! ```text
//! version  <YYYYMMDD>                     the data's snapshot date
//! source   <anything>                     where the data came from (ignored)
//! C  <cc> <en> <zh> <aliases>             a country (ISO 3166-1 alpha-2)
//! R  <id> <cc> <en> <zh> <aliases>        a region of a country
//! L  <id> <region id|0> <cc> <en> <zh> <aliases> <size> [<lat> <lon>]
//!                                         a city, town or district, and
//!                                         optionally its own position
//! P  <lat> <lon> <locality id>            one more position of a locality
//! ```
//!
//! `zh` is the Traditional Chinese name, empty when there is none.
//! `aliases` are more names to search by, separated by `|`. `size` (0–255)
//! weighs a locality by its population: a big city wins over a village
//! next to it farther from its centre. Ids are any positive numbers unique
//! per kind (GeoNames ids).
//!
//! # The compact form
//!
//! A header, then fixed-size records, then the strings:
//!
//! ```text
//! magic "ICVGEO\0\x01", version u32,
//! counts: countries, regions, localities, points, strings, string bytes (u32 each)
//! countries  [code u8×2, 0 u8×2, en, zh, aliases]             16 bytes
//! regions    [country, en, zh, aliases, id]                   20 bytes
//! localities [region, country, en, zh, aliases, id]           24 bytes
//! points     [x i32, y i32, z i32, locality u24 | size u8<<24] 16 bytes
//! string ends (u32 each), string bytes
//! ```
//!
//! Strings are numbered, each stored once; `u32::MAX` is "none". A point
//! is the position as a unit vector in fixed point (2^30 is 1). The points
//! are ordered as an implicit k-d tree: the middle point of a range splits
//! it on axis `depth % 3`, the points before it are not greater on that
//! axis and those after it not smaller.

use std::collections::HashMap;
use std::fmt;

pub const MAGIC: &[u8; 8] = b"ICVGEO\x00\x01";
pub const HEADER: usize = 8 + 4 * 7;
pub const COUNTRY: usize = 16;
pub const REGION: usize = 20;
pub const LOCALITY: usize = 24;
pub const POINT: usize = 16;
pub const NONE: u32 = u32::MAX;
/// Fixed-point scale of the unit vectors.
pub const SCALE: f64 = (1u32 << 30) as f64;
/// Localities at most (24 bits in a point).
pub const MAX_LOCALITIES: usize = 1 << 24;

/// Why a table does not compile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for CompileError {}

/// The unit vector of a position, in fixed point.
pub fn unit_vector(lat: f64, lon: f64) -> [i32; 3] {
    let (la, lo) = (lat.to_radians(), lon.to_radians());
    let v = [la.cos() * lo.cos(), la.cos() * lo.sin(), la.sin()];
    // |v| <= 1, so each fits: 2^30 < i32::MAX.
    v.map(|c| (c * SCALE).round() as i32)
}

#[derive(Default)]
struct Strings {
    index: HashMap<String, u32>,
    list: Vec<String>,
}

impl Strings {
    fn add(&mut self, s: &str) -> u32 {
        if s.is_empty() {
            return NONE;
        }
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = u32::try_from(self.list.len()).expect("fewer than 2^32 strings");
        self.index.insert(s.to_owned(), i);
        self.list.push(s.to_owned());
        i
    }
}

struct Names {
    en: u32,
    zh: u32,
    aliases: u32,
}

struct Country {
    code: [u8; 2],
    names: Names,
}

struct Region {
    country: u32,
    names: Names,
    id: u32,
}

struct Locality {
    region: u32,
    country: u32,
    names: Names,
    id: u32,
    size: u8,
}

/// Compiles the text of a place table.
pub fn compile(text: &str) -> Result<Vec<u8>, CompileError> {
    let mut version: Option<u32> = None;
    let mut strings = Strings::default();
    let mut countries: Vec<Country> = Vec::new();
    let mut country_ix: HashMap<String, u32> = HashMap::new();
    let mut regions: Vec<Region> = Vec::new();
    let mut region_ix: HashMap<u32, u32> = HashMap::new();
    let mut localities: Vec<Locality> = Vec::new();
    let mut locality_ix: HashMap<u32, u32> = HashMap::new();
    // Positions with the locality's id, resolved once all are read.
    let mut pending: Vec<(usize, [i32; 3], u32)> = Vec::new();

    for (n, line) in text.lines().enumerate() {
        let line_no = n + 1;
        let err = |message: String| CompileError {
            line: line_no,
            message,
        };
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let want = |count: &[usize]| -> Result<(), CompileError> {
            if count.contains(&f.len()) {
                Ok(())
            } else {
                Err(err(format!("{} fields, expected {count:?}", f.len())))
            }
        };
        let id = |s: &str| -> Result<u32, CompileError> {
            s.parse::<u32>()
                .ok()
                .filter(|v| *v > 0 && *v != NONE)
                .ok_or_else(|| err(format!("{s:?} is not an id")))
        };
        let country = |cc: &str, ix: &HashMap<String, u32>| -> Result<u32, CompileError> {
            ix.get(cc)
                .copied()
                .ok_or_else(|| err(format!("country {cc:?} is not defined above")))
        };
        let position = |lat: &str, lon: &str| -> Result<[i32; 3], CompileError> {
            let (Ok(la), Ok(lo)) = (lat.parse::<f64>(), lon.parse::<f64>()) else {
                return Err(err(format!("{lat:?} {lon:?} is not a position")));
            };
            if !(-90.0..=90.0).contains(&la) || !(-180.0..=180.0).contains(&lo) {
                return Err(err(format!("{la} {lo} is outside the globe")));
            }
            Ok(unit_vector(la, lo))
        };
        match f[0] {
            "version" => {
                want(&[2])?;
                version = Some(
                    f[1].parse()
                        .map_err(|_| err(format!("{:?} is not a version", f[1])))?,
                );
            }
            "source" => {}
            "C" => {
                want(&[5])?;
                let code: [u8; 2] = f[1]
                    .as_bytes()
                    .try_into()
                    .ok()
                    .filter(|c: &[u8; 2]| c.iter().all(u8::is_ascii_uppercase))
                    .ok_or_else(|| err(format!("{:?} is not a country code", f[1])))?;
                if f[2].is_empty() {
                    return Err(err("a country without a name".into()));
                }
                let ix = u32::try_from(countries.len()).expect("few countries");
                if country_ix.insert(f[1].to_owned(), ix).is_some() {
                    return Err(err(format!("country {} twice", f[1])));
                }
                countries.push(Country {
                    code,
                    names: Names {
                        en: strings.add(f[2]),
                        zh: strings.add(f[3]),
                        aliases: strings.add(f[4]),
                    },
                });
            }
            "R" => {
                want(&[6])?;
                let rid = id(f[1])?;
                let c = country(f[2], &country_ix)?;
                if f[3].is_empty() {
                    return Err(err("a region without a name".into()));
                }
                let ix = u32::try_from(regions.len()).expect("few regions");
                if region_ix.insert(rid, ix).is_some() {
                    return Err(err(format!("region {rid} twice")));
                }
                regions.push(Region {
                    country: c,
                    names: Names {
                        en: strings.add(f[3]),
                        zh: strings.add(f[4]),
                        aliases: strings.add(f[5]),
                    },
                    id: rid,
                });
            }
            "L" => {
                want(&[8, 10])?;
                let lid = id(f[1])?;
                let region = match f[2] {
                    "0" => NONE,
                    r => *region_ix
                        .get(&id(r)?)
                        .ok_or_else(|| err(format!("region {r} is not defined above")))?,
                };
                let c = country(f[3], &country_ix)?;
                if region != NONE && regions[region as usize].country != c {
                    return Err(err("the region is in another country".into()));
                }
                if f[4].is_empty() {
                    return Err(err("a locality without a name".into()));
                }
                let size: u8 = f[7]
                    .parse()
                    .map_err(|_| err(format!("{:?} is not a size", f[7])))?;
                let ix = u32::try_from(localities.len()).expect("checked below");
                if localities.len() >= MAX_LOCALITIES {
                    return Err(err("too many localities".into()));
                }
                if locality_ix.insert(lid, ix).is_some() {
                    return Err(err(format!("locality {lid} twice")));
                }
                localities.push(Locality {
                    region,
                    country: c,
                    names: Names {
                        en: strings.add(f[4]),
                        zh: strings.add(f[5]),
                        aliases: strings.add(f[6]),
                    },
                    id: lid,
                    size,
                });
                if f.len() == 10 {
                    pending.push((line_no, position(f[8], f[9])?, lid));
                }
            }
            "P" => {
                want(&[4])?;
                let p = position(f[1], f[2])?;
                pending.push((line_no, p, id(f[3])?));
            }
            other => return Err(err(format!("unknown record {other:?}"))),
        }
    }
    let version = version.ok_or(CompileError {
        line: 0,
        message: "no version line".into(),
    })?;
    let mut points: Vec<([i32; 3], u32)> = Vec::with_capacity(pending.len());
    for (line, p, lid) in pending {
        let ix = *locality_ix.get(&lid).ok_or_else(|| CompileError {
            line,
            message: format!("locality {lid} is not defined"),
        })?;
        let size = u32::from(localities[ix as usize].size);
        points.push((p, ix | (size << 24)));
    }
    // A stable starting order, so that the tree does not depend on the
    // order of the lines.
    points.sort_unstable();
    points.dedup();
    kd_order(&mut points, 0);

    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    let u32s = |out: &mut Vec<u8>, v: &[u32]| {
        for x in v {
            out.extend_from_slice(&x.to_le_bytes());
        }
    };
    let count = |n: usize| u32::try_from(n).expect("counts fit in 32 bits");
    let string_bytes: usize = strings.list.iter().map(String::len).sum();
    u32s(
        &mut out,
        &[
            version,
            count(countries.len()),
            count(regions.len()),
            count(localities.len()),
            count(points.len()),
            count(strings.list.len()),
            count(string_bytes),
        ],
    );
    for c in &countries {
        out.extend_from_slice(&c.code);
        out.extend_from_slice(&[0, 0]);
        u32s(&mut out, &[c.names.en, c.names.zh, c.names.aliases]);
    }
    for r in &regions {
        u32s(
            &mut out,
            &[r.country, r.names.en, r.names.zh, r.names.aliases, r.id],
        );
    }
    for l in &localities {
        u32s(
            &mut out,
            &[
                l.region,
                l.country,
                l.names.en,
                l.names.zh,
                l.names.aliases,
                l.id,
            ],
        );
    }
    for (p, loc) in &points {
        for c in p {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&loc.to_le_bytes());
    }
    let mut end = 0u32;
    for s in &strings.list {
        end += count(s.len());
        out.extend_from_slice(&end.to_le_bytes());
    }
    for s in &strings.list {
        out.extend_from_slice(s.as_bytes());
    }
    Ok(out)
}

/// Orders `points` as an implicit k-d tree whose root splits on `axis`.
fn kd_order(points: &mut [([i32; 3], u32)], axis: usize) {
    if points.len() <= 1 {
        return;
    }
    let mid = points.len() / 2;
    points.select_nth_unstable_by_key(mid, |(p, loc)| (p[axis], *loc));
    let (left, rest) = points.split_at_mut(mid);
    let next = (axis + 1) % 3;
    kd_order(left, next);
    kd_order(&mut rest[1..], next);
}
