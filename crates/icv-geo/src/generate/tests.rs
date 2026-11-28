//! The table made from a tiny made-up GeoNames dump.

use super::*;
use crate::Geocoder;

/// OpenCC's tables, a few lines each: simplified-only characters (district,
/// county, you (er), orchid, island), ambiguous ones (wide, cloud, Tai,
/// village), a phrase, and two Japanese forms (ward, prefecture).
fn conversions() -> Conversions {
    Conversions::from_opencc(
        "\u{533a}\t\u{5340}\n\u{53bf}\t\u{7e23}\n\u{5c14}\t\u{723e}\n\u{5e7f}\t\u{5ee3} \u{5e7f}\n\
         \u{4e91}\t\u{96f2} \u{4e91}\n\u{53f0}\t\u{81fa} \u{6aaf} \u{98b1} \u{53f0}\n\
         \u{91cc}\t\u{88cf} \u{91cc} \u{54e9}\n\u{5170}\t\u{862d}\n\u{5c9b}\t\u{5cf6}\n",
        // "Wide area" as one phrase.
        "\u{5e7f}\u{57df}\t\u{5ee3}\u{57df}\n",
        "\u{533a}\t\u{5340}\n\u{770c}\t\u{7e23}\n",
        "",
    )
}

/// A line of `countryInfo.txt`.
fn country(cc: &str, name: &str, id: u32) -> String {
    format!("{cc}\tXXX\t000\tXX\t{name}\tCapital\t1\t1\tAS\t.xx\tXXX\tMoney\t1\t\t\tzz\t{id}\t\t\n")
}

/// A line of `allCountries.txt`.
#[allow(clippy::too_many_arguments)]
fn feature(
    id: u32,
    name: &str,
    lat: f64,
    lon: f64,
    class: &str,
    code: &str,
    cc: &str,
    admin: [&str; 4],
    pop: u64,
) -> String {
    format!(
        "{id}\t{name}\t{name}\t\t{lat}\t{lon}\t{class}\t{code}\t{cc}\t\t{}\t{}\t{}\t{}\t{pop}\t\t0\tAsia/X\t2026-01-01\n",
        admin[0], admin[1], admin[2], admin[3]
    )
}

/// A line of `alternateNamesV2.txt`: flags are preferred, short,
/// colloquial, historic.
fn alt(id: u32, lang: &str, name: &str, flags: &str) -> String {
    let f = |c: char| if flags.contains(c) { "1" } else { "" };
    format!(
        "1\t{id}\t{lang}\t{name}\t{}\t{}\t{}\t{}\t\t\n",
        f('P'),
        f('S'),
        f('C'),
        f('H')
    )
}

struct Dump {
    countries: String,
    features: String,
    names: String,
}

/// Taiwan: a city (ADM2) with two districts (ADM3), one of them with a
/// village (ADM4) and a populated place; an old province (ADM1). Japan: a
/// prefecture with a city and a rural district (gun) with a town. France:
/// a region with a city, a section of it, a hamlet too small and one
/// misfiled. Singapore: its capital.
fn dump() -> Dump {
    let mut c = String::from("#ISO\tISO3\n");
    c += &country("TW", "Taiwan", 1);
    c += &country("JP", "Japan", 2);
    c += &country("FR", "France", 3);
    c += &country("SG", "Singapore", 4);
    let mut f = String::new();
    f += &feature(
        10,
        "Taiwan",
        23.7,
        121.0,
        "A",
        "ADM1",
        "TW",
        ["04", "", "", ""],
        0,
    );
    f += &feature(
        11,
        "Taipei City",
        25.05,
        121.55,
        "A",
        "ADM2",
        "TW",
        ["04", "TPE", "", ""],
        2_500_000,
    );
    f += &feature(
        12,
        "Xinyi District",
        25.03,
        121.57,
        "A",
        "ADM3",
        "TW",
        ["04", "TPE", "A01", ""],
        0,
    );
    f += &feature(
        13,
        "Datong District",
        25.06,
        121.51,
        "A",
        "ADM3",
        "TW",
        ["04", "TPE", "A02", ""],
        0,
    );
    f += &feature(
        14,
        "Some Village",
        25.035,
        121.565,
        "A",
        "ADM4",
        "TW",
        ["04", "TPE", "A01", "001"],
        0,
    );
    f += &feature(
        15,
        "Some Place",
        25.0401,
        121.5751,
        "P",
        "PPL",
        "TW",
        ["04", "TPE", "A01", ""],
        0,
    );
    // A place with no district: no position of a locality.
    f += &feature(
        16,
        "Lost",
        25.0,
        121.6,
        "P",
        "PPL",
        "TW",
        ["04", "TPE", "", ""],
        0,
    );
    f += &feature(
        20,
        "Kyoto Prefecture",
        35.0,
        135.7,
        "A",
        "ADM1",
        "JP",
        ["22", "", "", ""],
        0,
    );
    f += &feature(
        21,
        "Ky\u{14d}to Shi",
        35.02,
        135.75,
        "A",
        "ADM2",
        "JP",
        ["22", "21", "", ""],
        0,
    );
    f += &feature(
        22,
        "Yosa-gun",
        35.5,
        135.1,
        "A",
        "ADM2",
        "JP",
        ["22", "22", "", ""],
        0,
    );
    f += &feature(
        23,
        "Ine Ch\u{14d}",
        35.68,
        135.29,
        "A",
        "ADM3",
        "JP",
        ["22", "22", "2301", ""],
        0,
    );
    f += &feature(
        24,
        "Kyoto",
        35.021,
        135.754,
        "P",
        "PPLA",
        "JP",
        ["22", "21", "", ""],
        1_400_000,
    );
    f += &feature(
        25,
        "Ine",
        35.67,
        135.28,
        "P",
        "PPL",
        "JP",
        ["22", "22", "2301", ""],
        2000,
    );
    f += &feature(
        30,
        "\u{ce}le-de-France",
        48.7,
        2.5,
        "A",
        "ADM1",
        "FR",
        ["11", "", "", ""],
        0,
    );
    f += &feature(
        31,
        "Paris",
        48.8534,
        2.3488,
        "P",
        "PPLC",
        "FR",
        ["11", "75", "", ""],
        2_100_000,
    );
    f += &feature(
        32,
        "Montmartre",
        48.886,
        2.343,
        "P",
        "PPLX",
        "FR",
        ["11", "75", "", ""],
        30000,
    );
    f += &feature(
        33,
        "Hamlet",
        48.5,
        2.0,
        "P",
        "PPL",
        "FR",
        ["11", "", "", ""],
        100,
    );
    f += &feature(
        13527308,
        "Misfiled",
        48.6,
        2.1,
        "P",
        "PPL",
        "FR",
        ["11", "", "", ""],
        9000,
    );
    f += &feature(
        34,
        "Old Town",
        48.7,
        2.2,
        "P",
        "PPLH",
        "FR",
        ["11", "", "", ""],
        9000,
    );
    f += &feature(
        40,
        "Singapore",
        1.29,
        103.85,
        "P",
        "PPLC",
        "SG",
        ["01", "", "", ""],
        5_600_000,
    );
    // A country not in countryInfo.
    f += &feature(
        50,
        "Nowhere",
        1.0,
        1.0,
        "P",
        "PPLC",
        "ZZ",
        ["", "", "", ""],
        5000,
    );
    let mut n = String::new();
    n += &alt(1, "zh-TW", "\u{53f0}\u{7063}", "P");
    n += &alt(11, "zh", "\u{53f0}\u{5317}\u{5e02}", "");
    n += &alt(11, "en", "Taipei City", "");
    // An earlier name first (township), the current one after (district).
    n += &alt(12, "zh", "\u{4fe1}\u{7fa9}\u{9109}", "");
    n += &alt(12, "zh", "\u{4fe1}\u{7fa9}\u{533a}", "");
    n += &alt(12, "en", "Xinyi", "PS");
    // A name with village, already Traditional.
    n += &alt(13, "zh", "\u{842c}\u{91cc}\u{5340}", "");
    n += &alt(13, "en", "Old Datong", "H");
    n += &alt(2, "zh", "\u{65e5}\u{672c}", "P");
    n += &alt(20, "en", "Kyoto", "PS");
    n += &alt(20, "ja", "\u{4eac}\u{90fd}\u{5e9c}", "");
    n += &alt(21, "ja", "\u{4eac}\u{90fd}\u{5e02}", "");
    n += &alt(21, "ja", "\u{304d}\u{3087}\u{3046}\u{3068}\u{3057}", "");
    n += &alt(22, "ja", "\u{4e0e}\u{8b1d}\u{90e1}", "");
    // A ward in Japanese form, then the prefecture's character.
    n += &alt(23, "ja", "\u{4f0a}\u{6839}\u{533a}\u{770c}", "");
    n += &alt(31, "en", "Paris", "P");
    n += &alt(31, "zh", "\u{5df4}\u{9ece}", "");
    n += &alt(30, "zh", "\u{6cd5}\u{5170}\u{897f}\u{5c9b}", "");
    // A simplified name (cloud, wide area) of a made-up kind.
    n += &alt(40, "zh-CN", "\u{4e91}\u{5e7f}\u{57df}", "");
    n += &alt(40, "en", "Lion City", "C");
    Dump {
        countries: c,
        features: f,
        names: n,
    }
}

fn table(d: &Dump) -> String {
    generate(
        d.countries.as_bytes(),
        d.features.as_bytes(),
        d.names.as_bytes(),
        &conversions(),
        &Options {
            version: 20261128,
            sources: vec!["allCountries.zip\t2026-11-28".into()],
        },
    )
    .unwrap()
}

fn line<'a>(t: &'a str, start: &str) -> &'a str {
    t.lines()
        .find(|l| l.starts_with(start))
        .unwrap_or_else(|| panic!("no line {start:?} in\n{t}"))
}

#[test]
fn makes_countries_regions_localities_and_points() {
    let t = table(&dump());
    assert!(t.contains("\nversion\t20261128\n"), "{t}");
    assert!(t.contains("\nsource\tallCountries.zip 2026-11-28\n"));
    // Taiwan written with the official Tai.
    assert_eq!(line(&t, "C\tTW"), "C\tTW\tTaiwan\t\u{81fa}\u{7063}\t");
    assert_eq!(line(&t, "C\tSG"), "C\tSG\tSingapore\t\t");
    // Taiwan's regions are its cities and counties (ADM2).
    assert_eq!(
        line(&t, "R\t11\t"),
        "R\t11\tTW\tTaipei City\t\u{81fa}\u{5317}\u{5e02}\t"
    );
    assert!(!t.contains("R\t10\t"));
    // The district's current name (it ends in district), converted.
    assert_eq!(
        line(&t, "L\t12\t"),
        "L\t12\t11\tTW\tXinyi District\t\u{4fe1}\u{7fa9}\u{5340}\tXinyi|\u{4fe1}\u{7fa9}\u{9109}\t0"
    );
    // Already Traditional: the village character stays.
    assert_eq!(
        line(&t, "L\t13\t"),
        "L\t13\t11\tTW\tDatong District\t\u{842c}\u{91cc}\u{5340}\t\t0"
    );
    // Xinyi's positions: itself, its village and its place; Datong's own.
    let points: Vec<&str> = t.lines().filter(|l| l.starts_with("P\t")).collect();
    assert_eq!(
        points.iter().filter(|l| l.ends_with("\t12")).count(),
        3,
        "{points:?}"
    );
    assert!(points.contains(&"P\t25.0600\t121.5100\t13"));
    // Where the place is, as GeoNames has it (to about 10 m).
    assert!(points.contains(&"P\t25.0401\t121.5751\t12"), "{points:?}");
    // Japan: the city by its kanji, without macron or suffix; the town of
    // the rural district, not the district.
    assert_eq!(
        line(&t, "L\t21\t"),
        "L\t21\t20\tJP\tKyoto\t\u{4eac}\u{90fd}\u{5e02}\tKy\u{14d}to Shi|Kyoto Shi\t0"
    );
    assert_eq!(
        line(&t, "L\t23\t"),
        "L\t23\t20\tJP\tIne\t\u{4f0a}\u{6839}\u{5340}\u{7e23}\tIne Ch\u{14d}|Ine Cho\t0"
    );
    assert!(!t.contains("L\t22\t"));
    assert_eq!(
        line(&t, "R\t20\t"),
        "R\t20\tJP\tKyoto\t\u{4eac}\u{90fd}\u{5e9c}\tKyoto Prefecture"
    );
    // Elsewhere: places with their size and position; the region
    // converted from Simplified Chinese.
    assert_eq!(
        line(&t, "L\t31\t"),
        "L\t31\t30\tFR\tParis\t\u{5df4}\u{9ece}\t\t72\t48.8534\t2.3488"
    );
    assert_eq!(
        line(&t, "R\t30\t"),
        "R\t30\tFR\t\u{ce}le-de-France\t\u{6cd5}\u{862d}\u{897f}\u{5cf6}\tIle-de-France"
    );
    // A city-state's capital reaches no farther than a village; phrases
    // first; colloquial names are left out.
    assert_eq!(
        line(&t, "L\t40\t"),
        "L\t40\t0\tSG\tSingapore\t\u{96f2}\u{5ee3}\u{57df}\t\t0\t1.2900\t103.8500"
    );
    // Sections, small, misfiled and historical places, and countries
    // GeoNames does not list, are left out.
    for id in ["32", "33", "13527308", "34", "50", "16"] {
        assert!(!t.contains(&format!("L\t{id}\t")), "{id}");
    }
}

#[test]
fn the_table_compiles_and_names_positions() {
    let g = Geocoder::from_table(&table(&dump())).unwrap();
    assert_eq!(g.version(), 20261128);
    let p = g.lookup(25.036, 121.566).unwrap();
    assert_eq!(p.locality.unwrap().en, "Xinyi District");
    assert_eq!(p.region.unwrap().zh_hant, Some("\u{81fa}\u{5317}\u{5e02}"));
    assert_eq!(p.country.en, "Taiwan");
    let p = g.lookup(48.86, 2.35).unwrap();
    assert_eq!((p.country_code, p.locality.unwrap().en), ("FR", "Paris"));
    let p = g.lookup(35.675, 135.285).unwrap();
    assert_eq!(p.locality.unwrap().en, "Ine");
}

#[test]
fn the_same_inputs_make_the_same_table() {
    let d = dump();
    let first = table(&d);
    // Lines in another order.
    let reversed = Dump {
        countries: d
            .countries
            .lines()
            .rev()
            .map(|l| format!("{l}\n"))
            .collect(),
        features: d.features.lines().rev().map(|l| format!("{l}\n")).collect(),
        names: d.names.clone(),
    };
    assert_eq!(table(&reversed), first);
    assert_eq!(table(&d), first);
}

#[test]
fn converts_names_to_traditional_chinese() {
    let c = conversions();
    // Already Traditional (village, Tai): unchanged.
    assert_eq!(
        c.to_traditional("\u{7389}\u{91cc}\u{93ae}"),
        "\u{7389}\u{91cc}\u{93ae}"
    );
    assert_eq!(
        c.to_traditional("\u{53f0}\u{6771}\u{7e23}"),
        "\u{53f0}\u{6771}\u{7e23}"
    );
    // Simplified (you, district): converted; village kept although
    // OpenCC's first choice is another.
    assert_eq!(c.to_traditional("\u{9996}\u{5c14}"), "\u{9996}\u{723e}");
    assert_eq!(
        c.to_traditional("\u{4e07}\u{91cc}\u{533a}"),
        "\u{4e07}\u{91cc}\u{5340}"
    );
    // Cloud is Simplified in a name.
    assert_eq!(c.to_traditional("\u{4e91}\u{5357}"), "\u{96f2}\u{5357}");
    // Japanese forms; Tai stays.
    assert_eq!(
        c.japanese_to_traditional("\u{53f0}\u{6771}\u{533a}"),
        "\u{53f0}\u{6771}\u{5340}"
    );
}

#[test]
fn folds_diacritics() {
    assert_eq!(fold("Ky\u{14d}to"), "Kyoto");
    assert_eq!(fold("\u{ce}le-de-France"), "Ile-de-France");
    assert_eq!(fold("\u{141}\u{f3}d\u{17a} Stra\u{df}e"), "Lodz Strasse");
    assert_eq!(fold("Waik\u{12b}k\u{12b}"), "Waikiki");
}
