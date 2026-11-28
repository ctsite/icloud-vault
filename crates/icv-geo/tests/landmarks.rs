//! What the data built into the program names well-known places: a check
//! of each new snapshot (`scripts/geodata.sh`). The positions are public
//! landmarks.

use icv_geo::Geocoder;

/// (what, latitude, longitude, country, region, locality) in English.
const LANDMARKS: &[(&str, f64, f64, &str, &str, &str)] = &[
    (
        "Taipei 101",
        25.0340,
        121.5645,
        "TW",
        "Taipei City",
        "Xinyi District",
    ),
    (
        "Shilin Night Market",
        25.0880,
        121.5241,
        "TW",
        "Taipei City",
        "Shilin District",
    ),
    (
        "Banqiao Station",
        25.0143,
        121.4635,
        "TW",
        "New Taipei City",
        "Banqiao District",
    ),
    (
        "Jiufen",
        25.1092,
        121.8452,
        "TW",
        "New Taipei City",
        "Ruifang District",
    ),
    (
        "Fengjia Night Market",
        24.1747,
        120.6466,
        "TW",
        "Taichung City",
        "Xitun District",
    ),
    (
        "Anping Fort",
        23.0016,
        120.1606,
        "TW",
        "Tainan",
        "Anping District",
    ),
    // Near the borders of the next district.
    (
        "Chihkan Tower",
        22.9975,
        120.2025,
        "TW",
        "Tainan",
        "Zhongxi District",
    ),
    (
        "Pier-2 Art Center",
        22.6200,
        120.2817,
        "TW",
        "Kaohsiung",
        "Yancheng District",
    ),
    (
        "Lotus Pond",
        22.6810,
        120.2950,
        "TW",
        "Kaohsiung",
        "Zuoying District",
    ),
    (
        "Shakadang, Taroko",
        24.1594,
        121.6213,
        "TW",
        "Hualien County",
        "Xiulin Township",
    ),
    (
        "Magong",
        23.5654,
        119.5793,
        "TW",
        "Penghu County",
        "Magong City",
    ),
    (
        "Green Island",
        22.6617,
        121.4900,
        "TW",
        "Taitung",
        "Lvdao Township",
    ),
    (
        "Jincheng, Kinmen",
        24.4340,
        118.3170,
        "TW",
        "Kinmen County",
        "Jincheng Township",
    ),
    (
        "Nangan, Matsu",
        26.1590,
        119.9490,
        "TW",
        "Lienchiang County",
        "Nangan Township",
    ),
    ("Kiyomizu-dera", 34.9949, 135.7850, "JP", "Kyoto", "Kyoto"),
    (
        "Shibuya Crossing",
        35.6595,
        139.7005,
        "JP",
        "Tokyo",
        "Shibuya",
    ),
    (
        "Dotonbori",
        34.6687,
        135.5013,
        "JP",
        "Osaka Prefecture",
        "Osaka",
    ),
    (
        "Kokusai-dori, Naha",
        26.2150,
        127.6870,
        "JP",
        "Okinawa",
        "Naha",
    ),
    ("Haeundae", 35.1587, 129.1604, "KR", "Busan", "Haeundae-gu"),
    (
        "Gyeongbokgung",
        37.5796,
        126.9770,
        "KR",
        "Seoul",
        "Jongno-gu",
    ),
    (
        "Tsim Sha Tsui",
        22.2988,
        114.1722,
        "HK",
        "Kowloon City District",
        "Tsim Sha Tsui",
    ),
    ("Xiamen", 24.4475, 118.0670, "CN", "Fujian", "Xiamen"),
    ("Big Ben", 51.5007, -0.1246, "GB", "England", "London"),
    ("Colosseum", 41.8902, 12.4922, "IT", "Lazio", "Rome"),
    (
        "Times Square",
        40.7580,
        -73.9855,
        "US",
        "New York",
        "New York City",
    ),
    (
        "Golden Gate Bridge",
        37.8199,
        -122.4783,
        "US",
        "California",
        "San Francisco",
    ),
];

#[test]
fn names_well_known_places() {
    let g = Geocoder::embedded();
    let mut wrong = Vec::new();
    for &(what, lat, lon, cc, region, locality) in LANDMARKS {
        let got = g.lookup(lat, lon).map(|p| {
            (
                p.country_code,
                p.region.map_or("", |r| r.en),
                p.locality.map_or("", |l| l.en),
            )
        });
        if got != Some((cc, region, locality)) {
            wrong.push(format!("{what}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn names_in_traditional_chinese() {
    let g = Geocoder::embedded();
    // Taipei 101: Taiwan, Taipei City (with the official Tai), Xinyi
    // District.
    let p = g.lookup(25.0340, 121.5645).unwrap();
    assert_eq!(p.country.zh_hant, Some("\u{81fa}\u{7063}"));
    assert_eq!(p.region.unwrap().zh_hant, Some("\u{81fa}\u{5317}\u{5e02}"));
    assert_eq!(
        p.locality.unwrap().zh_hant,
        Some("\u{4fe1}\u{7fa9}\u{5340}")
    );
    // Kiyomizu-dera: Japan, Kyoto Prefecture, Kyoto City.
    let p = g.lookup(34.9949, 135.7850).unwrap();
    assert_eq!(p.country.zh_hant, Some("\u{65e5}\u{672c}"));
    assert_eq!(p.region.unwrap().zh_hant, Some("\u{4eac}\u{90fd}\u{5e9c}"));
    assert_eq!(
        p.locality.unwrap().zh_hant,
        Some("\u{4eac}\u{90fd}\u{5e02}")
    );
    // Haeundae: South Korea, Busan (converted from Simplified Chinese).
    let p = g.lookup(35.1587, 129.1604).unwrap();
    assert_eq!(p.country.zh_hant, Some("\u{5357}\u{97d3}"));
    assert_eq!(
        p.region.unwrap().zh_hant,
        Some("\u{91dc}\u{5c71}\u{5ee3}\u{57df}\u{5e02}")
    );
    // Big Ben: London.
    let p = g.lookup(51.5007, -0.1246).unwrap();
    assert_eq!(p.locality.unwrap().zh_hant, Some("\u{502b}\u{6566}"));
}

#[test]
fn the_sea_near_a_coast_and_far_from_it() {
    let g = Geocoder::embedded();
    // 4 km off Tamsui: its district.
    let p = g.lookup(25.2000, 121.3800).unwrap();
    assert_eq!(p.locality.unwrap().en, "Danshui District");
    // 100 km east of Taiwan, and the middle of the Pacific: nothing.
    assert_eq!(g.lookup(23.5, 122.5), None);
    assert_eq!(g.lookup(30.0, -140.0), None);
}

#[test]
fn every_lookup_is_quick_enough_for_a_backfill() {
    // 20,000 positions across Taiwan and Japan.
    let g = Geocoder::embedded();
    let start = std::time::Instant::now();
    let mut named = 0;
    for i in 0..20_000 {
        let f = f64::from(i) / 20_000.0;
        let (lat, lon) = if i % 2 == 0 {
            (22.0 + 3.3 * f, 120.0 + 2.0 * ((f * 97.0) % 1.0))
        } else {
            (31.0 + 10.0 * f, 130.0 + 12.0 * ((f * 89.0) % 1.0))
        };
        named += usize::from(g.lookup(lat, lon).is_some());
    }
    assert!(named > 5_000, "{named}");
    // Typically well under a second, also in a debug build.
    assert!(start.elapsed() < std::time::Duration::from_secs(20));
}
