//! Media handling of icloud-vault: what a file is, what it says about
//! itself, and the thumbnails, previews, posters and web videos the
//! website shows.
//!
//! # Approach
//!
//! * The website shows derivatives, not originals: HEIC and HEVC play only
//!   in some browsers. Apple's own renditions from iCloud are preferred;
//!   [`policy::plan`] decides per item what to use and what to make here.
//! * Images are made by libvips (`vips thumbnail`: shrink-on-load,
//!   orientation, conversion to sRGB, WebP), videos by ffmpeg (JPEG poster
//!   frames, H.264 + AAC in MP4 with tone mapping of HDR). Both run as
//!   separate programs ([`exec`]): with deadlines, bounded output, a thread
//!   count, an optional `nice`, and no shell. They are not linked into the
//!   service, so a crash on a bad file only fails that job, and their
//!   licences (LGPL, GPL for ffmpeg with x264) stay with the programs.
//! * Metadata (EXIF, QuickTime) is parsed in Rust ([`metadata`]); ffprobe
//!   adds what the parser does not give for videos.
//! * [`Capabilities`] finds out at startup what the tools can do, so a
//!   missing codec fails the jobs that need it with a clear message
//!   instead of failing everything.
//! * Outputs are written atomically and named by their content hash
//!   ([`output`]).
//!
//! # Entry points
//!
//! [`MediaProcessor`] runs [`MediaJob`]s (the payloads of the catalog's
//! media jobs) and returns [`Derivative`]s and [`MediaMetadata`] shaped
//! like the catalog's `derivatives` and `asset_exif` rows. [`sniff_file`]
//! tells a file's type from its content.

pub mod caps;
pub mod config;
mod error;
pub mod exec;
pub mod ffmpeg;
pub mod ffprobe;
pub mod jobs;
pub mod metadata;
pub mod output;
pub mod policy;
pub mod sniff;
pub mod vips;

pub use caps::Capabilities;
pub use config::{BoxSize, Limits, MediaConfig, StillSpec, ToolPaths, VideoSpec};
pub use error::{Error, Result};
pub use ffmpeg::WebVideoAction;
pub use ffprobe::VideoInfo;
pub use jobs::{Derivative, JobOutput, MediaJob, MediaProcessor, Probe};
pub use metadata::{MediaMetadata, read_metadata};
pub use output::{CacheLayout, sweep_temp_files};
pub use policy::{
    AssetKind, AssetResources, Choice, DerivativePlan, Operation, Owner, PolicyOptions, Purpose,
    Rendition, Resource, plan,
};
pub use sniff::{BrowserSupport, FileType, MediaClass, sniff, sniff_file};
