//! Place names for GPS positions, found offline: the country, the region
//! (a county or city of Taiwan, a prefecture of Japan, a state) and the
//! city, town or district a photo was taken in, in English and Traditional
//! Chinese. Positions never leave the machine.
//!
//! The names come from [GeoNames](https://www.geonames.org/) (CC BY 4.0),
//! a snapshot of which is kept in the repository as a table
//! (`data/places.tsv`, made by [`generate`] with `scripts/geodata.sh`). The
//! build compiles the table into a compact form (`src/compile.rs`) that is part
//! of the program, read in place: nothing is loaded or decoded at start,
//! and a lookup touches a few hundred bytes.
//!
//! # How a position is named
//!
//! The table holds localities (cities, towns, districts) with one or more
//! positions each. The nearest position within [`REGION_KM`] tells the
//! country (none: nothing is named, as far out at sea). Of that country's
//! localities within [`LOCALITY_KM`], the one with the best ratio of
//! distance to its size is taken, so a big city's name reaches farther
//! than a village's; the region is the locality's. Where no locality is
//! that close (out at sea, in the mountains), only the region and the
//! country of the nearest position are given.
//!
//! In Taiwan, Japan and South Korea the localities are the administrative
//! districts themselves (districts and townships; cities, wards, towns
//! and villages; gu, si and gun), each
//! with the positions of all the villages and neighbourhoods GeoNames
//! knows in it, so the nearest one tells the district.

mod compile;
pub mod generate;

use std::borrow::Cow;
use std::fmt;
use std::sync::OnceLock;

use compile::{COUNTRY, HEADER, LOCALITY, MAGIC, NONE, POINT, REGION, SCALE};

pub use compile::{CompileError, unit_vector};

/// The farthest a locality is named from, in kilometres (scaled by its
/// size: a village's reach is about this divided by
/// [`MAX_REACH`]).
pub const LOCALITY_KM: f64 = 25.0;
/// The farthest a region and a country are named from, in kilometres.
pub const REGION_KM: f64 = 60.0;
/// The reach of the biggest localities relative to the smallest.
pub const MAX_REACH: f64 = 1.0 + 255.0 / 15.0;

const EARTH_KM: f64 = 6371.0088;

/// The table built into the program.
static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/places.bin"));

/// Why place data cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The table does not compile.
    Table(CompileError),
    /// Compiled data that is not in the expected form.
    Data(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Table(e) => write!(f, "place table: {e}"),
            Self::Data(what) => write!(f, "place data: {what}"),
        }
    }
}

impl std::error::Error for Error {}

/// A name in the languages the data has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Names<'a> {
    pub en: &'a str,
    /// Traditional Chinese, where the data has a name in Chinese.
    pub zh_hant: Option<&'a str>,
    aliases: &'a str,
}

impl<'a> Names<'a> {
    /// Other names to search by (other spellings, earlier names, the name
    /// without diacritics).
    pub fn aliases(&self) -> impl Iterator<Item = &'a str> + 'a {
        self.aliases.split('|').filter(|s| !s.is_empty())
    }
}

/// What a position is named.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place<'a> {
    /// ISO 3166-1 alpha-2.
    pub country_code: &'a str,
    pub country: Names<'a>,
    pub region: Option<Names<'a>>,
    pub locality: Option<Names<'a>>,
    /// From the position to the point of the data the place was found by.
    pub distance_km: f64,
    key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Locality(u32),
    Region(u32),
}

impl Place<'_> {
    /// A stable name of the place in the data (`L` and the locality's
    /// GeoNames id, `R` and the region's, or `C` and the country code):
    /// the same place has the same key in every snapshot.
    pub fn key(&self) -> String {
        match self.key {
            Key::Locality(id) => format!("L{id}"),
            Key::Region(id) if id != NONE => format!("R{id}"),
            Key::Region(_) => format!("C{}", self.country_code),
        }
    }
}

/// Offline place names.
pub struct Geocoder {
    data: Cow<'static, [u8]>,
    version: u32,
    countries: usize,
    regions: usize,
    localities: usize,
    points: usize,
    strings: usize,
    // Where each section starts.
    at_regions: usize,
    at_localities: usize,
    at_points: usize,
    at_ends: usize,
    at_bytes: usize,
}

impl fmt::Debug for Geocoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Geocoder")
            .field("version", &self.version)
            .field("localities", &self.localities)
            .field("points", &self.points)
            .finish_non_exhaustive()
    }
}

impl Geocoder {
    /// The place names built into the program.
    ///
    /// The build compiled and checked them, so only their shape is checked
    /// here: reading every record would bring all of them into memory,
    /// where a lookup reads a few hundred bytes. (Malformed data could at
    /// worst panic a lookup, never read out of bounds.)
    pub fn embedded() -> &'static Geocoder {
        static G: OnceLock<Geocoder> = OnceLock::new();
        G.get_or_init(|| {
            Geocoder::open(Cow::Borrowed(EMBEDDED), false).expect("the build made the place data")
        })
    }

    /// Place names from the text of a table (the format is in
    /// `src/compile.rs`).
    pub fn from_table(text: &str) -> Result<Self, Error> {
        let bytes = compile::compile(text).map_err(Error::Table)?;
        Self::from_bytes(Cow::Owned(bytes))
    }

    /// Place names from compiled data, checked once here so that lookups
    /// cannot fail.
    pub fn from_bytes(data: Cow<'static, [u8]>) -> Result<Self, Error> {
        Self::open(data, true)
    }

    /// Place names from compiled data: its header and size, and with
    /// `every_record` each record too.
    fn open(data: Cow<'static, [u8]>, every_record: bool) -> Result<Self, Error> {
        let d: &[u8] = &data;
        if d.len() < HEADER || &d[..8] != MAGIC {
            return Err(Error::Data("not place data of this version"));
        }
        let word = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
        let n = |i: usize| word(8 + 4 * i) as usize;
        let (version, countries, regions, localities, points, strings, bytes) =
            (word(8), n(1), n(2), n(3), n(4), n(5), n(6));
        let at_regions = HEADER + countries * COUNTRY;
        let at_localities = at_regions + regions * REGION;
        let at_points = at_localities + localities * LOCALITY;
        let at_ends = at_points + points * POINT;
        let at_bytes = at_ends + strings * 4;
        if d.len() != at_bytes + bytes {
            return Err(Error::Data("its size does not match its counts"));
        }
        let g = Self {
            data: Cow::Borrowed(&[]),
            version,
            countries,
            regions,
            localities,
            points,
            strings,
            at_regions,
            at_localities,
            at_points,
            at_ends,
            at_bytes,
        };
        if every_record {
            g.check(d)?;
        }
        Ok(Self { data, ..g })
    }

    fn check(&self, d: &[u8]) -> Result<(), Error> {
        let word = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
        let text = std::str::from_utf8(&d[self.at_bytes..])
            .map_err(|_| Error::Data("strings that are not UTF-8"))?;
        let mut last = 0usize;
        for i in 0..self.strings {
            let end = word(self.at_ends + 4 * i) as usize;
            if end < last || end > text.len() || !text.is_char_boundary(end) {
                return Err(Error::Data("a string out of place"));
            }
            last = end;
        }
        let string = |s: u32, required: bool| {
            if s == NONE {
                !required
            } else {
                (s as usize) < self.strings
            }
        };
        for i in 0..self.countries {
            let at = HEADER + i * COUNTRY;
            if !d[at..at + 2].iter().all(u8::is_ascii_uppercase)
                || !string(word(at + 4), true)
                || !string(word(at + 8), false)
                || !string(word(at + 12), false)
            {
                return Err(Error::Data("a country out of place"));
            }
        }
        for i in 0..self.regions {
            let at = self.at_regions + i * REGION;
            if word(at) as usize >= self.countries
                || !string(word(at + 4), true)
                || !string(word(at + 8), false)
                || !string(word(at + 12), false)
            {
                return Err(Error::Data("a region out of place"));
            }
        }
        for i in 0..self.localities {
            let at = self.at_localities + i * LOCALITY;
            let region = word(at);
            if (region != NONE && region as usize >= self.regions)
                || word(at + 4) as usize >= self.countries
                || !string(word(at + 8), true)
                || !string(word(at + 12), false)
                || !string(word(at + 16), false)
            {
                return Err(Error::Data("a locality out of place"));
            }
        }
        for i in 0..self.points {
            let at = self.at_points + i * POINT;
            if (word(at + 12) & 0x00ff_ffff) as usize >= self.localities {
                return Err(Error::Data("a point out of place"));
            }
        }
        Ok(())
    }

    /// The snapshot date of the data (`YYYYMMDD`).
    pub fn version(&self) -> u32 {
        self.version
    }

    /// How many countries, regions, localities and points the data has.
    pub fn counts(&self) -> [usize; 4] {
        [self.countries, self.regions, self.localities, self.points]
    }

    fn word(&self, at: usize) -> u32 {
        let d = &self.data;
        u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    }

    fn string(&self, i: u32) -> Option<&str> {
        if i == NONE {
            return None;
        }
        let i = i as usize;
        let start = if i == 0 {
            0
        } else {
            self.word(self.at_ends + 4 * (i - 1)) as usize
        };
        let end = self.word(self.at_ends + 4 * i) as usize;
        // Checked when the data was opened.
        std::str::from_utf8(&self.data[self.at_bytes + start..self.at_bytes + end]).ok()
    }

    fn names(&self, at: usize) -> Names<'_> {
        Names {
            en: self.string(self.word(at)).unwrap_or_default(),
            zh_hant: self.string(self.word(at + 4)),
            aliases: self.string(self.word(at + 8)).unwrap_or_default(),
        }
    }

    fn country(&self, ix: u32) -> (&str, Names<'_>) {
        let at = HEADER + ix as usize * COUNTRY;
        let code = std::str::from_utf8(&self.data[at..at + 2]).unwrap_or("ZZ");
        (code, self.names(at + 4))
    }

    /// The region at `ix`: its country, names and id.
    fn region(&self, ix: u32) -> (u32, Names<'_>, u32) {
        let at = self.at_regions + ix as usize * REGION;
        (self.word(at), self.names(at + 4), self.word(at + 16))
    }

    fn point(&self, ix: usize) -> ([f64; 3], u32, u8) {
        let at = self.at_points + ix * POINT;
        let c = |o: usize| f64::from(self.word(at + o) as i32);
        let loc = self.word(at + 12);
        ([c(0), c(4), c(8)], loc & 0x00ff_ffff, (loc >> 24) as u8)
    }

    /// The place a position is in, or `None` far from any (at sea, say).
    /// Positions outside the globe have none.
    pub fn lookup(&self, latitude: f64, longitude: f64) -> Option<Place<'_>> {
        if !latitude.is_finite()
            || !longitude.is_finite()
            || !(-90.0..=90.0).contains(&latitude)
            || !(-180.0..=180.0).contains(&longitude)
            || self.points == 0
        {
            return None;
        }
        let q = unit_vector(latitude, longitude).map(f64::from);
        // The nearest point tells the country: a big city's name does not
        // reach across a border.
        let mut near = Best {
            score: f64::INFINITY,
            km: REGION_KM,
            point: None,
        };
        self.nearest(&q, 0, self.points, 0, &mut near);
        let nearest = near.point?;
        let country_ix = self.word(self.locality_at(self.point(nearest).1) + 4);
        let mut best = Best {
            score: f64::INFINITY,
            km: f64::INFINITY,
            point: None,
        };
        self.best_locality(&q, 0, self.points, 0, country_ix, &mut best);
        let (km, point, local) = match best.point {
            Some(p) => (best.km, p, true),
            None => (near.km, nearest, false),
        };
        let at = self.locality_at(self.point(point).1);
        let region_ix = self.word(at);
        let (country_code, country) = self.country(country_ix);
        let region = (region_ix != NONE).then(|| self.region(region_ix));
        let key = if local {
            Key::Locality(self.word(at + 20))
        } else {
            Key::Region(region.map_or(NONE, |r| r.2))
        };
        Some(Place {
            country_code,
            country,
            region: region.map(|r| r.1),
            locality: local.then(|| self.names(at + 8)),
            distance_km: km,
            key,
        })
    }

    fn locality_at(&self, ix: u32) -> usize {
        self.at_localities + ix as usize * LOCALITY
    }

    /// The point of a locality of `country` with the best distance to
    /// reach ratio within [`LOCALITY_KM`], in the subtree `lo..hi` split on
    /// `axis`.
    #[allow(clippy::too_many_arguments)]
    fn best_locality(
        &self,
        q: &[f64; 3],
        lo: usize,
        hi: usize,
        axis: usize,
        country: u32,
        best: &mut Best,
    ) {
        if lo >= hi {
            return;
        }
        let mid = lo + (hi - lo) / 2;
        let (p, loc, size) = self.point(mid);
        let km = km_between(q, &p);
        if km <= LOCALITY_KM && self.word(self.locality_at(loc) + 4) == country {
            let score = km / reach(size);
            if score < best.score {
                *best = Best {
                    score,
                    km,
                    point: Some(mid),
                };
            }
        }
        let diff = q[axis] - p[axis];
        let (near, far) = if diff < 0.0 {
            ((lo, mid), (mid + 1, hi))
        } else {
            ((mid + 1, hi), (lo, mid))
        };
        let next = (axis + 1) % 3;
        self.best_locality(q, near.0, near.1, next, country, best);
        // Every point on the far side is at least this far.
        let bound = chord_km(diff.abs() / SCALE);
        if bound <= LOCALITY_KM && bound / MAX_REACH < best.score {
            self.best_locality(q, far.0, far.1, next, country, best);
        }
    }

    /// The nearest point closer than `best.km`.
    fn nearest(&self, q: &[f64; 3], lo: usize, hi: usize, axis: usize, best: &mut Best) {
        if lo >= hi {
            return;
        }
        let mid = lo + (hi - lo) / 2;
        let (p, _, _) = self.point(mid);
        let km = km_between(q, &p);
        if km <= best.km {
            best.km = km;
            best.point = Some(mid);
        }
        let diff = q[axis] - p[axis];
        let (near, far) = if diff < 0.0 {
            ((lo, mid), (mid + 1, hi))
        } else {
            ((mid + 1, hi), (lo, mid))
        };
        let next = (axis + 1) % 3;
        self.nearest(q, near.0, near.1, next, best);
        if chord_km(diff.abs() / SCALE) <= best.km {
            self.nearest(q, far.0, far.1, next, best);
        }
    }
}

struct Best {
    score: f64,
    km: f64,
    point: Option<usize>,
}

/// How far a locality's name reaches, relative to the smallest.
fn reach(size: u8) -> f64 {
    1.0 + f64::from(size) / 15.0
}

/// The size of a locality of `population` people (its reach grows with the
/// square root).
pub fn size_of(population: u64) -> u8 {
    let s = ((population as f64).sqrt() / 20.0).round();
    s.clamp(0.0, 255.0) as u8
}

/// Kilometres along the surface for a chord of the unit sphere.
fn chord_km(chord: f64) -> f64 {
    2.0 * EARTH_KM * (chord / 2.0).clamp(-1.0, 1.0).asin()
}

fn km_between(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    let d = [(a[0] - b[0]), (a[1] - b[1]), (a[2] - b[2])];
    chord_km((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / SCALE)
}

#[cfg(test)]
mod tests;
