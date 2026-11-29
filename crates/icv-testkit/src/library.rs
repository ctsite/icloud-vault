//! A deterministic synthetic photo library for the fake iCloud
//! ([`crate::Fake`]): JPEG photos that browsers show as they are, HEIC ones
//! that need a preview, videos, Live Photos, screenshots, favourites,
//! hidden items, titles, keywords, locations, albums and the people in
//! some photos (made-up names, one in Chinese). Every file is
//! small and real enough for its use: the JPEGs and Apple's thumbnails
//! decode, the videos are H.264 (made once with ffmpeg's test pattern and
//! kept as fixtures), and each item's copy is made unique (a JPEG comment,
//! an MP4 `free` box) so that no two items share an original. HEIC
//! originals are stand-ins that only carry the right signature.

use crate::icloud::{Fake, NewItem};

/// Three JPEG photos (640×480, 640×480, 480×640).
pub const PHOTOS: [&[u8]; 3] = [
    include_bytes!("../fixtures/p1.jpg"),
    include_bytes!("../fixtures/p2.jpg"),
    include_bytes!("../fixtures/p3.jpg"),
];
/// Their sizes in pixels.
pub const PHOTO_SIZES: [(i64, i64); 3] = [(640, 480), (640, 480), (480, 640)];
/// Apple-style thumbnails of them (JPEG).
pub const THUMBS: [&[u8]; 3] = [
    include_bytes!("../fixtures/t1.jpg"),
    include_bytes!("../fixtures/t2.jpg"),
    include_bytes!("../fixtures/t3.jpg"),
];
pub const THUMB_SIZES: [(i64, i64); 3] = [(320, 240), (320, 240), (240, 320)];
/// Two seconds of H.264 video in MP4 (320×240).
pub const CLIP_MP4: &[u8] = include_bytes!("../fixtures/clip.mp4");
/// A second and a half of H.264 video in QuickTime (a Live Photo's).
pub const LIVE_MOV: &[u8] = include_bytes!("../fixtures/live.mov");

/// A JPEG made unique by a comment segment right after its start marker.
pub fn unique_jpeg(base: &[u8], tag: &str) -> Vec<u8> {
    let text = tag.as_bytes();
    let len = u16::try_from(text.len() + 2).unwrap_or(u16::MAX);
    let mut out = Vec::with_capacity(base.len() + text.len() + 4);
    out.extend_from_slice(&base[..2]);
    out.extend_from_slice(&[0xFF, 0xFE]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&text[..usize::from(len) - 2]);
    out.extend_from_slice(&base[2..]);
    out
}

/// An MP4 or QuickTime file made unique by a `free` box at its end.
pub fn unique_movie(base: &[u8], tag: &str) -> Vec<u8> {
    let text = tag.as_bytes();
    let size = u32::try_from(text.len() + 8).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(base.len() + text.len() + 8);
    out.extend_from_slice(base);
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(b"free");
    out.extend_from_slice(text);
    out
}

/// What an item of the synthetic library is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A JPEG original (browsers show it as it is).
    Jpeg,
    /// A HEIC original: the preview has to be made, Apple's thumbnail
    /// stands in.
    Heic,
    Video,
    LivePhoto,
    Screenshot,
}

/// An item of the synthetic library.
#[derive(Debug, Clone)]
pub struct SyntheticItem {
    /// The asset's record name in the fake.
    pub asset: String,
    pub kind: Kind,
    pub filename: String,
    pub taken_ms: i64,
    pub favorite: bool,
    pub hidden: bool,
    pub title: Option<String>,
    pub keywords: Vec<String>,
    pub location: Option<(f64, f64)>,
}

/// The synthetic library that was added.
#[derive(Debug, Clone, Default)]
pub struct Synthetic {
    pub items: Vec<SyntheticItem>,
    /// Album record names, their names and their items' record names.
    pub albums: Vec<(String, String, Vec<String>)>,
    /// People: their record names, their names (none for one nobody named)
    /// and the record names of the items showing them.
    pub people: Vec<(String, Option<String>, Vec<String>)>,
}

/// The people of the synthetic library: their names (made up; the second
/// is "Chen Meiling" in Chinese), and which items show them (by index).
pub const PEOPLE: [(Option<&str>, usize, usize); 3] = [
    (Some("Alex Example"), 4, 2),
    (Some("\u{9673}\u{7f8e}\u{73b2}"), 5, 3),
    (None, 7, 6),
];

/// The newest capture time of the synthetic library: 2024-06-01 12:00 UTC.
pub const NEWEST_MS: i64 = 1_717_243_200_000;

/// Adds `count` items (record names numbered from `first`) and a few
/// albums to `fake`. The same arguments always give the same library.
pub fn populate(fake: &Fake, first: u64, count: usize) -> Synthetic {
    let mut out = Synthetic::default();
    for i in 0..count {
        let n = first + i as u64;
        let pick = i % 3;
        let kind = match i % 10 {
            3 => Kind::Video,
            5 => Kind::LivePhoto,
            7 => Kind::Heic,
            9 if i % 20 == 9 => Kind::Screenshot,
            _ => Kind::Jpeg,
        };
        // About one item every seven hours, newest first.
        let taken_ms = NEWEST_MS - i as i64 * 7 * 3_600_000 - (i as i64 % 5) * 60_000;
        let tag = format!("icloud-vault synthetic item {n}");
        let mut new = NewItem::photo(n);
        new.taken_ms = taken_ms;
        new.thumb_content = Some((unique_jpeg(THUMBS[pick], &tag), THUMB_SIZES[pick]));
        new.original_size = PHOTO_SIZES[pick];
        match kind {
            Kind::Jpeg | Kind::Screenshot => {
                new.filename = format!("IMG_{n:04}.JPG");
                new.uti = "public.jpeg";
                new.content = Some(unique_jpeg(PHOTOS[pick], &tag));
                new.screenshot = kind == Kind::Screenshot;
            }
            Kind::Heic => {
                new.filename = format!("IMG_{n:04}.HEIC");
                new.uti = "public.heic";
                new.size = 3000 + (i % 7) * 100;
            }
            Kind::Video => {
                new.filename = format!("IMG_{n:04}.MP4");
                new.uti = "public.mpeg-4";
                new.video = true;
                new.content = Some(unique_movie(CLIP_MP4, &tag));
                new.original_size = (320, 240);
                new.video_rendition = Some(unique_movie(CLIP_MP4, &format!("{tag} web")));
            }
            Kind::LivePhoto => {
                new.filename = format!("IMG_{n:04}.HEIC");
                new.uti = "public.heic";
                new.size = 3000 + (i % 7) * 100;
                new.live = true;
                new.live_content = Some(unique_movie(LIVE_MOV, &tag));
                // Apple's playable rendition of the moving part (H.264).
                new.video_rendition = Some(unique_movie(LIVE_MOV, &format!("{tag} web")));
            }
        }
        new.favorite = i % 9 == 0;
        new.hidden = i % 17 == 4;
        if i % 6 == 0 {
            new.title = Some(format!("Harbour walk {}", i % 5));
        }
        if i % 4 == 0 {
            new.keywords = vec!["holiday".into(), format!("trip{}", i % 3)];
        }
        if i % 3 == 0 {
            new.location = Some((25.03 + (i % 10) as f64 * 0.01, 121.56));
        }
        let item = SyntheticItem {
            asset: String::new(),
            kind,
            filename: new.filename.clone(),
            taken_ms,
            favorite: new.favorite,
            hidden: new.hidden,
            title: new.title.clone(),
            keywords: new.keywords.clone(),
            location: new.location,
        };
        let asset = fake.add(n, new);
        out.items.push(SyntheticItem { asset, ..item });
    }
    for (name, every) in [("Summer trip", 5), ("Family", 7), ("Cats", 11)] {
        let album = fake.add_album(name);
        let members: Vec<String> = out
            .items
            .iter()
            .enumerate()
            .filter(|(i, it)| i % every == 1 && !it.hidden)
            .map(|(_, it)| it.asset.clone())
            .collect();
        for m in &members {
            fake.add_to_album(m, &album);
        }
        out.albums.push((album, name.to_owned(), members));
    }
    // People, and their faces: Alex's in the upper left, Meiling's in the
    // middle, the unnamed person's in the lower right; a face crop of each
    // named person.
    let mut faces: Vec<Vec<(String, f64, f64, f64)>> = vec![Vec::new(); out.items.len()];
    for (n, (name, every, at)) in PEOPLE.iter().enumerate() {
        let person = fake.person(n as u64 + 1, *name);
        let mut shown = Vec::new();
        for (i, it) in out.items.iter().enumerate() {
            if i % every == *at && matches!(it.kind, Kind::Jpeg | Kind::Heic) {
                let (cx, cy) = [(0.3, 0.7), (0.5, 0.5), (0.75, 0.3)][n];
                faces[i].push((person.clone(), cx, cy, 0.12));
                shown.push(it.asset.clone());
            }
        }
        if name.is_some() {
            fake.face_crop(
                n as u64 + 1,
                &person,
                unique_jpeg(THUMBS[n], &format!("face {n}")),
            );
        }
        out.people.push((person, name.map(str::to_owned), shown));
    }
    for (it, f) in out.items.iter().zip(&faces) {
        if !f.is_empty() {
            let f: Vec<crate::icloud::MadeUpFace<'_>> = f
                .iter()
                .map(|(p, x, y, s)| (Some(p.as_str()), *x, *y, *s))
                .collect();
            fake.set_faces(&it.asset, Some((&f, "UNADJUSTED")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_stay_valid_and_unique() {
        let a = unique_jpeg(PHOTOS[0], "a");
        let b = unique_jpeg(PHOTOS[0], "b");
        assert_ne!(a, b);
        assert_eq!(&a[..2], b"\xFF\xD8");
        assert_eq!(&a[2..4], b"\xFF\xFE");
        let m = unique_movie(CLIP_MP4, "x");
        assert_eq!(&m[m.len() - 5..m.len() - 1], b"free");
    }
}
