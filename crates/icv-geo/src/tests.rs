//! Lookups in made-up tables.

use std::borrow::Cow;

use super::*;

/// Two made-up countries on the equator: Aland (AA) around longitude 10
/// and Beland (BB) east of it from longitude 10.5. A degree is about
/// 111 km.
const TABLE: &str = "\
# a comment
version\t20240102
source\tmade up
C\tAA\tAland\t\u{7532}\u{570b}\tA-land
C\tBB\tBeland\t\t
R\t10\tAA\tNorth Province\t\u{5317}\u{7701}\t
R\t20\tBB\tEast Province\t\t
L\t100\t10\tAA\tSmallton\t\u{5c0f}\u{93ae}\tSmall Town|Smalltown\t0\t0.0\t10.0
L\t101\t10\tAA\tVillage\t\t\t0\t0.0\t10.05
L\t102\t10\tAA\tBorderton\t\t\t0\t0.0\t10.45
L\t200\t20\tBB\tBig City\t\u{5927}\u{5e02}\t\t200\t0.0\t10.6
L\t201\t20\tBB\tBville\t\t\t0\t0.0\t10.75
L\t300\t10\tAA\tDistrict One\t\t\t0
P\t0.1\t10.0\t300
P\t0.12\t10.02\t300
";

fn geocoder() -> Geocoder {
    Geocoder::from_table(TABLE).expect("the table compiles")
}

#[test]
fn names_the_locality_its_region_and_country() {
    let g = geocoder();
    assert_eq!(g.version(), 20240102);
    assert_eq!(g.counts(), [2, 2, 6, 7]);
    let p = g.lookup(0.001, 10.001).unwrap();
    assert_eq!(p.country_code, "AA");
    assert_eq!(p.country.en, "Aland");
    assert_eq!(p.country.zh_hant, Some("\u{7532}\u{570b}"));
    assert_eq!(p.country.aliases().collect::<Vec<_>>(), ["A-land"]);
    assert_eq!(p.region.unwrap().en, "North Province");
    let l = p.locality.unwrap();
    assert_eq!((l.en, l.zh_hant), ("Smallton", Some("\u{5c0f}\u{93ae}")));
    assert_eq!(l.aliases().collect::<Vec<_>>(), ["Small Town", "Smalltown"]);
    assert_eq!(p.key(), "L100");
    assert!(p.distance_km < 0.2, "{}", p.distance_km);
    // A locality with only extra points.
    let p = g.lookup(0.11, 10.01).unwrap();
    assert_eq!(p.locality.unwrap().en, "District One");
    assert_eq!(p.key(), "L300");
    assert_eq!(p.locality.unwrap().zh_hant, None);
    assert_eq!(p.locality.unwrap().aliases().count(), 0);
}

#[test]
fn a_big_city_reaches_farther_but_not_across_a_border() {
    let g = geocoder();
    // 5.6 km from Bville, 11 km from Big City: Big City.
    let p = g.lookup(0.0, 10.70).unwrap();
    assert_eq!(p.locality.unwrap().en, "Big City");
    assert_eq!(p.region.unwrap().en, "East Province");
    // 3.3 km from Borderton in Aland, 20 km from Big City: Aland's
    // Borderton, though Big City would reach.
    let p = g.lookup(0.0, 10.42).unwrap();
    assert_eq!(p.country_code, "AA");
    assert_eq!(p.locality.unwrap().en, "Borderton");
}

#[test]
fn far_from_localities_only_the_region_and_country() {
    let g = geocoder();
    // 30 km north of Smallton: no locality within reach.
    let p = g.lookup(0.4, 10.0).unwrap();
    assert_eq!(p.locality, None);
    assert_eq!(p.region.unwrap().en, "North Province");
    assert_eq!(p.key(), "R10");
    // 100 km away: nothing.
    assert_eq!(g.lookup(1.0, 9.5), None);
    assert_eq!(g.lookup(-45.0, -120.0), None);
}

#[test]
fn positions_outside_the_globe_have_no_place() {
    let g = geocoder();
    for (lat, lon) in [
        (f64::NAN, 10.0),
        (0.0, f64::INFINITY),
        (91.0, 10.0),
        (0.0, 181.0),
    ] {
        assert_eq!(g.lookup(lat, lon), None);
    }
}

#[test]
fn a_region_without_a_locality_gives_its_country() {
    let table = "version\t1\nC\tAA\tAland\t\t\nL\t1\t0\tAA\tLonely\t\t\t0\t5.0\t5.0\n";
    let g = Geocoder::from_table(table).unwrap();
    let p = g.lookup(5.3, 5.0).unwrap();
    assert_eq!((p.region, p.locality), (None, None));
    assert_eq!(p.key(), "CAA");
}

#[test]
fn tables_that_do_not_compile() {
    let cases = [
        ("C\tAA\tAland\t\t\n", 0, "no version line"),
        ("version\t1\nX\t1\n", 2, "unknown record"),
        (
            "version\t1\nR\t1\tAA\tR\t\t\n",
            2,
            "country \"AA\" is not defined",
        ),
        (
            "version\t1\nC\tAA\tA\t\t\nL\t1\t9\tAA\tL\t\t\t0\n",
            3,
            "region 9 is not defined",
        ),
        (
            "version\t1\nC\tAA\tA\t\t\nL\t1\t0\tAA\tL\t\t\t0\nL\t1\t0\tAA\tM\t\t\t0\n",
            4,
            "locality 1 twice",
        ),
        (
            "version\t1\nC\tAA\tA\t\t\nL\t1\t0\tAA\tL\t\t\t0\t95\t0\n",
            3,
            "outside the globe",
        ),
        (
            "version\t1\nC\tAA\tA\t\t\nP\t1\t1\t7\n",
            3,
            "locality 7 is not defined",
        ),
        ("version\t1\nC\taa\tA\t\t\n", 2, "not a country code"),
        ("version\t1\nC\tAA\tA\t\n", 2, "4 fields"),
    ];
    for (text, line, what) in cases {
        match Geocoder::from_table(text) {
            Err(Error::Table(e)) => {
                assert_eq!(e.line, line, "{text:?}: {e}");
                assert!(e.message.contains(what), "{text:?}: {e}");
            }
            other => panic!("{text:?}: {other:?}"),
        }
    }
}

#[test]
fn data_out_of_shape_is_refused() {
    let bytes = compile::compile(TABLE).unwrap();
    assert!(Geocoder::from_bytes(Cow::Owned(bytes.clone())).is_ok());
    assert!(Geocoder::from_bytes(Cow::Owned(bytes[..bytes.len() - 1].to_vec())).is_err());
    assert!(Geocoder::from_bytes(Cow::Borrowed(b"ICVGEO\x00\x02")).is_err());
    let mut bad = bytes.clone();
    // The first point's locality, beyond the last locality.
    let at_points = HEADER + 2 * COUNTRY + 2 * REGION + 6 * LOCALITY;
    bad[at_points + 12..at_points + 16].copy_from_slice(&9u32.to_le_bytes());
    assert_eq!(
        Geocoder::from_bytes(Cow::Owned(bad)).unwrap_err(),
        Error::Data("a point out of place")
    );
}

/// A small deterministic generator for the comparison below.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[test]
fn the_tree_finds_what_a_search_of_every_point_finds() {
    // 3,000 localities of two countries in a 4 by 4 degree box across the
    // antimeridian, of random sizes.
    let mut g = Lcg(7);
    let mut table = String::from("version\t1\nC\tAA\tA\t\t\nC\tBB\tB\t\t\n");
    let mut all = Vec::new();
    for id in 1..=3000u32 {
        let lat = -2.0 + 4.0 * g.next();
        let mut lon = 178.0 + 4.0 * g.next();
        if lon > 180.0 {
            lon -= 360.0;
        }
        // As the table has them.
        let (lat, lon): (f64, f64) = (
            format!("{lat:.4}").parse().unwrap(),
            format!("{lon:.4}").parse().unwrap(),
        );
        let size = (g.next() * 255.0) as u8;
        let cc = if g.next() < 0.5 { "AA" } else { "BB" };
        table.push_str(&format!(
            "L\t{id}\t0\t{cc}\tL{id}\t\t\t{size}\t{lat:.4}\t{lon:.4}\n"
        ));
        all.push((id, cc, size, unit_vector(lat, lon).map(f64::from)));
    }
    let geo = Geocoder::from_table(&table).unwrap();
    for _ in 0..500 {
        let lat = -2.5 + 5.0 * g.next();
        let mut lon = 177.5 + 5.0 * g.next();
        if lon > 180.0 {
            lon -= 360.0;
        }
        let q = unit_vector(lat, lon).map(f64::from);
        let nearest = all
            .iter()
            .map(|p| (km_between(&q, &p.3), p))
            .filter(|(km, _)| *km <= REGION_KM)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let found = geo.lookup(lat, lon);
        let Some((near_km, near)) = nearest else {
            assert_eq!(found, None);
            continue;
        };
        let found = found.expect("a point within reach");
        assert_eq!(found.country_code, near.1);
        let best = all
            .iter()
            .filter(|p| p.1 == near.1)
            .map(|p| (km_between(&q, &p.3), p))
            .filter(|(km, _)| *km <= LOCALITY_KM)
            .map(|(km, p)| (km / reach(p.2), km, p))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, km, p)) => {
                assert_eq!(found.key(), format!("L{}", p.0));
                assert!((found.distance_km - km).abs() < 1e-9);
            }
            None => {
                assert_eq!(found.locality, None);
                assert!((found.distance_km - near_km).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn sizes_grow_with_the_square_root_of_the_population() {
    assert_eq!(size_of(0), 0);
    assert_eq!(size_of(400), 1);
    assert_eq!(size_of(1_000_000), 50);
    assert_eq!(size_of(100_000_000), 255);
    assert!((reach(255) - MAX_REACH).abs() < 1e-12);
}

#[test]
fn the_embedded_data_opens_and_every_record_is_in_shape() {
    let g = Geocoder::embedded();
    assert!(g.version() >= 20000101, "{}", g.version());
    // What the build made passes the full check too.
    let checked = Geocoder::from_bytes(Cow::Borrowed(EMBEDDED)).unwrap();
    assert_eq!(checked.counts(), g.counts());
}
