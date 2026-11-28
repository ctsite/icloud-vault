//! Makes the place table (`data/places.tsv`) from GeoNames' dumps, run by
//! `scripts/geodata.sh` through the example `geodata`.
//!
//! # Inputs
//!
//! * `countryInfo.txt`: the countries, their English names and GeoNames
//!   ids.
//! * `allCountries.txt`: every feature: administrative divisions (class
//!   `A`) and populated places (class `P`).
//! * `alternateNamesV2.txt`: names by language; English, Chinese (`zh`,
//!   `zh-Hant`, `zh-TW`, `zh-HK`, `zh-MO`, `zh-CN`, `zh-Hans`, `zh-SG`)
//!   and Japanese are read.
//! * Four tables of [OpenCC](https://github.com/BYVoid/OpenCC) to write
//!   names in Traditional Chinese: `STCharacters.txt`, `STPhrases.txt`
//!   (from Simplified Chinese), `JPShinjitaiCharacters.txt` and
//!   `JPShinjitaiPhrases.txt` (from the Japanese forms of characters).
//!
//! # What becomes a locality
//!
//! * Taiwan: the 368 districts and townships (ADM3), within the counties
//!   and cities (ADM2, the regions; GeoNames' ADM1 there are old
//!   provinces).
//! * Japan: the cities, wards of Tokyo, towns and villages (ADM2, or the
//!   town or village (ADM3) within a rural district, gun), within the prefectures
//!   (ADM1).
//! * South Korea: the gu, si and gun (ADM2) within the provinces and
//!   metropolitan cities (ADM1).
//! * Elsewhere: populated places of 500 people or more and the seats of
//!   administrative divisions (as GeoNames' `cities500`), within the
//!   first-level divisions (ADM1). Sections of a city (PPLX) and places that
//!   no longer exist are left out.
//!
//! The administrative localities get the positions of every populated
//! place and division within them (each position once, to four decimals,
//! about 10 m), so that the nearest position tells the district.
//!
//! # Names
//!
//! English: GeoNames' preferred English name, else the feature's own name
//! (in Japan without the macrons and the `Shi`, `Ku` suffixes). Traditional
//! Chinese, best first: one whose last character matches the English
//! designation ([`designation`]: a district's name ends in the character
//! for district, and so on; GeoNames keeps earlier names of Taiwan's
//! districts, before they became districts, untagged), then by
//! tag `zh-Hant`, `zh-TW`, `zh-HK`/`zh-MO`, `zh`, the Simplified tags, and
//! in Japan and Korea a Japanese name written in kanji only; preferred names
//! first. GeoNames' tags do not say the script reliably, so every name with
//! a character that only Simplified Chinese uses is converted (phrases
//! first, then characters; a character that Traditional Chinese uses too,
//! as U+53F0, U+91CC, U+540E, is left as it is), and Japanese forms of
//! characters are turned into the Traditional ones. Names in Taiwan write
//! "Tai" as U+81FA, as Taiwan's official names do, not as U+53F0 (the
//! search finds both). The other names become
//! aliases to search by.
//!
//! The output is the same for the same inputs: everything is sorted.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{self, BufRead};

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::size_of;

/// Countries whose localities are administrative divisions: (country,
/// level of the regions, level of the localities).
const ADMIN_LOCALITIES: [(&str, u8, u8); 3] = [("TW", 2, 3), ("JP", 1, 2), ("KR", 1, 2)];

/// Feature codes of populated places that are left out: sections of a
/// city, and places abandoned, destroyed, historical or in ruins.
const NOT_PLACES: [&str; 6] = ["PPLX", "PPLH", "PPLQ", "PPLW", "PPLCH", "PPLR"];

/// Populated places that count without 500 people: seats and capitals.
const SEATS: [&str; 7] = ["PPLC", "PPLA", "PPLA2", "PPLA3", "PPLA4", "PPLA5", "PPLG"];

/// Aliases kept per name at most, in each language.
const MAX_ALIASES: usize = 6;

/// Characters that Traditional Chinese has too but whose Traditional form
/// in a name is another (wide, cloud, abundant, to send, leaf, peaceful, a
/// few, to row): a name with one of them is in Simplified Chinese.
const SIMPLIFIED_IN_NAMES: [char; 8] = [
    '\u{5e7f}', '\u{4e91}', '\u{4e30}', '\u{53d1}', '\u{53f6}', '\u{5b81}', '\u{51e0}', '\u{5212}',
];

/// Characters that names in Simplified Chinese keep in Traditional, where
/// OpenCC's first choice is another (village and mile, surnames, mountain,
/// a measure, a family name, to wash; mint and flush, which phrases cover).
const KEPT_IN_NAMES: [char; 12] = [
    '\u{91cc}', '\u{8303}', '\u{5cb3}', '\u{5e72}', '\u{6597}', '\u{6734}', '\u{6d82}', '\u{6e38}',
    '\u{90c1}', '\u{5f81}', '\u{672f}', '\u{51b2}',
];

/// Territories whose capital is the whole territory: the capital's name
/// reaches no farther than a village's, so that their districts and towns
/// are named.
const CITY_STATES: [&str; 6] = ["HK", "MO", "SG", "MC", "VA", "GI"];

/// Features GeoNames has in the wrong country: the parishes of Macau,
/// filed under China as well as under Macau.
const MISFILED: [u32; 4] = [13527308, 13527315, 13527316, 13527318];

/// "Tai" as most write it, and as Taiwan's official names do.
const TAI: char = '\u{53f0}';
const TAI_OFFICIAL: &str = "\u{81fa}";

/// What the table records about where it came from.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The snapshot date (`YYYYMMDD`).
    pub version: u32,
    /// Lines for the header: the input files, their dates and checksums.
    pub sources: Vec<String>,
}

/// OpenCC's tables for writing names in Traditional Chinese.
#[derive(Debug, Default)]
pub struct Conversions {
    st_chars: HashMap<char, Vec<char>>,
    st_phrases: HashMap<String, String>,
    st_longest: usize,
    jp_chars: HashMap<char, Vec<char>>,
    jp_phrases: HashMap<String, String>,
    jp_longest: usize,
    /// Characters Traditional Chinese uses (OpenCC's targets).
    traditional: HashSet<char>,
}

fn opencc_lines(text: &str) -> impl Iterator<Item = (&str, Vec<&str>)> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (k, v) = l.split_once('\t')?;
            Some((k, v.split(' ').filter(|s| !s.is_empty()).collect()))
        })
}

impl Conversions {
    /// From the texts of OpenCC's `STCharacters.txt`, `STPhrases.txt`,
    /// `JPShinjitaiCharacters.txt` and `JPShinjitaiPhrases.txt`.
    pub fn from_opencc(st_chars: &str, st_phrases: &str, jp_chars: &str, jp_phrases: &str) -> Self {
        let chars = |text: &str| -> HashMap<char, Vec<char>> {
            opencc_lines(text)
                .filter_map(|(k, v)| {
                    let mut kc = k.chars();
                    let c = kc.next()?;
                    if kc.next().is_some() {
                        return None;
                    }
                    let cands: Vec<char> = v.iter().filter_map(|s| s.chars().next()).collect();
                    (!cands.is_empty()).then_some((c, cands))
                })
                .collect()
        };
        let phrases = |text: &str| -> HashMap<String, String> {
            opencc_lines(text)
                .filter_map(|(k, v)| Some((k.to_owned(), (*v.first()?).to_owned())))
                .collect()
        };
        let st_chars = chars(st_chars);
        let jp_chars = chars(jp_chars);
        let st_phrases = phrases(st_phrases);
        let jp_phrases = phrases(jp_phrases);
        let longest =
            |m: &HashMap<String, String>| m.keys().map(|k| k.chars().count()).max().unwrap_or(0);
        let traditional = st_chars.values().flatten().copied().collect();
        Self {
            st_longest: longest(&st_phrases),
            jp_longest: longest(&jp_phrases),
            st_chars,
            st_phrases,
            jp_chars,
            jp_phrases,
            traditional,
        }
    }

    /// Whether `c` is written only in Simplified Chinese.
    fn simplified_only(&self, c: char) -> bool {
        self.st_chars.get(&c).is_some_and(|v| !v.contains(&c))
    }

    /// Whether a name is in Simplified Chinese: it has a character only
    /// Simplified Chinese uses, or one that Traditional Chinese has too but
    /// does not use in names.
    fn is_simplified(&self, s: &str) -> bool {
        s.chars()
            .any(|c| self.simplified_only(c) || SIMPLIFIED_IN_NAMES.contains(&c))
    }

    /// A name possibly in Simplified Chinese, in Traditional. Names that are
    /// not in Simplified Chinese are left as they are; in those that are,
    /// phrases are converted first, then characters (to OpenCC's first
    /// choice, except those that names keep, [`KEPT_IN_NAMES`]).
    pub fn to_traditional(&self, s: &str) -> String {
        if !self.is_simplified(s) {
            return s.to_owned();
        }
        convert(s, &self.st_phrases, self.st_longest, |c| {
            if KEPT_IN_NAMES.contains(&c) {
                return c;
            }
            self.st_chars.get(&c).map_or(c, |v| v[0])
        })
    }

    /// A Japanese name (in kanji), with Traditional characters: the
    /// Japanese forms are replaced, characters Traditional Chinese uses as
    /// they are kept.
    pub fn japanese_to_traditional(&self, s: &str) -> String {
        convert(s, &self.jp_phrases, self.jp_longest, |c| {
            if self.traditional.contains(&c) {
                return c;
            }
            match self.jp_chars.get(&c) {
                Some(v) => v
                    .iter()
                    .copied()
                    .find(|x| self.traditional.contains(x))
                    .unwrap_or(v[0]),
                None => c,
            }
        })
    }
}

/// Converts phrases (longest first) and then single characters.
fn convert(
    s: &str,
    phrases: &HashMap<String, String>,
    longest: usize,
    one: impl Fn(char) -> char,
) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        for len in (2..=longest.min(chars.len() - i)).rev() {
            let seg: String = chars[i..i + len].iter().collect();
            if let Some(t) = phrases.get(&seg) {
                out.push_str(t);
                i += len;
                continue 'outer;
            }
        }
        out.push(one(chars[i]));
        i += 1;
    }
    out
}

/// A name without diacritics (`Kyōto` → `Kyoto`), as typed on an English
/// keyboard.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd() {
        if is_combining_mark(c) {
            continue;
        }
        match c {
            'ø' => out.push('o'),
            'Ø' => out.push('O'),
            'ł' => out.push('l'),
            'Ł' => out.push('L'),
            'đ' => out.push('d'),
            'Đ' => out.push('D'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'Æ' => out.push_str("AE"),
            'œ' => out.push_str("oe"),
            'Œ' => out.push_str("OE"),
            'ı' => out.push('i'),
            '\u{2018}' | '\u{2019}' | '\u{02bc}' => out.push('\''),
            c => out.push(c),
        }
    }
    out.nfc().collect()
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{2fa1f}')
}

/// A feature of `allCountries.txt`, as far as it is used.
#[derive(Debug, Clone)]
struct Feature {
    id: u32,
    name: String,
    lat: f64,
    lon: f64,
    class: char,
    code: String,
    cc: String,
    admin: [String; 4],
    population: u64,
}

impl Feature {
    fn parse(line: &str) -> Option<Self> {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 15 {
            return None;
        }
        Some(Self {
            id: f[0].parse().ok()?,
            name: f[1].to_owned(),
            lat: f[4].parse().ok()?,
            lon: f[5].parse().ok()?,
            class: f[6].chars().next()?,
            code: f[7].to_owned(),
            cc: f[8].to_owned(),
            admin: [f[10], f[11], f[12], f[13]].map(str::to_owned),
            population: f[14].parse().unwrap_or(0),
        })
    }

    /// The codes of the divisions down to `level` (1–4), or `None` when one
    /// of them is not given.
    fn path(&self, level: u8) -> Option<Vec<&str>> {
        let codes: Vec<&str> = self.admin[..usize::from(level)]
            .iter()
            .map(String::as_str)
            .collect();
        (codes.iter().all(|c| !c.is_empty() && *c != "00")).then_some(codes)
    }
}

/// One name of `alternateNamesV2.txt`.
#[derive(Debug, Clone)]
struct AltName {
    lang: String,
    name: String,
    preferred: bool,
    short: bool,
}

/// The names chosen for a feature.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Chosen {
    en: String,
    zh: String,
    aliases: Vec<String>,
}

/// Makes the place table.
pub fn generate(
    country_info: impl BufRead,
    features: impl BufRead,
    alternate_names: impl BufRead,
    conversions: &Conversions,
    options: &Options,
) -> io::Result<String> {
    // Countries: code → (English name, GeoNames id).
    let mut countries: BTreeMap<String, (String, u32)> = BTreeMap::new();
    for line in country_info.lines() {
        let line = line?;
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() > 16
            && f[0].len() == 2
            && let Ok(id) = f[16].parse::<u32>()
        {
            countries.insert(f[0].to_owned(), (f[4].to_owned(), id));
        }
    }
    let admin_rule = |cc: &str| {
        ADMIN_LOCALITIES
            .iter()
            .find(|r| r.0 == cc)
            .map(|r| (r.1, r.2))
    };

    // Divisions by (country, level, codes); positions of the countries
    // with administrative localities; populated places elsewhere.
    let mut divisions: HashMap<(String, u8, Vec<String>), Feature> = HashMap::new();
    let mut admin_points: Vec<Feature> = Vec::new();
    let mut places: Vec<Feature> = Vec::new();
    for line in features.lines() {
        let line = line?;
        let Some(f) = Feature::parse(&line) else {
            continue;
        };
        if !countries.contains_key(&f.cc) || MISFILED.contains(&f.id) {
            continue;
        }
        let rule = admin_rule(&f.cc);
        match f.class {
            'A' => {
                let level = match f.code.as_str() {
                    "ADM1" => 1,
                    "ADM2" => 2,
                    "ADM3" => 3,
                    "ADM4" => 4,
                    _ => continue,
                };
                if rule.is_some() && level >= 2 {
                    admin_points.push(f.clone());
                }
                let wanted = match rule {
                    Some((r, l)) => level == r || level == l || (f.cc == "JP" && level == 3),
                    None => level == 1,
                };
                if !wanted {
                    continue;
                }
                let Some(path) = f.path(level) else { continue };
                let key = (
                    f.cc.clone(),
                    level,
                    path.iter().map(|s| (*s).to_owned()).collect(),
                );
                // The same codes twice (rare): the one with more people,
                // then the lower id.
                match divisions.get(&key) {
                    Some(o)
                        if (o.population, std::cmp::Reverse(o.id))
                            >= (f.population, std::cmp::Reverse(f.id)) => {}
                    _ => {
                        divisions.insert(key, f);
                    }
                }
            }
            'P' => {
                if NOT_PLACES.contains(&f.code.as_str()) {
                    continue;
                }
                if rule.is_some() {
                    admin_points.push(f);
                } else if f.population >= 500 || SEATS.contains(&f.code.as_str()) {
                    places.push(f);
                }
            }
            _ => {}
        }
    }

    // The names of what may be written.
    let mut wanted: HashSet<u32> = countries.values().map(|c| c.1).collect();
    wanted.extend(divisions.values().map(|d| d.id));
    wanted.extend(places.iter().map(|p| p.id));
    let mut alts: HashMap<u32, Vec<AltName>> = HashMap::new();
    for line in alternate_names.lines() {
        let line = line?;
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 4 {
            continue;
        }
        let lang = f[2];
        if !(lang == "en" || lang == "ja" || lang == "zh" || lang.starts_with("zh-")) {
            continue;
        }
        let Ok(id) = f[1].parse::<u32>() else {
            continue;
        };
        if !wanted.contains(&id) {
            continue;
        }
        let flag = |i: usize| f.get(i).is_some_and(|v| *v == "1");
        // Colloquial, historic, or valid only for a time: not a name to show.
        if flag(6)
            || flag(7)
            || f.get(8).is_some_and(|v| !v.is_empty())
            || f.get(9).is_some_and(|v| !v.is_empty())
        {
            continue;
        }
        let name = f[3].trim();
        if name.is_empty() || name.contains(['\t', '|']) {
            continue;
        }
        alts.entry(id).or_default().push(AltName {
            lang: lang.to_owned(),
            name: name.to_owned(),
            preferred: flag(4),
            short: flag(5),
        });
    }
    let names = |id: u32, own: &str, cc: &str, country: bool| {
        choose(
            alts.get(&id).map_or(&[][..], Vec::as_slice),
            own,
            cc,
            country,
            conversions,
        )
    };

    let mut out = String::new();
    out.push_str(
        "# Place names of Vault for iCloud: localities, regions and countries with their\n\
         # positions, in English and Traditional Chinese.\n\
         # From GeoNames (https://www.geonames.org/), licensed under CC BY 4.0\n\
         # (https://creativecommons.org/licenses/by/4.0/): selected, renamed and converted\n\
         # to Traditional Chinese with OpenCC's tables. Made by scripts/geodata.sh; do not edit.\n",
    );
    let _ = writeln!(out, "version\t{}", options.version);
    for s in &options.sources {
        let _ = writeln!(out, "source\t{}", s.replace(['\t', '\n'], " "));
    }
    let row = |c: &Chosen| {
        format!(
            "{}\t{}\t{}",
            clean(&c.en),
            clean(&c.zh),
            c.aliases
                .iter()
                .map(|a| clean(a))
                .collect::<Vec<_>>()
                .join("|")
        )
    };
    for (cc, (en, id)) in &countries {
        let c = names(*id, en, cc, true);
        let _ = writeln!(out, "C\t{cc}\t{}", row(&c));
    }

    // Regions and localities, by id.
    let mut regions: BTreeMap<u32, String> = BTreeMap::new();
    let mut localities: BTreeMap<u32, String> = BTreeMap::new();
    let mut points: BTreeSet<(u32, i64, i64)> = BTreeSet::new();
    let region_of = |f: &Feature, level: u8, regions: &mut BTreeMap<u32, String>| -> Option<u32> {
        let path = f.path(level)?;
        let key = (
            f.cc.clone(),
            level,
            path.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
        );
        let d = divisions.get(&key)?;
        regions.entry(d.id).or_insert_with(|| {
            let c = names(d.id, &d.name, &d.cc, false);
            format!("R\t{}\t{}\t{}", d.id, d.cc, row(&c))
        });
        Some(d.id)
    };
    for p in &places {
        let region = region_of(p, 1, &mut regions).unwrap_or(0);
        let size = if p.code == "PPLC" && CITY_STATES.contains(&p.cc.as_str()) {
            0
        } else {
            size_of(p.population)
        };
        let c = names(p.id, &p.name, &p.cc, false);
        if c.en.is_empty() {
            continue;
        }
        localities.insert(
            p.id,
            format!(
                "L\t{}\t{region}\t{}\t{}\t{}\t{:.4}\t{:.4}",
                p.id,
                p.cc,
                row(&c),
                size,
                p.lat,
                p.lon
            ),
        );
    }
    for p in &admin_points {
        let Some((region_level, locality_level)) = admin_rule(&p.cc) else {
            continue;
        };
        let Some(path) = p.path(locality_level) else {
            continue;
        };
        let key = (
            p.cc.clone(),
            locality_level,
            path.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
        );
        let Some(mut d) = divisions.get(&key) else {
            continue;
        };
        // A rural district of Japan (gun) is no place: its town or village is.
        if p.cc == "JP" && is_gun(d, alts.get(&d.id).map_or(&[][..], Vec::as_slice)) {
            let Some(path) = p.path(3) else { continue };
            let key = (
                p.cc.clone(),
                3,
                path.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
            );
            let Some(town) = divisions.get(&key) else {
                continue;
            };
            d = town;
        }
        if let std::collections::btree_map::Entry::Vacant(e) = localities.entry(d.id) {
            // The region the locality itself is in.
            let region = region_of(d, region_level, &mut regions).unwrap_or(0);
            let c = names(d.id, &d.name, &d.cc, false);
            e.insert(format!("L\t{}\t{region}\t{}\t{}\t0", d.id, d.cc, row(&c)));
        }
        // Each position once, as written (four decimals).
        points.insert((
            d.id,
            (p.lat * 10_000.0).round() as i64,
            (p.lon * 10_000.0).round() as i64,
        ));
    }
    for r in regions.values() {
        out.push_str(r);
        out.push('\n');
    }
    for l in localities.values() {
        out.push_str(l);
        out.push('\n');
    }
    for (id, lat, lon) in points {
        let _ = writeln!(
            out,
            "P\t{:.4}\t{:.4}\t{id}",
            lat as f64 / 10_000.0,
            lon as f64 / 10_000.0
        );
    }
    Ok(out)
}

/// A name as one field of the table.
fn clean(s: &str) -> String {
    s.replace(['\t', '\n', '\r', '|'], " ").trim().to_owned()
}

/// Whether a division of Japan is a rural district (gun) of towns and
/// villages.
fn is_gun(d: &Feature, alts: &[AltName]) -> bool {
    let n = d.name.to_ascii_lowercase();
    n.ends_with("-gun")
        || n.ends_with(" gun")
        || alts
            .iter()
            .any(|a| a.lang == "ja" && a.name.ends_with('\u{90e1}'))
}

/// The last characters a Chinese name may end with, by its English
/// designation.
fn designation(en: &str) -> Option<&'static [char]> {
    let en = en.to_ascii_lowercase();
    // District, township (two forms), city, county, the four kinds of
    // prefecture of Japan, province.
    const DISTRICT: &[char] = &['\u{5340}'];
    let table: [(&str, &'static [char]); 8] = [
        ("district", DISTRICT),
        ("township", &['\u{9109}', '\u{93ae}']),
        ("city", &['\u{5e02}']),
        ("county", &['\u{7e23}']),
        (
            "prefecture",
            &['\u{7e23}', '\u{5e9c}', '\u{90fd}', '\u{9053}'],
        ),
        ("province", &['\u{7701}']),
        ("-ku", DISTRICT),
        ("-gu", DISTRICT),
    ];
    table.iter().find(|(e, _)| en.ends_with(e)).map(|(_, z)| *z)
}

fn tag_rank(lang: &str) -> Option<u8> {
    Some(match lang {
        "zh-Hant" => 0,
        "zh-TW" => 1,
        "zh-HK" | "zh-MO" => 2,
        "zh" => 3,
        "zh-CN" | "zh-Hans" | "zh-SG" => 4,
        "ja" => 5,
        _ => return None,
    })
}

/// The English name shown for a feature of `cc` named `own` by GeoNames:
/// in Japan without macrons and the suffixes of cities, wards, towns and
/// villages; compass points written out (`E. District`).
fn english(own: &str, cc: &str) -> String {
    let mut s = own.to_owned();
    if cc == "JP" {
        s = fold(&s);
        for suffix in [
            " Shi", "-shi", " Ku", "-ku", " Machi", "-machi", " Cho", "-cho", " Mura", "-mura",
        ] {
            if let Some(stem) = s.strip_suffix(suffix)
                && !stem.is_empty()
            {
                s = stem.to_owned();
                break;
            }
        }
    }
    for (short, long) in [
        ("E. ", "East "),
        ("W. ", "West "),
        ("N. ", "North "),
        ("S. ", "South "),
    ] {
        if let Some(rest) = s.strip_prefix(short) {
            s = format!("{long}{rest}");
        }
    }
    s
}

/// Words that end the English names of divisions.
const DESIGNATIONS: [&str; 6] = [
    "County",
    "City",
    "District",
    "Township",
    "Prefecture",
    "Province",
];

fn choose(alts: &[AltName], own: &str, cc: &str, country: bool, conv: &Conversions) -> Chosen {
    let japanese_ok = cc == "JP" || cc == "KR";
    // English: a country's own name; GeoNames' preferred English name
    // (in Japan a short one if there is no other: `Kyoto` for `Kyoto
    // Prefecture`); the feature's own name, or the same with its
    // designation (`Hualien` and `Hualien County`).
    let preferred = |short: bool| {
        alts.iter()
            .find(|a| a.lang == "en" && a.preferred && a.short == short)
    };
    let fuller = alts.iter().find(|a| {
        a.lang == "en"
            && a.name
                .strip_prefix(own)
                .and_then(|rest| rest.strip_prefix(' '))
                .is_some_and(|d| DESIGNATIONS.contains(&d))
    });
    let en = if country {
        own.to_owned()
    } else if let Some(a) =
        preferred(false).or_else(|| (cc == "JP").then(|| preferred(true)).flatten())
    {
        english(&a.name, cc)
    } else if let Some(a) = fuller {
        a.name.clone()
    } else if !own.is_empty() {
        english(own, cc)
    } else {
        alts.iter()
            .find(|a| a.lang == "en")
            .map(|a| a.name.clone())
            .unwrap_or_default()
    };
    let add = |list: &mut Vec<String>, s: String, shown: &str| {
        if !s.is_empty() && s != shown && !list.contains(&s) {
            list.push(s);
        }
    };
    let mut en_aliases: Vec<String> = Vec::new();
    for s in [fold(&en), own.to_owned(), fold(own)] {
        add(&mut en_aliases, s, &en);
    }
    // Countries have many English names, some of them disputed: only the
    // preferred and short ones.
    for a in alts
        .iter()
        .filter(|a| a.lang == "en" && (!country || a.preferred || a.short))
    {
        add(&mut en_aliases, a.name.clone(), &en);
        add(&mut en_aliases, fold(&a.name), &en);
    }
    en_aliases.truncate(MAX_ALIASES);

    // Chinese.
    let wanted = designation(&en).or_else(|| designation(own));
    let mut cands: Vec<(u8, u8, bool, bool, usize, String)> = Vec::new();
    for (order, a) in alts.iter().enumerate() {
        let Some(rank) = tag_rank(&a.lang) else {
            continue;
        };
        let name = if a.lang == "ja" {
            if !japanese_ok || !a.name.chars().all(is_han) {
                continue;
            }
            conv.japanese_to_traditional(&a.name)
        } else {
            if !a.name.chars().any(is_han) {
                continue;
            }
            conv.to_traditional(&a.name)
        };
        let name = if cc == "TW" {
            name.replace(TAI, TAI_OFFICIAL)
        } else {
            name
        };
        let agrees = wanted.is_none_or(|w| name.chars().last().is_some_and(|c| w.contains(&c)));
        cands.push((u8::from(!agrees), rank, !a.preferred, a.short, order, name));
    }
    cands.sort();
    let zh = cands.first().map(|c| c.5.clone()).unwrap_or_default();
    let mut zh_aliases: Vec<String> = Vec::new();
    for c in cands.iter().filter(|c| !country || !c.2 || c.3) {
        add(&mut zh_aliases, c.5.clone(), &zh);
    }
    zh_aliases.truncate(MAX_ALIASES);
    en_aliases.extend(zh_aliases);
    Chosen {
        en,
        zh,
        aliases: en_aliases,
    }
}

#[cfg(test)]
mod tests;
