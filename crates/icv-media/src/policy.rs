//! Which derivative the website uses for each purpose, given what exists.
//!
//! iCloud keeps renditions Apple made of most items (`resJPEGThumb` on all
//! seen so far, `resJPEGMed` only on larger originals, video renditions on
//! videos). The policy prefers them: the NAS then decodes neither HEIC nor
//! HEVC for most of the library. Where one is missing or not suitable it
//! says what to make locally and from which file. [`plan`] is pure: the
//! engine describes the asset's resources (from the catalog), the policy
//! answers, the engine queues the jobs.
//!
//! Facts not yet confirmed on real libraries are options, not constants:
//! whether Apple's renditions on the master show an edit
//! ([`PolicyOptions::master_renditions_show_edits`]) and whether Apple's
//! video renditions play in every browser
//! ([`PolicyOptions::apple_video_playable`]).

use serde::{Deserialize, Serialize};

use crate::ffmpeg::{WebVideoAction, decide_web_video};
use crate::ffprobe::VideoInfo;
use crate::sniff::{BrowserSupport, FileType};

/// What a derivative is for. The words are those of the catalog's
/// `derivatives.purpose`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Grid thumbnail.
    Thumb,
    /// Viewer-size still.
    Preview,
    /// Video a browser can play (for a Live Photo: its motion).
    Video,
    /// Still frame shown before a video plays.
    Poster,
}

impl Purpose {
    pub const ALL: &'static [Self] = &[Self::Thumb, Self::Preview, Self::Video, Self::Poster];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Thumb => "thumb",
            Self::Preview => "preview",
            Self::Video => "video",
            Self::Poster => "poster",
        }
    }
}

/// A resource of an iCloud item. The words are those of the catalog's
/// `asset_files.kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rendition {
    Original,
    OriginalAlt,
    LiveVideo,
    /// Full size; on the asset, the edited version (`resJPEGFull`).
    Full,
    Large,
    Medium,
    Thumb,
    /// Full-size video; on the asset, the edited video.
    VideoFull,
    VideoMedium,
    VideoSmall,
    LiveVideoEdited,
}

impl Rendition {
    pub const ALL: &'static [Self] = &[
        Self::Original,
        Self::OriginalAlt,
        Self::LiveVideo,
        Self::Full,
        Self::Large,
        Self::Medium,
        Self::Thumb,
        Self::VideoFull,
        Self::VideoMedium,
        Self::VideoSmall,
        Self::LiveVideoEdited,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::OriginalAlt => "original_alt",
            Self::LiveVideo => "live_video",
            Self::Full => "full",
            Self::Large => "large",
            Self::Medium => "medium",
            Self::Thumb => "thumb",
            Self::VideoFull => "video_full",
            Self::VideoMedium => "video_medium",
            Self::VideoSmall => "video_small",
            Self::LiveVideoEdited => "live_video_edited",
        }
    }
}

/// Which record a resource sits on: the master (the file as imported) or
/// the asset (the user's version; its renditions show the edit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Master,
    Asset,
}

/// Photo, video or Live Photo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Photo,
    Video,
    LivePhoto,
}

/// One resource and what is known about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resource {
    pub kind: Rendition,
    pub owner: Owner,
    /// Downloaded, or downloadable (it will be there when a job runs).
    pub available: bool,
    /// From the record's UTI or the sniffed content.
    pub file_type: Option<FileType>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size_bytes: Option<u64>,
    /// Whether the tools here can decode it (from [`crate::Capabilities`]).
    pub decodable: bool,
    /// For a video: what ffprobe found, when it was probed.
    pub video: Option<VideoInfo>,
}

impl Resource {
    fn long_edge(&self) -> Option<u32> {
        Some(self.width?.max(self.height?))
    }
}

/// What the engine knows about an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetResources {
    pub kind: AssetKind,
    /// The asset has an edit (iCloud's adjustment fields are set).
    pub edited: bool,
    pub resources: Vec<Resource>,
}

/// The policy's settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyOptions {
    /// An Apple thumbnail is used when its long edge is at least this.
    pub min_apple_thumb_edge: u32,
    /// An Apple still is used as the viewer's still when its long edge is
    /// at least this.
    pub min_apple_preview_edge: u32,
    /// The thumbnail box long edge: a local thumbnail is made from the
    /// smallest source at least this large.
    pub thumb_edge: u32,
    /// A browser-displayable original is shown as it is when neither side
    /// exceeds this and it is not larger than [`Self::direct_max_bytes`].
    pub direct_max_edge: u32,
    pub direct_max_bytes: u64,
    /// Whether Apple's renditions on the master show an edit made later.
    /// Unconfirmed; `false` makes edited items use only the asset's own
    /// renditions or a local one from the edited full-size image.
    pub master_renditions_show_edits: bool,
    /// Whether Apple's video renditions play in all browsers (icloud.com
    /// plays them in browsers without HEVC, which suggests H.264).
    /// Unconfirmed.
    pub apple_video_playable: bool,
    pub browser: BrowserSupport,
}

impl Default for PolicyOptions {
    fn default() -> Self {
        Self {
            min_apple_thumb_edge: 256,
            min_apple_preview_edge: 1280,
            thumb_edge: 480,
            direct_max_edge: 2560,
            direct_max_bytes: 12 << 20,
            master_renditions_show_edits: false,
            apple_video_playable: true,
            browser: BrowserSupport::default(),
        }
    }
}

/// What to make locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// A WebP still with libvips ([`crate::jobs::MediaJob::Still`]).
    Still,
    /// A frame of the video, then a WebP thumbnail of it.
    VideoThumb,
    /// A JPEG poster frame with ffmpeg.
    Poster,
    /// A browser-playable video; whether it is remuxed or transcoded is
    /// decided when the job probes the file.
    WebVideo,
    /// Copy the streams into MP4.
    Remux,
    /// Encode H.264 + AAC.
    Transcode,
}

/// The answer for one purpose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "use")]
pub enum Choice {
    /// Apple's rendition as it is (catalog: source `apple`, its file).
    Apple { rendition: Rendition },
    /// A resource that browsers show or play as it is, typically the
    /// original (catalog: source `apple`, that file).
    Direct { rendition: Rendition },
    /// Make it locally from `from` (catalog: source `local`).
    Generate { from: Rendition, op: Operation },
    /// Nothing usable; the reason is for the log.
    Unavailable { reason: String },
}

/// The derivatives an item should have: one choice per purpose that
/// applies to its kind (stills: thumb and preview; videos: thumb, poster
/// and video; Live Photos: thumb, preview and video).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DerivativePlan {
    pub entries: Vec<(Purpose, Choice)>,
}

impl DerivativePlan {
    pub fn get(&self, p: Purpose) -> Option<&Choice> {
        self.entries.iter().find(|(q, _)| *q == p).map(|(_, c)| c)
    }
}

/// Decides, for each purpose, which resource to use or what to make.
pub fn plan(asset: &AssetResources, opts: &PolicyOptions) -> DerivativePlan {
    let ctx = Ctx { asset, opts };
    let mut entries = vec![(Purpose::Thumb, ctx.thumb())];
    match asset.kind {
        AssetKind::Photo => entries.push((Purpose::Preview, ctx.preview())),
        AssetKind::LivePhoto => {
            entries.push((Purpose::Preview, ctx.preview()));
            entries.push((Purpose::Video, ctx.video()));
        }
        AssetKind::Video => {
            entries.push((Purpose::Poster, ctx.poster()));
            entries.push((Purpose::Video, ctx.video()));
        }
    }
    DerivativePlan { entries }
}

struct Ctx<'a> {
    asset: &'a AssetResources,
    opts: &'a PolicyOptions,
}

impl Ctx<'_> {
    /// A resource that shows the item as the user sees it: with an edit,
    /// only those on the asset (unless master renditions are trusted).
    fn shows_current(&self, r: &Resource) -> bool {
        !self.asset.edited || r.owner == Owner::Asset || self.opts.master_renditions_show_edits
    }

    fn find(&self, kind: Rendition) -> Option<&Resource> {
        self.pick(kind, true)
    }

    /// Like [`Self::find`] but also a resource that does not show the
    /// edit: originals are the last resort of an edited item.
    fn find_any(&self, kind: Rendition) -> Option<&Resource> {
        self.pick(kind, false)
    }

    fn pick(&self, kind: Rendition, current_only: bool) -> Option<&Resource> {
        let mut found =
            self.asset.resources.iter().filter(|r| {
                r.kind == kind && r.available && (!current_only || self.shows_current(r))
            });
        // The asset's own copy wins over the master's.
        let first = found.next()?;
        Some(
            std::iter::once(first)
                .chain(found)
                .find(|r| r.owner == Owner::Asset)
                .unwrap_or(first),
        )
    }

    /// The full-size still showing the current version: the edited full
    /// size, else the original (unedited, when the edit is not here).
    fn full_still(&self) -> Option<&Resource> {
        if self.asset.edited
            && let Some(full) = self.find(Rendition::Full)
        {
            return Some(full);
        }
        self.find_any(Rendition::Original)
    }

    /// The video showing the current version, likewise.
    fn full_video(&self) -> Option<&Resource> {
        let (edited, original) = match self.asset.kind {
            AssetKind::LivePhoto => (Rendition::LiveVideoEdited, Rendition::LiveVideo),
            _ => (Rendition::VideoFull, Rendition::Original),
        };
        if self.asset.edited
            && let Some(r) = self.find(edited)
        {
            return Some(r);
        }
        self.find_any(original)
    }

    fn apple_stills(&self) -> Vec<&Resource> {
        let mut v: Vec<&Resource> = [Rendition::Thumb, Rendition::Medium, Rendition::Large]
            .into_iter()
            .filter_map(|k| self.find(k))
            .collect();
        v.sort_by_key(|r| r.long_edge().unwrap_or(0));
        v
    }

    fn thumb(&self) -> Choice {
        if let Some(t) = self.find(Rendition::Thumb)
            && t.long_edge()
                .is_none_or(|e| e >= self.opts.min_apple_thumb_edge)
        {
            return Choice::Apple { rendition: t.kind };
        }
        if self.asset.kind == AssetKind::Video {
            return match self.full_video() {
                Some(v) if v.decodable => Choice::Generate {
                    from: v.kind,
                    op: Operation::VideoThumb,
                },
                _ => self.apple_fallback("no decodable video for a thumbnail"),
            };
        }
        // The smallest Apple still that is large enough is the cheapest
        // source; then the full-size image.
        let from_apple = self
            .apple_stills()
            .into_iter()
            .find(|r| r.decodable && r.long_edge().is_some_and(|e| e >= self.opts.thumb_edge));
        if let Some(r) = from_apple {
            return Choice::Generate {
                from: r.kind,
                op: Operation::Still,
            };
        }
        match self.full_still() {
            Some(f) if f.decodable => Choice::Generate {
                from: f.kind,
                op: Operation::Still,
            },
            _ => self.apple_fallback("no decodable image for a thumbnail"),
        }
    }

    fn preview(&self) -> Choice {
        let apple = self
            .apple_stills()
            .into_iter()
            .filter(|r| r.kind != Rendition::Thumb)
            .find(|r| {
                r.long_edge()
                    .is_none_or(|e| e >= self.opts.min_apple_preview_edge)
            });
        if let Some(r) = apple {
            return Choice::Apple { rendition: r.kind };
        }
        let full = self.full_still();
        if let Some(f) = full
            && self.direct_ok(f)
        {
            return Choice::Direct { rendition: f.kind };
        }
        match full {
            Some(f) if f.decodable => Choice::Generate {
                from: f.kind,
                op: Operation::Still,
            },
            _ => self.apple_fallback("no decodable image for a preview"),
        }
    }

    /// Whether a still can go to the viewer as it is: a format browsers
    /// show, small enough.
    fn direct_ok(&self, r: &Resource) -> bool {
        let displayable = r
            .file_type
            .is_some_and(|t| t.browser_displayable(&self.opts.browser));
        let small = matches!((r.width, r.height), (Some(w), Some(h)) if w.max(h) <= self.opts.direct_max_edge);
        let light = r.size_bytes.is_none_or(|b| b <= self.opts.direct_max_bytes);
        displayable && small && light
    }

    fn poster(&self) -> Choice {
        let apple = self
            .apple_stills()
            .into_iter()
            .filter(|r| r.kind != Rendition::Thumb)
            .find(|r| {
                r.long_edge()
                    .is_none_or(|e| e >= self.opts.min_apple_preview_edge)
            });
        if let Some(r) = apple {
            return Choice::Apple { rendition: r.kind };
        }
        match self.full_video() {
            Some(v) if v.decodable => Choice::Generate {
                from: v.kind,
                op: Operation::Poster,
            },
            _ => self.apple_fallback("no decodable video for a poster"),
        }
    }

    fn video(&self) -> Choice {
        if self.opts.apple_video_playable {
            for k in [Rendition::VideoMedium, Rendition::VideoSmall] {
                if let Some(r) = self.find(k) {
                    return Choice::Apple { rendition: r.kind };
                }
            }
        }
        let Some(src) = self.full_video() else {
            return Choice::Unavailable {
                reason: "no video resource".into(),
            };
        };
        match &src.video {
            Some(info) => match decide_web_video(info, &self.opts.browser) {
                WebVideoAction::UseSource => Choice::Direct {
                    rendition: src.kind,
                },
                WebVideoAction::Remux => Choice::Generate {
                    from: src.kind,
                    op: Operation::Remux,
                },
                WebVideoAction::Transcode if src.decodable => Choice::Generate {
                    from: src.kind,
                    op: Operation::Transcode,
                },
                WebVideoAction::Transcode => Choice::Unavailable {
                    reason: "the video cannot be decoded here".into(),
                },
            },
            None if src.decodable => Choice::Generate {
                from: src.kind,
                op: Operation::WebVideo,
            },
            None => Choice::Unavailable {
                reason: "the video cannot be decoded here".into(),
            },
        }
    }

    /// The largest Apple still showing the current version, as a last
    /// resort.
    fn apple_fallback(&self, reason: &str) -> Choice {
        match self.apple_stills().last() {
            Some(r) => Choice::Apple { rendition: r.kind },
            None => Choice::Unavailable {
                reason: reason.into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn res(kind: Rendition, owner: Owner, t: FileType, w: u32, h: u32) -> Resource {
        Resource {
            kind,
            owner,
            available: true,
            file_type: Some(t),
            width: Some(w),
            height: Some(h),
            size_bytes: Some(1 << 20),
            decodable: true,
            video: None,
        }
    }

    fn photo(edited: bool, resources: Vec<Resource>) -> AssetResources {
        AssetResources {
            kind: AssetKind::Photo,
            edited,
            resources,
        }
    }

    fn apple(r: Rendition) -> Choice {
        Choice::Apple { rendition: r }
    }

    fn generate(from: Rendition, op: Operation) -> Choice {
        Choice::Generate { from, op }
    }

    const M: Owner = Owner::Master;
    const A: Owner = Owner::Asset;

    #[test]
    fn heic_with_both_apple_renditions_needs_no_work() {
        // What a 12 MP iPhone photo is expected to have.
        let a = photo(
            false,
            vec![
                res(Rendition::Original, M, FileType::Heic, 4032, 3024),
                res(Rendition::Thumb, M, FileType::Jpeg, 480, 360),
                res(Rendition::Medium, M, FileType::Jpeg, 2048, 1536),
            ],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(p.get(Purpose::Thumb), Some(&apple(Rendition::Thumb)));
        assert_eq!(p.get(Purpose::Preview), Some(&apple(Rendition::Medium)));
        assert_eq!(p.get(Purpose::Video), None);
    }

    #[test]
    fn small_png_without_medium_is_shown_directly() {
        // The screenshots seen on the test account: thumb only.
        let a = photo(
            false,
            vec![
                res(Rendition::Original, M, FileType::Png, 1179, 2556),
                res(Rendition::Thumb, M, FileType::Jpeg, 278, 602),
            ],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(p.get(Purpose::Thumb), Some(&apple(Rendition::Thumb)));
        assert_eq!(
            p.get(Purpose::Preview),
            Some(&Choice::Direct {
                rendition: Rendition::Original
            })
        );
    }

    #[test]
    fn large_heic_without_medium_gets_a_local_preview() {
        let a = photo(
            false,
            vec![
                res(Rendition::Original, M, FileType::Heic, 4032, 3024),
                res(Rendition::Thumb, M, FileType::Jpeg, 480, 360),
            ],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(
            p.get(Purpose::Preview),
            Some(&generate(Rendition::Original, Operation::Still))
        );
        // A browser-displayable but too large JPEG is not sent as it is.
        let a = photo(
            false,
            vec![res(Rendition::Original, M, FileType::Jpeg, 8000, 6000)],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(
            p.get(Purpose::Preview),
            Some(&generate(Rendition::Original, Operation::Still))
        );
        assert_eq!(
            p.get(Purpose::Thumb),
            Some(&generate(Rendition::Original, Operation::Still))
        );
    }

    #[test]
    fn missing_thumb_is_made_from_the_cheapest_source() {
        let a = photo(
            false,
            vec![
                res(Rendition::Original, M, FileType::Heic, 4032, 3024),
                res(Rendition::Medium, M, FileType::Jpeg, 2048, 1536),
            ],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(
            p.get(Purpose::Thumb),
            Some(&generate(Rendition::Medium, Operation::Still))
        );
        // A tiny Apple thumbnail is not good enough for the grid.
        let a = photo(
            false,
            vec![
                res(Rendition::Original, M, FileType::Jpeg, 1600, 1200),
                res(Rendition::Thumb, M, FileType::Jpeg, 120, 90),
            ],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(
            p.get(Purpose::Thumb),
            Some(&generate(Rendition::Original, Operation::Still))
        );
    }

    #[test]
    fn edits_use_the_assets_renditions_only() {
        let a = photo(
            true,
            vec![
                res(Rendition::Original, M, FileType::Heic, 4032, 3024),
                res(Rendition::Thumb, M, FileType::Jpeg, 480, 360),
                res(Rendition::Medium, M, FileType::Jpeg, 2048, 1536),
                res(Rendition::Full, A, FileType::Jpeg, 4032, 3024),
            ],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(
            p.get(Purpose::Thumb),
            Some(&generate(Rendition::Full, Operation::Still))
        );
        assert_eq!(
            p.get(Purpose::Preview),
            Some(&generate(Rendition::Full, Operation::Still))
        );
        // If the master's renditions turn out to show edits, they are used.
        let trusting = PolicyOptions {
            master_renditions_show_edits: true,
            ..Default::default()
        };
        let p = plan(&a, &trusting);
        assert_eq!(p.get(Purpose::Thumb), Some(&apple(Rendition::Thumb)));
        // Renditions on the asset itself always show the edit.
        let mut b = a.clone();
        b.resources
            .push(res(Rendition::Thumb, A, FileType::Jpeg, 480, 360));
        let p = plan(&b, &PolicyOptions::default());
        assert_eq!(p.get(Purpose::Thumb), Some(&apple(Rendition::Thumb)));
    }

    #[test]
    fn undecodable_originals_fall_back_to_apple() {
        let mut raw = res(Rendition::Original, M, FileType::Nef, 6000, 4000);
        raw.decodable = false;
        let a = photo(
            false,
            vec![
                raw.clone(),
                res(Rendition::Thumb, M, FileType::Jpeg, 480, 320),
            ],
        );
        let p = plan(&a, &PolicyOptions::default());
        assert_eq!(p.get(Purpose::Thumb), Some(&apple(Rendition::Thumb)));
        assert_eq!(p.get(Purpose::Preview), Some(&apple(Rendition::Thumb)));
        let a = photo(false, vec![raw]);
        let p = plan(&a, &PolicyOptions::default());
        assert!(matches!(
            p.get(Purpose::Preview),
            Some(Choice::Unavailable { .. })
        ));
    }

    fn video_info(codec: &str, pix: &str, brand: &str) -> VideoInfo {
        let mut v = VideoInfo {
            container: "mov,mp4,m4a,3gp,3g2,mj2".into(),
            video_codec: Some(codec.into()),
            pix_fmt: Some(pix.into()),
            audio_codec: Some("aac".into()),
            ..Default::default()
        };
        v.tags.insert("major_brand".into(), brand.into());
        v
    }

    #[test]
    fn videos() {
        let mut orig = res(Rendition::Original, M, FileType::Mov, 3840, 2160);
        let base = vec![
            orig.clone(),
            res(Rendition::Thumb, M, FileType::Jpeg, 480, 270),
        ];
        let v = AssetResources {
            kind: AssetKind::Video,
            edited: false,
            resources: base.clone(),
        };
        let p = plan(&v, &PolicyOptions::default());
        assert_eq!(p.get(Purpose::Thumb), Some(&apple(Rendition::Thumb)));
        assert_eq!(
            p.get(Purpose::Poster),
            Some(&generate(Rendition::Original, Operation::Poster))
        );
        assert_eq!(
            p.get(Purpose::Video),
            Some(&generate(Rendition::Original, Operation::WebVideo))
        );
        assert_eq!(p.get(Purpose::Preview), None);

        // With a probe the decision is made here.
        orig.video = Some(video_info("hevc", "yuv420p10le", "qt  "));
        let mut r = base.clone();
        r[0] = orig.clone();
        let v2 = AssetResources {
            resources: r,
            ..v.clone()
        };
        assert_eq!(
            plan(&v2, &PolicyOptions::default()).get(Purpose::Video),
            Some(&generate(Rendition::Original, Operation::Transcode))
        );
        orig.video = Some(video_info("h264", "yuv420p", "mp42"));
        let mut r = base.clone();
        r[0] = orig.clone();
        let v3 = AssetResources {
            resources: r,
            ..v.clone()
        };
        assert_eq!(
            plan(&v3, &PolicyOptions::default()).get(Purpose::Video),
            Some(&Choice::Direct {
                rendition: Rendition::Original
            })
        );

        // Apple's renditions first, when trusted.
        let mut r = base.clone();
        r.push(res(Rendition::VideoMedium, M, FileType::Mp4, 1280, 720));
        r.push(res(Rendition::Medium, M, FileType::Jpeg, 2048, 1152));
        let v4 = AssetResources {
            resources: r,
            ..v.clone()
        };
        let p = plan(&v4, &PolicyOptions::default());
        assert_eq!(p.get(Purpose::Video), Some(&apple(Rendition::VideoMedium)));
        assert_eq!(p.get(Purpose::Poster), Some(&apple(Rendition::Medium)));
        let distrust = PolicyOptions {
            apple_video_playable: false,
            ..Default::default()
        };
        assert_eq!(
            plan(&v4, &distrust).get(Purpose::Video),
            Some(&generate(Rendition::Original, Operation::WebVideo))
        );
    }

    #[test]
    fn edited_videos_use_the_edited_full_video() {
        let v = AssetResources {
            kind: AssetKind::Video,
            edited: true,
            resources: vec![
                res(Rendition::Original, M, FileType::Mov, 1920, 1080),
                res(Rendition::VideoFull, A, FileType::Mov, 1920, 1080),
                res(Rendition::VideoMedium, M, FileType::Mp4, 1280, 720),
            ],
        };
        let p = plan(&v, &PolicyOptions::default());
        // The master's medium video shows the unedited clip.
        assert_eq!(
            p.get(Purpose::Video),
            Some(&generate(Rendition::VideoFull, Operation::WebVideo))
        );
        assert_eq!(
            p.get(Purpose::Thumb),
            Some(&generate(Rendition::VideoFull, Operation::VideoThumb))
        );
    }

    #[test]
    fn live_photos() {
        let lp = AssetResources {
            kind: AssetKind::LivePhoto,
            edited: false,
            resources: vec![
                res(Rendition::Original, M, FileType::Heic, 4032, 3024),
                res(Rendition::LiveVideo, M, FileType::Mov, 1920, 1440),
                res(Rendition::Thumb, M, FileType::Jpeg, 480, 360),
                res(Rendition::Medium, M, FileType::Jpeg, 2048, 1536),
            ],
        };
        let p = plan(&lp, &PolicyOptions::default());
        assert_eq!(p.get(Purpose::Thumb), Some(&apple(Rendition::Thumb)));
        assert_eq!(p.get(Purpose::Preview), Some(&apple(Rendition::Medium)));
        assert_eq!(
            p.get(Purpose::Video),
            Some(&generate(Rendition::LiveVideo, Operation::WebVideo))
        );
        assert_eq!(p.get(Purpose::Poster), None);
        let mut edited = lp.clone();
        edited.edited = true;
        edited.resources.push(res(
            Rendition::LiveVideoEdited,
            A,
            FileType::Mov,
            1920,
            1440,
        ));
        let p = plan(&edited, &PolicyOptions::default());
        assert_eq!(
            p.get(Purpose::Video),
            Some(&generate(Rendition::LiveVideoEdited, Operation::WebVideo))
        );
    }

    #[test]
    fn nothing_available() {
        let mut o = res(Rendition::Original, M, FileType::Heic, 4032, 3024);
        o.available = false;
        let p = plan(&photo(false, vec![o]), &PolicyOptions::default());
        assert!(
            p.entries
                .iter()
                .all(|(_, c)| matches!(c, Choice::Unavailable { .. }))
        );
        let v = AssetResources {
            kind: AssetKind::Video,
            edited: false,
            resources: vec![],
        };
        assert!(matches!(
            plan(&v, &PolicyOptions::default()).get(Purpose::Video),
            Some(Choice::Unavailable { .. })
        ));
    }

    #[test]
    fn plans_have_one_choice_per_purpose() {
        for kind in [AssetKind::Photo, AssetKind::Video, AssetKind::LivePhoto] {
            let p = plan(
                &AssetResources {
                    kind,
                    edited: false,
                    resources: vec![],
                },
                &PolicyOptions::default(),
            );
            let mut seen: Vec<_> = p.entries.iter().map(|(q, _)| *q).collect();
            seen.dedup();
            assert_eq!(seen.len(), p.entries.len());
        }
        let json = serde_json::to_string(&apple(Rendition::Medium)).unwrap();
        assert_eq!(json, r#"{"use":"apple","rendition":"medium"}"#);
    }
}
