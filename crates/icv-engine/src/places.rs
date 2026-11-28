//! Place names from the place data built into the program
//! ([`icv_geo`]): what the catalog names items by when a sync writes them
//! and when the server names the rest in the background.

use std::sync::Arc;

use icv_catalog::{PlaceInput, PlaceName, PlaceResolver};
use icv_geo::{Geocoder, Names};

/// Goes up when the way places are found or named changes (the lookup, or
/// the labels the catalog makes), so that every stored place is found
/// again, as with a new snapshot of the data.
const RULES: i64 = 1;

/// The resolver of the built-in place data.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuiltInPlaces;

impl BuiltInPlaces {
    /// The version items are named with: the data's snapshot date and
    /// [`RULES`] (`2026112801`).
    pub fn data_version() -> i64 {
        i64::from(Geocoder::embedded().version()) * 100 + RULES
    }
}

fn name(n: Names<'_>) -> PlaceName {
    PlaceName {
        en: n.en.to_owned(),
        zh_hant: n.zh_hant.map(str::to_owned),
    }
}

impl PlaceResolver for BuiltInPlaces {
    fn version(&self) -> i64 {
        Self::data_version()
    }

    fn resolve(&self, latitude: f64, longitude: f64) -> Option<PlaceInput> {
        let p = Geocoder::embedded().lookup(latitude, longitude)?;
        let mut aliases: Vec<String> = Vec::new();
        for n in [Some(p.country), p.region, p.locality]
            .into_iter()
            .flatten()
        {
            for a in n.aliases() {
                if !aliases.iter().any(|x| x == a) {
                    aliases.push(a.to_owned());
                }
            }
        }
        Some(PlaceInput {
            key: p.key(),
            country_code: p.country_code.to_owned(),
            country: name(p.country),
            region: p.region.map(name),
            locality: p.locality.map(name),
            aliases,
        })
    }
}

/// The built-in place data, for [`icv_catalog::Catalog::set_place_resolver`].
pub fn resolver() -> Arc<dyn PlaceResolver> {
    Arc::new(BuiltInPlaces)
}
