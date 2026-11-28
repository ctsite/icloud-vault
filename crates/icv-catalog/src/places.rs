//! The names of the places items were taken at, found from their
//! coordinates by a [`PlaceResolver`] (the program's offline place data).
//!
//! A place is stored once (`places`), with its names in English and
//! Traditional Chinese, the labels the website shows, and every form of
//! its names to search by; items point at it (`assets.place_id`) and
//! record the version of the place data that found it
//! (`assets.place_version`). An item is due when it has coordinates and
//! another version (or none): new items, items whose coordinates changed
//! (the sync clears their place), and every item once a new version of the
//! data comes. A sync names the items of each batch it writes when the
//! catalog has a resolver ([`crate::Catalog::set_place_resolver`]);
//! [`Writer::fill_places`] names the rest in small batches, in the
//! background. Naming an item is not a change iCloud made: it sends no
//! `asset.updated`.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::Writer;
use crate::error::Result;
use crate::fts;
use crate::ids::AccountId;

/// A name in the languages the website has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceName {
    pub en: String,
    /// Traditional Chinese, where the data has a Chinese name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zh_hant: Option<String>,
}

/// A place, as a resolver names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaceInput {
    /// The resolver's stable name of the place: items with the same key
    /// share one place.
    pub key: String,
    /// ISO 3166-1 alpha-2.
    pub country_code: String,
    pub country: PlaceName,
    /// The first-level region (a county or city of Taiwan, a prefecture of
    /// Japan, a state).
    pub region: Option<PlaceName>,
    /// The city, town or district.
    pub locality: Option<PlaceName>,
    /// More names to search by (other spellings, earlier names).
    pub aliases: Vec<String>,
}

/// Names places from coordinates.
pub trait PlaceResolver: Send + Sync {
    /// The version of the data: places found with another are found again.
    fn version(&self) -> i64;
    /// The place at a position, `None` far from any (at sea).
    fn resolve(&self, latitude: f64, longitude: f64) -> Option<PlaceInput>;
}

/// How a place is shown: the two most specific names (`Xinyi District,
/// Taipei City`) and all of them with the country, in each language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceLabel {
    pub short: PlaceName,
    pub full: PlaceName,
    /// ISO 3166-1 alpha-2.
    pub country: String,
}

/// What [`Writer::fill_places`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaceFill {
    /// Items named (or found to have no place).
    pub filled: u64,
    /// The accounts of those items.
    pub accounts: Vec<AccountId>,
    /// Whether more items are due.
    pub more: bool,
}

/// One part of a label: its text in English and in Chinese (the English
/// one where there is no Chinese name).
fn parts(p: &PlaceInput) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    for n in [Some(&p.country), p.region.as_ref(), p.locality.as_ref()]
        .into_iter()
        .flatten()
    {
        let en = n.en.trim();
        let zh = n
            .zh_hant
            .as_deref()
            .map(str::trim)
            .filter(|z| !z.is_empty());
        if !en.is_empty() {
            out.push((en, zh.unwrap_or(en)));
        }
    }
    out
}

/// The parts of one language, most specific first, without one that says
/// the same as the one before it (`Kyoto, Kyoto`).
fn distinct<'a>(parts: impl DoubleEndedIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    for p in parts.rev() {
        if out
            .last()
            .is_none_or(|last| last.to_lowercase() != p.to_lowercase())
        {
            out.push(p);
        }
    }
    out
}

/// Chinese parts, biggest first, written together (with a space between
/// two that are not both in Chinese characters).
fn join_zh(parts: &[&str]) -> String {
    let mut out = String::new();
    for p in parts {
        let joined = match (out.chars().last(), p.chars().next()) {
            (Some(a), Some(b)) => fts::is_unspaced(a) && fts::is_unspaced(b),
            _ => true,
        };
        if !joined {
            out.push(' ');
        }
        out.push_str(p);
    }
    out
}

/// The labels of a place.
pub(crate) fn label_of(p: &PlaceInput) -> PlaceLabel {
    let parts = parts(p);
    // Most specific first, the country last.
    let en = distinct(parts.iter().map(|x| x.0));
    let zh = distinct(parts.iter().map(|x| x.1));
    // The two most specific below the country (the country alone when
    // there is nothing below it).
    let short = |all: &[&str]| -> Vec<String> {
        let n = all.len().saturating_sub(1).clamp(1, 2).min(all.len());
        all[..n].iter().rev().map(|s| (*s).to_owned()).collect()
    };
    let en_short = short(&en);
    let zh_short = short(&zh);
    let zh_short: Vec<&str> = zh_short.iter().map(String::as_str).collect();
    let mut en_short = en_short;
    en_short.reverse();
    let zh_all: Vec<&str> = zh.iter().rev().copied().collect();
    PlaceLabel {
        short: PlaceName {
            en: en_short.join(", "),
            zh_hant: Some(join_zh(&zh_short)),
        },
        full: PlaceName {
            en: en.join(", "),
            zh_hant: Some(join_zh(&zh_all)),
        },
        country: p.country_code.clone(),
    }
}

/// "Tai" as most write it, and as Taiwan's official names do: the search
/// finds a name written either way.
const TAI: char = '\u{53f0}';
const TAI_OFFICIAL: char = '\u{81fa}';

/// Every form of a place's names to search by, lower case, one per line:
/// the labels, each name, the aliases, and each of those with the other
/// way of writing Tai.
pub(crate) fn search_text(p: &PlaceInput, label: &PlaceLabel) -> String {
    let mut forms: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let s = s.trim().to_lowercase();
        if s.is_empty() {
            return;
        }
        let swapped: Vec<String> = [
            s.replace(TAI_OFFICIAL, &TAI.to_string()),
            s.replace(TAI, &TAI_OFFICIAL.to_string()),
        ]
        .into_iter()
        .filter(|v| *v != s)
        .collect();
        for v in std::iter::once(s).chain(swapped) {
            if !forms.contains(&v) {
                forms.push(v);
            }
        }
    };
    for n in [&label.short, &label.full] {
        add(&n.en);
        add(n.zh_hant.as_deref().unwrap_or_default());
    }
    for n in [Some(&p.country), p.region.as_ref(), p.locality.as_ref()]
        .into_iter()
        .flatten()
    {
        add(&n.en);
        add(n.zh_hant.as_deref().unwrap_or_default());
    }
    for a in &p.aliases {
        add(a);
    }
    forms.join("\n")
}

/// The id of a place's row, written (or rewritten, by another version of
/// the data) as needed. `cache` holds the keys this batch wrote.
fn place_row(
    conn: &Connection,
    p: &PlaceInput,
    version: i64,
    cache: &mut HashMap<String, i64>,
) -> Result<i64> {
    if let Some(id) = cache.get(&p.key) {
        return Ok(*id);
    }
    let stored: Option<(i64, i64)> = conn
        .prepare_cached("SELECT id, version FROM places WHERE key = ?1")?
        .query_row([&p.key], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let id = match stored {
        Some((id, v)) if v == version => id,
        _ => {
            let label = label_of(p);
            let names = serde_json::json!({
                "country": p.country,
                "region": p.region,
                "locality": p.locality,
            });
            conn.prepare_cached(
                "INSERT INTO places (key, country, names, short_en, short_zh, full_en, full_zh,
                                     search, version)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (key) DO UPDATE SET country = excluded.country,
                     names = excluded.names, short_en = excluded.short_en,
                     short_zh = excluded.short_zh, full_en = excluded.full_en,
                     full_zh = excluded.full_zh, search = excluded.search,
                     version = excluded.version
                 RETURNING id",
            )?
            .query_row(
                params![
                    p.key,
                    p.country_code,
                    names.to_string(),
                    label.short.en,
                    label.short.zh_hant,
                    label.full.en,
                    label.full.zh_hant,
                    search_text(p, &label),
                    version,
                ],
                |r| r.get(0),
            )?
        }
    };
    cache.insert(p.key.clone(), id);
    Ok(id)
}

/// Names one item if it is due. Returns whether it was. The caller
/// rebuilds its search text.
pub(crate) fn name_asset(
    conn: &Connection,
    resolver: &dyn PlaceResolver,
    asset: i64,
    cache: &mut HashMap<String, i64>,
) -> Result<bool> {
    let version = resolver.version();
    let row: Option<(Option<f64>, Option<f64>, Option<i64>)> = conn
        .prepare_cached("SELECT latitude, longitude, place_version FROM assets WHERE id = ?1")?
        .query_row([asset], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((Some(lat), Some(lon), stored)) = row else {
        return Ok(false);
    };
    if stored == Some(version) {
        return Ok(false);
    }
    let place = match resolver.resolve(lat, lon) {
        Some(p) => Some(place_row(conn, &p, version, cache)?),
        None => None,
    };
    conn.prepare_cached("UPDATE assets SET place_id = ?2, place_version = ?3 WHERE id = ?1")?
        .execute(params![asset, place, version])?;
    Ok(true)
}

/// The labels of places by id.
pub(crate) fn labels(conn: &Connection, ids: &[i64]) -> Result<HashMap<i64, PlaceLabel>> {
    let mut out = HashMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT short_en, short_zh, full_en, full_zh, country FROM places WHERE id = ?1",
    )?;
    for id in ids {
        if out.contains_key(id) {
            continue;
        }
        if let Some(l) = stmt
            .query_row([id], |r| {
                Ok(PlaceLabel {
                    short: PlaceName {
                        en: r.get(0)?,
                        zh_hant: r.get(1)?,
                    },
                    full: PlaceName {
                        en: r.get(2)?,
                        zh_hant: r.get(3)?,
                    },
                    country: r.get(4)?,
                })
            })
            .optional()?
        {
            out.insert(*id, l);
        }
    }
    Ok(out)
}

/// Items named at most per [`Writer::fill_places`].
pub const FILL_BATCH: usize = 200;

impl Writer<'_> {
    /// Names up to `limit` due items (whatever their area) with the
    /// catalog's resolver, in one transaction, and rebuilds their search
    /// text. Once none is due, drops the places no item uses any more.
    /// Nothing happens without a resolver.
    pub fn fill_places(&mut self, limit: usize) -> Result<PlaceFill> {
        let Some(resolver) = self.places.clone() else {
            return Ok(PlaceFill::default());
        };
        let version = resolver.version();
        let tx = self.tx()?;
        let due: Vec<(i64, i64)> = tx
            .prepare_cached(
                "SELECT id, account_id FROM assets
                 WHERE latitude IS NOT NULL AND place_version IS NOT ?1
                 LIMIT ?2",
            )?
            .query_map(
                params![version, i64::try_from(limit).unwrap_or(i64::MAX)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .collect::<rusqlite::Result<_>>()?;
        let mut cache = HashMap::new();
        let mut out = PlaceFill::default();
        for (id, account) in &due {
            if name_asset(&tx, resolver.as_ref(), *id, &mut cache)? {
                fts::reindex_asset(&tx, *id)?;
                out.filled += 1;
                let account = AccountId::new(*account);
                if !out.accounts.contains(&account) {
                    out.accounts.push(account);
                }
            }
        }
        out.more = due.len() >= limit;
        if !out.more {
            tx.execute(
                "DELETE FROM places WHERE id NOT IN
                     (SELECT place_id FROM assets WHERE place_id IS NOT NULL)",
                [],
            )?;
        }
        tx.commit()?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(en: &str, zh: Option<&str>) -> PlaceName {
        PlaceName {
            en: en.into(),
            zh_hant: zh.map(Into::into),
        }
    }

    fn taipei_101() -> PlaceInput {
        PlaceInput {
            key: "L1".into(),
            country_code: "TW".into(),
            country: name("Taiwan", Some("\u{81fa}\u{7063}")),
            region: Some(name("Taipei City", Some("\u{81fa}\u{5317}\u{5e02}"))),
            locality: Some(name("Xinyi District", Some("\u{4fe1}\u{7fa9}\u{5340}"))),
            aliases: vec!["Xinyi".into()],
        }
    }

    #[test]
    fn labels_in_both_languages() {
        let l = label_of(&taipei_101());
        assert_eq!(l.short.en, "Xinyi District, Taipei City");
        assert_eq!(
            l.short.zh_hant.as_deref(),
            Some("\u{81fa}\u{5317}\u{5e02}\u{4fe1}\u{7fa9}\u{5340}")
        );
        assert_eq!(l.full.en, "Xinyi District, Taipei City, Taiwan");
        assert_eq!(
            l.full.zh_hant.as_deref(),
            Some("\u{81fa}\u{7063}\u{81fa}\u{5317}\u{5e02}\u{4fe1}\u{7fa9}\u{5340}")
        );
        assert_eq!(l.country, "TW");
    }

    #[test]
    fn labels_say_a_name_once_and_mix_scripts_with_a_space() {
        // Kyoto, in Kyoto Prefecture: English says Kyoto once.
        let kyoto = PlaceInput {
            key: "L2".into(),
            country_code: "JP".into(),
            country: name("Japan", Some("\u{65e5}\u{672c}")),
            region: Some(name("Kyoto", Some("\u{4eac}\u{90fd}\u{5e9c}"))),
            locality: Some(name("Kyoto", Some("\u{4eac}\u{90fd}\u{5e02}"))),
            aliases: vec![],
        };
        let l = label_of(&kyoto);
        assert_eq!(
            (l.short.en.as_str(), l.full.en.as_str()),
            ("Kyoto", "Kyoto, Japan")
        );
        // A district without a Chinese name, in a region with one.
        let busan = PlaceInput {
            key: "L3".into(),
            country_code: "KR".into(),
            country: name("South Korea", Some("\u{5357}\u{97d3}")),
            region: Some(name("Busan", Some("\u{91dc}\u{5c71}"))),
            locality: Some(name("Haeundae-gu", None)),
            aliases: vec![],
        };
        let l = label_of(&busan);
        assert_eq!(
            l.short.zh_hant.as_deref(),
            Some("\u{91dc}\u{5c71} Haeundae-gu")
        );
        // A city-state: the city is the country.
        let singapore = PlaceInput {
            key: "L4".into(),
            country_code: "SG".into(),
            country: name("Singapore", None),
            region: None,
            locality: Some(name("Singapore", None)),
            aliases: vec![],
        };
        let l = label_of(&singapore);
        assert_eq!(
            (l.short.en.as_str(), l.full.en.as_str()),
            ("Singapore", "Singapore")
        );
        // Only a region (at sea), only a country.
        let mut sea = taipei_101();
        sea.locality = None;
        let l = label_of(&sea);
        assert_eq!(
            (l.short.en.as_str(), l.full.en.as_str()),
            ("Taipei City", "Taipei City, Taiwan")
        );
        sea.region = None;
        let l = label_of(&sea);
        assert_eq!(
            (l.short.en.as_str(), l.full.en.as_str()),
            ("Taiwan", "Taiwan")
        );
    }

    #[test]
    fn search_text_holds_every_form_in_lower_case() {
        let p = taipei_101();
        let text = search_text(&p, &label_of(&p));
        let forms: Vec<&str> = text.lines().collect();
        for want in [
            "xinyi district, taipei city",
            "xinyi",
            "taiwan",
            // Both ways of writing Tai.
            "\u{81fa}\u{5317}\u{5e02}\u{4fe1}\u{7fa9}\u{5340}",
            "\u{53f0}\u{5317}\u{5e02}\u{4fe1}\u{7fa9}\u{5340}",
            "\u{53f0}\u{7063}",
        ] {
            assert!(forms.contains(&want), "{want:?} in {forms:?}");
        }
        assert_eq!(forms.len(), {
            let mut d = forms.clone();
            d.sort_unstable();
            d.dedup();
            d.len()
        });
    }
}
