//! The album site against the real server: a synthetic library synced from
//! the fake iCloud (so originals and Apple's renditions are really on
//! disk), then every list, item, file and archive route, and that nobody
//! reaches another account's photos through any of them.

mod common;

use std::collections::{HashMap, HashSet};

use common::*;
use icv_testkit::library::{self, Kind, Synthetic};
use icv_testkit::{AppleAccount, Fake};
use reqwest::Method;
use serde_json::{Value, json};

const PW: &str = "apple password 1";

struct Lib {
    fake: Fake,
    synthetic: Synthetic,
    t: TestServer,
    root: Client,
    ann: Client,
    bob: Client,
    /// Ann's account and Bob's.
    a: String,
    b: String,
}

/// Ann and Bob each link an Apple ID of the fake (the same synthetic
/// library, so their accounts hold the same pictures as separate items)
/// and sync it.
async fn library_of(n: usize, f: impl FnOnce(&mut icv_server::ServerOptions)) -> Lib {
    let fake = Fake::start();
    let synthetic = library::populate(&fake, 0, n);
    fake.add_apple_account(AppleAccount::new("ann@example.invalid", PW));
    fake.add_apple_account(AppleAccount::new("bobby@example.invalid", PW));
    let t = TestServer::with_fake_media(&fake, media_without_tools(), f).await;
    let root = t.setup().await;
    let (ann, _) = t.user(&root, "ann", "user").await;
    let (bob, _) = t.user(&root, "bob", "user").await;
    let a = link_account(
        &t,
        &fake,
        &ann,
        "ann@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    let b = link_account(
        &t,
        &fake,
        &bob,
        "bobby@example.invalid",
        PW,
        json!({"firstRun": "none"}),
    )
    .await;
    for (c, acc) in [(&ann, &a), (&bob, &b)] {
        sync_now(c, acc).await;
        settled(c, acc, "ok").await;
    }
    Lib {
        fake,
        synthetic,
        t,
        root,
        ann,
        bob,
        a,
        b,
    }
}

/// Every item of a list, walking forward.
async fn walk(c: &Client, query: &str, limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let path = match &after {
            Some(a) => format!("/api/v1/library/assets?{query}&limit={limit}&after={a}"),
            None => format!("/api/v1/library/assets?{query}&limit={limit}"),
        };
        let r = c.get(&path).await;
        assert_eq!(r.status, 200, "{path}: {}", r.text);
        let items = r.body["items"].as_array().unwrap().clone();
        out.extend(items);
        match r.body["next"].as_str() {
            Some(n) => after = Some(n.to_owned()),
            None => break,
        }
    }
    out
}

fn ids(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Item ids of an account by the original's file name.
async fn by_name(c: &Client, account: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for item in walk(c, &format!("accounts={account}"), 200).await {
        let id = item["id"].as_str().unwrap();
        let d = c.get(&format!("/api/v1/assets/{id}")).await;
        out.insert(
            d.body["master"]["filename"].as_str().unwrap().to_owned(),
            id.to_owned(),
        );
    }
    out
}

fn name_of(kind: Kind, n: usize) -> String {
    match kind {
        Kind::Jpeg | Kind::Screenshot => format!("IMG_{n:04}.JPG"),
        Kind::Heic | Kind::LivePhoto => format!("IMG_{n:04}.HEIC"),
        Kind::Video => format!("IMG_{n:04}.MP4"),
    }
}

#[tokio::test]
async fn lists_page_both_ways_and_agree_with_their_groups() {
    let l = library_of(48, |_| {}).await;
    let visible: Vec<_> = l.synthetic.items.iter().filter(|i| !i.hidden).collect();
    // The whole timeline of Ann's account, newest first, hidden items
    // left out.
    let q = format!("accounts={}", l.a);
    let all = walk(&l.ann, &q, 7).await;
    assert_eq!(all.len(), visible.len());
    let days: Vec<&str> = all
        .iter()
        .map(|i| i["localTime"].as_str().unwrap())
        .collect();
    let mut sorted = days.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(days, sorted, "newest first");
    // Every summary is complete, and its thumbnail URL has no query (the
    // website adds `?w=`).
    for i in &all {
        assert_eq!(i["accountId"], l.a.as_str());
        assert_eq!(i["area"], "library");
        assert_eq!(i["inIcloud"], true);
        assert!(i["width"].as_i64().unwrap() > 0);
        assert!(i["color"].as_str().unwrap().starts_with('#'));
        let thumb = i["thumb"]["url"].as_str().unwrap();
        assert!(!thumb.contains('?'), "{thumb}");
        assert!(i.get("trashedAt").is_none());
    }
    // Backwards from the end gives the same list.
    let mut back = Vec::new();
    let mut before = format!("{}.{}", i64::MIN, i64::MIN);
    loop {
        let r = l
            .ann
            .get(&format!(
                "/api/v1/library/assets?{q}&limit=5&before={before}"
            ))
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        let mut chunk = ids(r.body["items"].as_array().unwrap());
        chunk.extend(back);
        back = chunk;
        match r.body["prev"].as_str() {
            Some(p) => before = p.to_owned(),
            None => break,
        }
    }
    assert_eq!(back, ids(&all));
    // Day groups: counts add up, each start pages from the group's first
    // item; month groups too.
    for gran in ["day", "month"] {
        let r = l
            .ann
            .get(&format!("/api/v1/library/buckets?{q}&granularity={gran}"))
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        assert_eq!(r.body["granularity"], gran);
        assert_eq!(r.body["total"], all.len());
        let mut index = 0;
        for b in r.body["buckets"].as_array().unwrap() {
            let p = l
                .ann
                .get(&format!(
                    "/api/v1/library/assets?{q}&limit=1&after={}",
                    b["start"].as_str().unwrap()
                ))
                .await;
            assert_eq!(p.body["items"][0]["id"], all[index]["id"]);
            index += usize::try_from(b["count"].as_u64().unwrap()).unwrap();
        }
        assert_eq!(index, all.len());
    }
    // Around an item: its exact place in the list.
    for i in [0, 1, 17, all.len() - 1] {
        let id = all[i]["id"].as_str().unwrap();
        let r = l
            .ann
            .get(&format!("/api/v1/library/assets?{q}&limit=5&around={id}"))
            .await;
        assert_eq!(r.status, 200, "{}", r.text);
        let off = usize::try_from(r.body["offset"].as_u64().unwrap()).unwrap();
        let got = ids(r.body["items"].as_array().unwrap());
        assert_eq!(got, ids(&all[off..off + got.len()]));
        assert!(got.contains(&id.to_owned()));
        assert_eq!(r.body["prev"].is_null(), off == 0);
        assert_eq!(r.body["next"].is_null(), off + got.len() == all.len());
    }
    // An item of another account is not in the list.
    let bobs = walk(&l.bob, &format!("accounts={}", l.b), 50).await;
    let r = l
        .ann
        .get(&format!(
            "/api/v1/library/assets?{q}&around={}",
            bobs[0]["id"].as_str().unwrap()
        ))
        .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // Filters.
    let videos = walk(&l.ann, &format!("{q}&kind=video"), 50).await;
    assert_eq!(
        videos.len(),
        visible.iter().filter(|i| i.kind == Kind::Video).count()
    );
    assert!(videos.iter().all(|v| v["kind"] == "video"));
    let favs = walk(&l.ann, &format!("{q}&favorite=true"), 50).await;
    assert_eq!(favs.len(), visible.iter().filter(|i| i.favorite).count());
    let live = walk(&l.ann, &format!("{q}&flag=live"), 50).await;
    assert_eq!(
        live.len(),
        visible.iter().filter(|i| i.kind == Kind::LivePhoto).count()
    );
    assert!(
        live.iter()
            .all(|v| v["flags"].as_array().unwrap().contains(&json!("live")))
    );
    let located = walk(&l.ann, &format!("{q}&hasLocation=true"), 50).await;
    assert_eq!(
        located.len(),
        visible.iter().filter(|i| i.location.is_some()).count()
    );
    let in_range = walk(&l.ann, &format!("{q}&from=2024-05-20&until=2024-05-27"), 50).await;
    assert!(!in_range.is_empty() && in_range.len() < all.len());
    assert!(in_range.iter().all(|i| {
        let d = i["day"].as_str().unwrap();
        ("2024-05-20".."2024-05-27").contains(&d)
    }));
    // Search: words, media types and their counts.
    let found = walk(&l.ann, &format!("{q}&q=harb"), 50).await;
    assert_eq!(
        found.len(),
        visible.iter().filter(|i| i.title.is_some()).count()
    );
    let trips = walk(&l.ann, &format!("{q}&q=holi%20trip1"), 50).await;
    assert_eq!(
        trips.len(),
        visible
            .iter()
            .filter(|i| i.keywords.contains(&"trip1".to_owned()))
            .count()
    );
    let f = l
        .ann
        .get(&format!("/api/v1/library/facets?{q}&media=video"))
        .await;
    assert_eq!(f.body["total"], all.len());
    assert_eq!(f.body["media"]["video"], videos.len());
    assert_eq!(
        f.body["media"]["photo"],
        all.len() - videos.len(),
        "{}",
        f.text
    );
    // Wrong parameters.
    for bad in [
        "area=everything",
        "order=random",
        "kind=gif",
        "from=2024-13-01",
        "media=x",
    ] {
        let r = l.ann.get(&format!("/api/v1/library/assets?{bad}")).await;
        assert_eq!((r.status, r.code()), (422, "validation.failed"), "{bad}");
    }
    // Counts: the smart albums equal their lists.
    let c = l.ann.get(&format!("/api/v1/library/counts?{q}")).await;
    assert_eq!(c.body["library"], all.len());
    assert!(c.body["hidden"].is_null());
    assert_eq!(c.body["smart"]["videos"], videos.len());
    assert_eq!(c.body["smart"]["favorites"], favs.len());
    assert_eq!(c.body["smart"]["live_photos"], live.len());
    drop(l.fake);
}

#[tokio::test]
async fn albums_search_and_the_item_detail() {
    let l = library_of(40, |_| {}).await;
    let names = by_name(&l.ann, &l.a).await;
    // The album list: Ann's albums only, with counts and covers.
    let r = l.ann.get("/api/v1/albums").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let albums = r.body["albums"].as_array().unwrap();
    assert_eq!(albums.len(), l.synthetic.albums.len());
    for a in albums {
        assert_eq!(a["accountId"], l.a.as_str());
        let (_, name, members) = l
            .synthetic
            .albums
            .iter()
            .find(|(_, n, _)| a["name"] == n.as_str())
            .unwrap();
        assert_eq!(a["count"], members.len(), "{name}");
        assert_eq!(a["kind"], "album");
        assert!(a["covers"][0]["thumb"]["url"].as_str().is_some());
        assert!(a["firstDay"].as_str().unwrap() <= a["lastDay"].as_str().unwrap());
        // Its items in its own order, one group.
        let id = a["id"].as_str().unwrap();
        let items = walk(&l.ann, &format!("album={id}"), 4).await;
        assert_eq!(items.len(), members.len());
        let b = l
            .ann
            .get(&format!(
                "/api/v1/library/buckets?album={id}&granularity=none"
            ))
            .await;
        assert_eq!(b.body["buckets"].as_array().unwrap().len(), 1);
        assert_eq!(b.body["total"], members.len());
        // Bob does not see it.
        let r = l.bob.get(&format!("/api/v1/albums/{id}")).await;
        assert_eq!((r.status, r.code()), (404, "not_found"));
        let r = l
            .bob
            .get(&format!("/api/v1/library/assets?album={id}"))
            .await;
        assert_eq!((r.status, r.code()), (404, "not_found"));
    }
    // An album deleted in iCloud keeps what the vault kept of it.
    let (record, name, members) = l.synthetic.albums[0].clone();
    let refs: Vec<&str> = members.iter().map(String::as_str).collect();
    for m in &refs {
        l.fake.expunge(m);
    }
    l.fake.delete_album(&record, &refs);
    sync_now(&l.ann, &l.a).await;
    settled(&l.ann, &l.a, "ok").await;
    let r = l.ann.get("/api/v1/albums").await;
    let kept = r.body["albums"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == name.as_str())
        .expect("the album deleted in iCloud is still listed")
        .clone();
    assert_eq!(kept["count"], members.len());
    let id = kept["id"].as_str().unwrap();
    assert_eq!(l.ann.get(&format!("/api/v1/albums/{id}")).await.status, 200);
    let items = walk(&l.ann, &format!("album={id}"), 10).await;
    assert_eq!(items.len(), members.len());
    assert!(items.iter().all(|i| i["inIcloud"] == false));
    // Suggestions come from Ann's own library.
    let s = l.ann.get("/api/v1/search/suggestions?q=summ").await;
    assert_eq!(s.status, 200, "{}", s.text);
    let s = l.ann.get("/api/v1/search/suggestions?q=fam").await;
    assert_eq!(s.body["albums"][0]["name"], "Family");
    assert_eq!(s.body["albums"][0]["accountId"], l.a.as_str());
    let s = l.ann.get("/api/v1/search/suggestions?q=tri").await;
    let kw: Vec<&str> = s.body["keywords"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["text"].as_str().unwrap())
        .collect();
    assert!(kw.contains(&"trip0") && !kw.contains(&"holiday"), "{kw:?}");
    let s = l.ann.get("/api/v1/search/options").await;
    assert_eq!(s.status, 200);
    // The detail of a JPEG photo.
    let jpeg = &names[&name_of(Kind::Jpeg, 8)];
    let d = l.ann.get(&format!("/api/v1/assets/{jpeg}")).await;
    assert_eq!(d.status, 200, "{}", d.text);
    assert_eq!(d.header("cache-control"), Some("private, no-cache"));
    let etag = d.header("etag").unwrap().to_owned();
    let again = l
        .ann
        .raw(
            l.ann
                .request(Method::GET, &format!("/api/v1/assets/{jpeg}"))
                .header("if-none-match", &etag),
        )
        .await;
    assert_eq!(again.status, 304);
    let b = &d.body;
    assert_eq!(b["summary"]["id"], jpeg.as_str());
    assert_eq!(b["icloudState"], "present");
    assert_eq!(b["master"]["filename"], "IMG_0008.JPG");
    let original = b["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "original")
        .unwrap();
    assert_eq!(original["state"], "verified");
    assert_eq!(original["name"], "IMG_0008.JPG");
    assert!(original["path"].as_str().unwrap().ends_with("IMG_0008.JPG"));
    assert!(original["url"].as_str().is_some());
    let preview = b["renditions"]["preview"]["url"].as_str().unwrap();
    assert!(preview.contains("?v="));
    assert!(b["renditions"]["video"].is_null());
    let variants: Vec<&str> = b["downloads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["variant"].as_str().unwrap())
        .collect();
    assert_eq!(variants, ["web", "original"]);
    assert_eq!(b["downloads"][0]["name"], "IMG_0008.jpg");
    assert_eq!(b["archive"]["name"], "IMG_0008.zip");
    let in_albums: Vec<&str> = b["albums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(in_albums, ["Family"]);
    // A video's detail: Apple's playable rendition, a poster.
    let video = &names[&name_of(Kind::Video, 3)];
    let d = l.ann.get(&format!("/api/v1/assets/{video}")).await;
    assert_eq!(d.body["renditions"]["video"]["type"], "video/mp4");
    assert!(d.body["renditions"]["preview"].is_null());
    assert!(d.body["renditions"]["poster"]["url"].as_str().is_some());
    // A Live Photo: its moving part.
    let live = &names[&name_of(Kind::LivePhoto, 5)];
    let d = l.ann.get(&format!("/api/v1/assets/{live}")).await;
    assert!(
        d.body["renditions"]["liveVideo"]["url"].as_str().is_some(),
        "{}",
        d.text
    );
    let variants: Vec<&str> = d.body["downloads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["variant"].as_str().unwrap())
        .collect();
    assert!(variants.contains(&"live_video"), "{variants:?}");
    // A HEIC photo without a preview made yet: Apple's thumbnail stands
    // in, never the HEIC.
    let heic = &names[&name_of(Kind::Heic, 7)];
    let d = l.ann.get(&format!("/api/v1/assets/{heic}")).await;
    let url = d.body["renditions"]["preview"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = l.ann.raw(l.ann.request(Method::GET, &url)).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("image/jpeg"));
}

/// Fetches a URL as bytes, with extra headers.
async fn fetch(
    c: &Client,
    path: &str,
    headers: &[(&str, &str)],
) -> (u16, reqwest::header::HeaderMap, Vec<u8>) {
    let mut req = c.request(Method::GET, path);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = req.send().await.unwrap();
    let status = res.status().as_u16();
    let h = res.headers().clone();
    (status, h, res.bytes().await.unwrap().to_vec())
}

#[tokio::test]
async fn files_are_served_with_ranges_validators_and_caching() {
    let l = library_of(12, |_| {}).await;
    let names = by_name(&l.ann, &l.a).await;
    let jpeg = &names[&name_of(Kind::Jpeg, 1)];
    let video = &names[&name_of(Kind::Video, 3)];
    let d = l.ann.get(&format!("/api/v1/assets/{jpeg}")).await;
    let thumb = d.body["summary"]["thumb"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    // The thumbnail: immutable, validators, 304, and no compression
    // whatever the client accepts.
    let (s, h, body) = fetch(
        &l.ann,
        &format!("{thumb}?w=240"),
        &[("accept-encoding", "gzip, br")],
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(h["content-type"], "image/jpeg");
    assert_eq!(h["cache-control"], "private, max-age=31536000, immutable");
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert!(h.get("content-encoding").is_none());
    assert_eq!(h["content-length"], body.len().to_string().as_str());
    assert_eq!(&body[..2], b"\xFF\xD8");
    let etag = h["etag"].to_str().unwrap().to_owned();
    let (s, _, body) = fetch(&l.ann, &thumb, &[("if-none-match", &etag)]).await;
    assert_eq!((s, body.len()), (304, 0));
    let lm = h["last-modified"].to_str().unwrap().to_owned();
    let (s, _, _) = fetch(&l.ann, &thumb, &[("if-modified-since", &lm)]).await;
    assert_eq!(s, 304);
    // A stale version still answers, but is not cached for good.
    let stale = format!("/api/v1/assets/{jpeg}/thumb/0000");
    let (s, h, _) = fetch(&l.ann, &stale, &[]).await;
    assert_eq!(s, 200);
    assert_eq!(h["cache-control"], "private, no-cache");
    // The original as an attachment, the same bytes as in iCloud; cached
    // for good only under the URL that names its version.
    let (s, h, body) = fetch(&l.ann, &format!("/api/v1/assets/{jpeg}/original"), &[]).await;
    assert_eq!(s, 200);
    assert_eq!(
        h["content-disposition"],
        "attachment; filename=\"IMG_0001.JPG\""
    );
    assert_eq!(h["cache-control"], "private, no-cache");
    let original_url = d.body["downloads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["variant"] == "original")
        .unwrap()["url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(original_url.contains("?v="), "{original_url}");
    let (s, h, same) = fetch(&l.ann, &original_url, &[]).await;
    assert_eq!(s, 200);
    assert_eq!(h["cache-control"], "private, max-age=31536000, immutable");
    assert_eq!(same, body);
    let web_url = d.body["downloads"][0]["url"].as_str().unwrap().to_owned();
    let (s, h, _) = fetch(&l.ann, &web_url, &[]).await;
    assert_eq!(s, 200);
    assert_eq!(h["cache-control"], "private, max-age=31536000, immutable");
    let item = &l.synthetic.items[1];
    let fake_item = l.fake.item(&item.asset);
    assert_eq!(body, *l.fake.file(&fake_item.original));
    // The video: ranges for seeking, through any client's encodings.
    let d = l.ann.get(&format!("/api/v1/assets/{video}")).await;
    let url = d.body["renditions"]["video"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let (s, h, full) = fetch(&l.ann, &url, &[]).await;
    assert_eq!(s, 200);
    assert_eq!(h["content-type"], "video/mp4");
    assert_eq!(h["accept-ranges"], "bytes");
    let n = full.len();
    let (s, h, part) = fetch(
        &l.ann,
        &url,
        &[("range", "bytes=100-199"), ("accept-encoding", "gzip, br")],
    )
    .await;
    assert_eq!(s, 206);
    assert_eq!(h["content-range"], format!("bytes 100-199/{n}").as_str());
    assert_eq!(h["content-length"], "100");
    assert!(h.get("content-encoding").is_none());
    assert_eq!(part, full[100..200]);
    let (s, _, tail) = fetch(&l.ann, &url, &[("range", "bytes=-10")]).await;
    assert_eq!((s, tail.as_slice()), (206, &full[n - 10..]));
    let (s, h, _) = fetch(&l.ann, &url, &[("range", &format!("bytes={n}-"))]).await;
    assert_eq!(s, 416);
    assert_eq!(h["content-range"], format!("bytes */{n}").as_str());
    // If-Range with another validator: the whole file.
    let (s, _, body) = fetch(
        &l.ann,
        &url,
        &[("range", "bytes=0-9"), ("if-range", "\"other\"")],
    )
    .await;
    assert_eq!((s, body.len()), (200, n));
    // The web version.
    let (s, h, _) = fetch(&l.ann, &format!("/api/v1/assets/{video}/web"), &[]).await;
    assert_eq!(s, 200);
    assert_eq!(
        h["content-disposition"],
        "attachment; filename=\"IMG_0003.mp4\""
    );
    // JSON answers are still compressed for those who accept it.
    let (s, h, _) = fetch(
        &l.ann,
        &format!("/api/v1/library/assets?accounts={}&limit=100", l.a),
        &[("accept-encoding", "gzip")],
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(h["content-encoding"], "gzip");
}

#[tokio::test]
async fn nobody_reaches_another_accounts_photos() {
    let l = library_of(12, |_| {}).await;
    let names = by_name(&l.bob, &l.b).await;
    let bobs: Vec<String> = names.values().cloned().collect();
    let any = &names[&name_of(Kind::Jpeg, 1)];
    let video = &names[&name_of(Kind::Video, 3)];
    let live = &names[&name_of(Kind::LivePhoto, 5)];
    let d = l.bob.get(&format!("/api/v1/assets/{any}")).await;
    if d.body["summary"]["thumb"].is_null() {
        let runs = l.bob.get(&format!("/api/v1/accounts/{}/runs", l.b)).await;
        let fails = l
            .bob
            .get(&format!("/api/v1/accounts/{}/failures", l.b))
            .await;
        let acc = l.bob.get(&format!("/api/v1/accounts/{}", l.b)).await;
        panic!(
            "no thumbnail\nRUNS {}\nFAILURES {}\nACCOUNT {}",
            runs.text, fails.text, acc.text
        );
    }
    let thumb = d.body["summary"]["thumb"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let preview = d.body["renditions"]["preview"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = d.body["files"][0]["url"].as_str().unwrap().to_owned();
    let vd = l.bob.get(&format!("/api/v1/assets/{video}")).await;
    let video_url = vd.body["renditions"]["video"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let poster = vd.body["renditions"]["poster"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let ld = l.bob.get(&format!("/api/v1/assets/{live}")).await;
    let live_url = ld.body["renditions"]["liveVideo"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    // Every way in answers 404 to Ann, as for an item that does not exist.
    let urls = [
        format!("/api/v1/assets/{any}"),
        thumb.clone(),
        preview,
        file,
        video_url,
        poster,
        live_url,
        format!("/api/v1/assets/{any}/web"),
        format!("/api/v1/assets/{any}/original"),
        format!("/api/v1/assets/{any}/archive"),
        format!("/api/v1/library/assets?around={any}"),
    ];
    for u in &urls {
        let r = l.ann.get(u).await;
        assert_eq!((r.status, r.code()), (404, "not_found"), "{u}");
        let r = l.ann.get(&u.replace(any.as_str(), "99999999")).await;
        assert_eq!(
            (r.status, r.code()),
            (404, "not_found"),
            "{u} (no such item)"
        );
    }
    // Unnarrowed, Ann's lists, searches and counts hold her account only
    // (both accounts have the same pictures).
    let mine = walk(&l.ann, "", 100).await;
    let ann_count = walk(&l.ann, &format!("accounts={}", l.a), 100).await.len();
    assert_eq!(mine.len(), ann_count);
    assert!(mine.iter().all(|i| i["accountId"] == l.a.as_str()));
    let found = walk(&l.ann, "q=harb", 100).await;
    assert!(!found.is_empty());
    assert!(found.iter().all(|i| i["accountId"] == l.a.as_str()));
    let c = l.ann.get("/api/v1/library/counts").await;
    assert_eq!(c.body["library"], ann_count);
    let b = l.ann.get("/api/v1/library/buckets?granularity=none").await;
    assert_eq!(b.body["total"], ann_count);
    let s = l.ann.get("/api/v1/search/suggestions?q=fam").await;
    assert_eq!(s.body["albums"].as_array().unwrap().len(), 1);
    assert_eq!(s.body["albums"][0]["accountId"], l.a.as_str());
    // Lists naming Bob's account list nothing for Ann; counts and
    // suggestions say nothing of it.
    let r = l
        .ann
        .get(&format!("/api/v1/library/assets?accounts={}", l.b))
        .await;
    assert_eq!(r.body["items"], json!([]));
    let r = l
        .ann
        .get(&format!("/api/v1/library/counts?accounts={}", l.b))
        .await;
    assert_eq!(r.body["library"], 0);
    let r = l
        .ann
        .get(&format!(
            "/api/v1/search/suggestions?q=fam&accounts={}",
            l.b
        ))
        .await;
    assert_eq!(r.body["albums"], json!([]));
    let r = l.ann.get(&format!("/api/v1/albums?accounts={}", l.b)).await;
    assert_eq!(r.body["albums"], json!([]));
    // Changing, estimating, archiving: 404, nothing changes.
    for path in [
        "/api/v1/library/remove",
        "/api/v1/library/restore",
        "/api/v1/library/purge",
        "/api/v1/library/downloads/estimate",
        "/api/v1/library/downloads",
    ] {
        let r = l.ann.post(path, json!({"ids": [any]})).await;
        assert_eq!((r.status, r.code()), (404, "not_found"), "{path}");
    }
    let r = l
        .ann
        .post("/api/v1/library/empty-trash", json!({"accounts": [l.b]}))
        .await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    assert_eq!(
        walk(&l.bob, &format!("accounts={}", l.b), 50).await.len(),
        bobs.len()
    );
    // A ticket is its owner's alone.
    let r = l
        .bob
        .post("/api/v1/library/downloads", json!({"ids": bobs}))
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let ticket = r.body["url"].as_str().unwrap().to_owned();
    assert_eq!(l.ann.get(&ticket).await.status, 404);
    assert_eq!(l.root.get(&ticket).await.status, 404);
    let (s, h, _) = fetch(&l.bob, &ticket, &[]).await;
    assert_eq!(s, 200);
    assert_eq!(h["content-type"], "application/zip");
    // Signed out: nothing at all.
    let nobody = l.t.client();
    let r = nobody.get(&thumb).await;
    assert_eq!((r.status, r.code()), (401, "auth.unauthenticated"));
    // The super administrator sees no one else's photos either: every way
    // in answers as to Ann, and the lists are empty...
    for u in &urls {
        let r = l.root.get(u).await;
        assert_eq!((r.status, r.code()), (404, "not_found"), "{u}");
    }
    assert!(walk(&l.root, "", 100).await.is_empty());
    assert_eq!(
        l.root.get("/api/v1/library/counts").await.body["library"],
        0
    );
    // ...until signed in as Bob, and no longer once back.
    let bob_id = my_id(&l.bob).await;
    let r = l
        .root
        .post_empty(&format!("/api/v1/users/{bob_id}/impersonate"))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        l.root.get(&format!("/api/v1/assets/{any}")).await.status,
        200
    );
    assert_eq!(l.root.get(&thumb).await.status, 200);
    let r = l.root.delete("/api/v1/session/impersonation").await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        l.root.get(&format!("/api/v1/assets/{any}")).await.status,
        404
    );
    // Once Bob makes Ann a viewer, she sees his photos but cannot remove
    // them.
    let ann_id = my_id(&l.ann).await;
    let r = l
        .bob
        .put(
            &format!("/api/v1/accounts/{}/viewers/{ann_id}", l.b),
            json!({}),
        )
        .await;
    assert!(r.status < 300, "{}", r.text);
    assert_eq!(l.ann.get(&thumb).await.status, 200);
    let r = l
        .ann
        .post("/api/v1/library/remove", json!({"ids": [any]}))
        .await;
    assert_eq!((r.status, r.code()), (403, "library.remove_forbidden"));
    assert_eq!(
        r.body["message"],
        "Only the account's owner can remove its photos from the vault."
    );
    // The super administrator, made a viewer too, no more than her.
    let root_id = my_id(&l.root).await;
    let r = l
        .bob
        .put(
            &format!("/api/v1/accounts/{}/viewers/{root_id}", l.b),
            json!({}),
        )
        .await;
    assert!(r.status < 300, "{}", r.text);
    assert_eq!(l.root.get(&thumb).await.status, 200);
    let r = l
        .root
        .post("/api/v1/library/remove", json!({"ids": [any]}))
        .await;
    assert_eq!((r.status, r.code()), (403, "library.remove_forbidden"));
}

#[tokio::test]
async fn api_tokens_follow_their_scopes_and_never_see_hidden_photos() {
    use icv_catalog::{AccountId, Actor, NewApiToken, TokenScope, UserId};
    let l = library_of(20, |_| {}).await;
    let root_id: i64 = my_id(&l.root).await.parse().unwrap();
    // Ann and Bob share their accounts with the super administrator, who
    // makes the tokens (only for what they see, like anyone).
    for (c, acc) in [(&l.ann, &l.a), (&l.bob, &l.b)] {
        let r = c
            .put(
                &format!("/api/v1/accounts/{acc}/viewers/{root_id}"),
                json!({}),
            )
            .await;
        assert!(r.status < 300, "{}", r.text);
    }
    let names = by_name(&l.ann, &l.a).await;
    let any = &names[&name_of(Kind::Jpeg, 1)];
    let make = |scopes: &'static [TokenScope], account: &str| {
        let (token, hash, hint) = icv_server::auth::new_api_token();
        l.t.catalog
            .writer()
            .unwrap()
            .create_api_token(
                &Actor::user(UserId::new(root_id)),
                &NewApiToken {
                    name: "tagger",
                    token_hash: &hash,
                    hint: Some(&hint),
                    scopes,
                    accounts: &[AccountId::new(account.parse().unwrap())],
                    namespace: None,
                    expires_at: None,
                },
                0,
            )
            .unwrap();
        token
    };
    let reader = make(&[TokenScope::CatalogRead], &l.a);
    let files = make(&[TokenScope::CatalogRead, TokenScope::FilesRead], &l.a);
    let other = make(&[TokenScope::CatalogRead, TokenScope::FilesRead], &l.b);
    let get = |token: &str, path: &str| {
        let c = l.t.client();
        let token = token.to_owned();
        let path = path.to_owned();
        async move {
            let r = c
                .raw(c.request(Method::GET, &path).bearer_auth(token))
                .await;
            (r.status, r.code().to_owned())
        }
    };
    assert_eq!(get(&reader, &format!("/api/v1/assets/{any}")).await.0, 200);
    assert_eq!(
        get(&reader, &format!("/api/v1/assets/{any}/original")).await,
        (403, "auth.forbidden".to_owned())
    );
    assert_eq!(
        get(&files, &format!("/api/v1/assets/{any}/original"))
            .await
            .0,
        200
    );
    assert_eq!(
        get(&other, &format!("/api/v1/assets/{any}")).await,
        (404, "not_found".to_owned())
    );
    assert_eq!(
        get(&files, "/api/v1/library/assets?area=hidden").await,
        (403, "auth.reauth_required".to_owned())
    );
    // Hidden items do not show to tokens, also by id.
    let hidden = l.synthetic.items.iter().position(|i| i.hidden).unwrap();
    let elevated = l.t.client();
    elevated.sign_in("ann", PASSWORD).await;
    let r = elevated
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let hidden_items = walk(&elevated, "area=hidden", 50).await;
    assert_eq!(
        hidden_items.len(),
        l.synthetic.items.iter().filter(|i| i.hidden).count()
    );
    assert!(hidden < l.synthetic.items.len());
    let hid = hidden_items[0]["id"].as_str().unwrap();
    assert_eq!(
        get(&files, &format!("/api/v1/assets/{hid}")).await,
        (404, "not_found".to_owned())
    );
    // Tokens cannot change the vault.
    let c = l.t.client();
    let r = c
        .raw(
            c.request(Method::POST, "/api/v1/library/remove")
                .bearer_auth(files.as_str())
                .json(&json!({"ids": [any]})),
        )
        .await;
    assert_eq!((r.status, r.code()), (403, "auth.token_not_accepted"));
}

#[tokio::test]
async fn the_hidden_photos_open_only_with_the_password_confirmed() {
    let l = library_of(40, |_| {}).await;
    let hidden: Vec<_> = l.synthetic.items.iter().filter(|i| i.hidden).collect();
    assert!(!hidden.is_empty());
    let r = l.ann.get("/api/v1/library/assets?area=hidden").await;
    assert_eq!((r.status, r.code()), (403, "auth.reauth_required"));
    assert_eq!(r.body["message"], "Enter your password again to continue.");
    let r = l.ann.get("/api/v1/library/buckets?area=hidden").await;
    assert_eq!((r.status, r.code()), (403, "auth.reauth_required"));
    let c = l.ann.get("/api/v1/library/counts").await;
    assert!(c.body["hidden"].is_null());
    // Elevated: listed, opened, counted.
    let r = l
        .ann
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let items = walk(&l.ann, &format!("area=hidden&accounts={}", l.a), 3).await;
    assert_eq!(items.len(), hidden.len());
    let id = items[0]["id"].as_str().unwrap().to_owned();
    let d = l.ann.get(&format!("/api/v1/assets/{id}")).await;
    assert_eq!(d.status, 200);
    assert_eq!(d.body["summary"]["area"], "hidden");
    let thumb = d.body["summary"]["thumb"]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(l.ann.get(&thumb).await.status, 200);
    let c = l
        .ann
        .get(&format!("/api/v1/library/counts?accounts={}", l.a))
        .await;
    assert_eq!(c.body["hidden"], hidden.len());
    // Hidden items never show in the library, albums or search.
    let all = walk(&l.ann, &format!("accounts={}", l.a), 100).await;
    assert!(!ids(&all).contains(&id));
    // Another browser of the same user: not elevated.
    let other = l.t.client();
    other.sign_in("ann", PASSWORD).await;
    assert_eq!(other.get(&format!("/api/v1/assets/{id}")).await.status, 404);
    assert_eq!(other.get(&thumb).await.status, 404);
    // Bob, also elevated, does not see Ann's.
    l.bob
        .post("/api/v1/session/elevate", json!({"password": PASSWORD}))
        .await;
    assert_eq!(l.bob.get(&format!("/api/v1/assets/{id}")).await.status, 404);
    let bob_hidden = walk(&l.bob, "area=hidden", 50).await;
    assert!(bob_hidden.iter().all(|i| i["accountId"] == l.b.as_str()));
}

#[tokio::test]
async fn archives_hold_the_files_and_stop_when_the_client_goes() {
    // A large original, so the archive is still being written when the
    // client goes away.
    let l = library_of(12, |o| {
        o.archives = 2;
        o.archives_per_caller = 1;
    })
    .await;
    let names = by_name(&l.ann, &l.a).await;
    let live = &names[&name_of(Kind::LivePhoto, 5)];
    // One item's archive: every backup file.
    let (s, h, zip) = fetch(&l.ann, &format!("/api/v1/assets/{live}/archive"), &[]).await;
    assert_eq!(s, 200);
    assert_eq!(h["cache-control"], "private, no-store");
    assert_eq!(
        h["content-disposition"],
        "attachment; filename=\"IMG_0005.zip\""
    );
    let entries = icv_server::zip::read_archive(&zip).unwrap();
    let mut entry_names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    entry_names.sort_unstable();
    assert_eq!(entry_names, ["IMG_0005.HEIC", "IMG_0005.MOV"]);
    let item = l.fake.item(&l.synthetic.items[5].asset);
    let original = entries.iter().find(|(n, _)| n.ends_with(".HEIC")).unwrap();
    assert_eq!(original.1, *l.fake.file(&item.original));
    // Several items: estimate, ticket, the originals with unique names.
    let all_ids: Vec<String> = names.values().cloned().collect();
    let e = l
        .ann
        .post(
            "/api/v1/library/downloads/estimate",
            json!({"ids": all_ids}),
        )
        .await;
    assert_eq!(e.status, 200, "{}", e.text);
    assert_eq!(e.body["count"], all_ids.len());
    assert!(e.body["original"].as_i64().unwrap() > 0);
    assert!(e.body["web"].as_i64().unwrap() > 0);
    assert!(e.body["liveVideos"].as_i64().unwrap() > 0);
    let r = l
        .ann
        .post(
            "/api/v1/library/downloads",
            json!({"ids": all_ids, "variant": "original", "liveVideos": false}),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert!(
        r.body["filename"]
            .as_str()
            .unwrap()
            .starts_with("Vault for iCloud ")
    );
    let (s, _, zip) = fetch(&l.ann, r.body["url"].as_str().unwrap(), &[]).await;
    assert_eq!(s, 200);
    let entries = icv_server::zip::read_archive(&zip).unwrap();
    assert_eq!(entries.len(), all_ids.len());
    let unique: HashSet<String> = entries.iter().map(|(n, _)| n.to_lowercase()).collect();
    assert_eq!(unique.len(), entries.len());
    assert!(!entries.iter().any(|(n, _)| n.ends_with(".MOV")));
    // The web versions, with the Live Photo videos.
    let r = l
        .ann
        .post(
            "/api/v1/library/downloads",
            json!({"ids": all_ids, "variant": "web"}),
        )
        .await;
    let (_, _, zip) = fetch(&l.ann, r.body["url"].as_str().unwrap(), &[]).await;
    let entries = icv_server::zip::read_archive(&zip).unwrap();
    assert!(entries.iter().any(|(n, _)| n.ends_with(".mp4")));
    assert!(entries.iter().all(|(n, _)| !n.ends_with(".HEIC")));
    // Limits.
    let too_many: Vec<String> = (1..=5001).map(|n| n.to_string()).collect();
    let r = l
        .ann
        .post("/api/v1/library/downloads", json!({"ids": too_many}))
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));
    let r = l
        .ann
        .post("/api/v1/library/downloads", json!({"ids": []}))
        .await;
    assert_eq!((r.status, r.code()), (422, "validation.failed"));

    // A big item; its archive is abandoned half-way.
    let mut big = icv_testkit::NewItem::photo(900);
    big.size = 48 * 1024 * 1024;
    big.filename = "BIG_0900.HEIC".into();
    l.fake.add(900, big);
    sync_now(&l.ann, &l.a).await;
    settled(&l.ann, &l.a, "ok").await;
    let names = by_name(&l.ann, &l.a).await;
    let big = &names["BIG_0900.HEIC"];
    let state = l.t.server().state().clone();
    let res = l
        .ann
        .request(Method::GET, &format!("/api/v1/assets/{big}/archive"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let mut stream = res.bytes_stream();
    use futures_util::StreamExt;
    let first = stream.next().await.unwrap().unwrap();
    assert!(!first.is_empty());
    assert_eq!(state.archives_running(), 1);
    // A second archive of the same user waits its turn.
    let r = l.ann.get(&format!("/api/v1/assets/{big}/archive")).await;
    assert_eq!((r.status, r.code()), (429, "rate_limited"));
    drop(stream);
    assert!(
        eventually(PATIENCE, || {
            let s = state.clone();
            async move { s.archives_running() == 0 }
        })
        .await,
        "the writer stops when the client goes"
    );
    let (s, _, _) = fetch(
        &l.ann,
        &format!(
            "/api/v1/assets/{jpeg}/archive",
            jpeg = names[&name_of(Kind::Jpeg, 1)]
        ),
        &[],
    )
    .await;
    assert_eq!(s, 200);
}

#[tokio::test]
async fn files_are_never_read_through_links_or_from_outside_their_folder() {
    let l = library_of(6, |_| {}).await;
    let names = by_name(&l.ann, &l.a).await;
    let jpeg = &names[&name_of(Kind::Jpeg, 1)];
    let d = l.ann.get(&format!("/api/v1/assets/{jpeg}")).await;
    let path = d.body["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "original")
        .unwrap()["path"]
        .as_str()
        .unwrap()
        .to_owned();
    let folder = l.t.photos().join("ann").join("photos");
    let file = folder.join(&path);
    assert!(file.exists());
    // Replaced by a link to a file outside the backup folder.
    let secret = l.t.dir.path().join("secret.txt");
    std::fs::write(&secret, b"not a photo").unwrap();
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&secret, &file).unwrap();
    let r = l.ann.get(&format!("/api/v1/assets/{jpeg}/original")).await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    // A folder on the way replaced by a link (the real file is still
    // there, under the folder the link leads to).
    std::fs::remove_file(&file).unwrap();
    std::fs::copy(&secret, &file).unwrap();
    let dir = file.parent().unwrap().to_path_buf();
    let moved = l.t.dir.path().join("moved");
    std::fs::rename(&dir, &moved).unwrap();
    assert!(moved.join(file.file_name().unwrap()).exists());
    std::os::unix::fs::symlink(&moved, &dir).unwrap();
    assert!(file.exists(), "readable through the link");
    let r = l.ann.get(&format!("/api/v1/assets/{jpeg}/original")).await;
    assert_eq!((r.status, r.code()), (404, "not_found"));
    assert!(!r.text.contains("not a photo"));
    // Paths from the request never reach the disk.
    for bad in [
        format!("/api/v1/assets/{jpeg}/files/..%2F..%2Fetc%2Fpasswd"),
        format!("/api/v1/assets/{jpeg}/files/1;rm"),
        "/api/v1/assets/..%2F..%2Fetc/original".to_owned(),
    ] {
        let r = l.ann.get(&bad).await;
        assert!(r.status == 404, "{bad}: {}", r.status);
        assert!(!r.text.contains("not a photo"));
    }
    // A thumbnail's version is only a label: whatever it says, the
    // thumbnail recorded for the item is what is served.
    let (s, h, body) = fetch(
        &l.ann,
        &format!("/api/v1/assets/{jpeg}/thumb/..%2F..%2Fsecret.txt"),
        &[],
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(h["content-type"], "image/jpeg");
    assert_eq!(&body[..2], b"\xFF\xD8");
}
