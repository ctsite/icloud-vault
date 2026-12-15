//! Small enumerations shared by the reads and the writes, and how they are
//! stored.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

macro_rules! word_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $word:literal,)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vmeta])* $variant,)*
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The word stored in the database (and used in the API).
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)*
                }
            }

            pub fn parse(word: &str) -> Result<Self> {
                match word {
                    $($word => Ok(Self::$variant),)*
                    other => Err(Error::Invalid(format!(
                        concat!("unknown ", stringify!($name), " {:?}"),
                        other
                    ))),
                }
            }
        }

        impl rusqlite::ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
                Ok(self.as_str().into())
            }
        }

        impl rusqlite::types::FromSql for $name {
            fn column_result(
                value: rusqlite::types::ValueRef<'_>,
            ) -> rusqlite::types::FromSqlResult<Self> {
                let word = value.as_str()?;
                Self::parse(word).map_err(|e| rusqlite::types::FromSqlError::Other(Box::new(e)))
            }
        }
    };
}
pub(crate) use word_enum;

word_enum! {
    /// A user's role on the website.
    Role {
        /// The one administrator who may sign in as anyone else.
        SuperAdmin = "super_admin",
        Admin = "admin",
        User = "user",
    }
}

impl Role {
    /// Whether the role may administer the service (both administrator
    /// roles).
    pub fn is_admin(self) -> bool {
        matches!(self, Self::SuperAdmin | Self::Admin)
    }
}

word_enum! {
    /// How a user relates to an iCloud account.
    AccessRole {
        Owner = "owner",
        Viewer = "viewer",
    }
}

word_enum! {
    /// Which iCloud service area an Apple ID belongs to.
    Realm {
        Global = "global",
        China = "china",
    }
}

word_enum! {
    /// The state of an iCloud account, as the website shows it.
    AccountStatus {
        /// Added, never synced.
        New = "new",
        /// The last sync succeeded.
        Ok = "ok",
        Syncing = "syncing",
        /// The session or the trust ran out; a person has to sign in.
        NeedsReauth = "needs_reauth",
        /// Paused after repeated failures.
        Error = "error",
        Disabled = "disabled",
    }
}

word_enum! {
    /// A CloudKit database.
    CkDatabase {
        Private = "private",
        Shared = "shared",
    }
}

word_enum! {
    /// What a library is.
    LibraryKind {
        /// The account's own library (`PrimarySync`).
        Primary = "primary",
        /// An iCloud Shared Photo Library (`SharedSync-<UUID>`).
        Shared = "shared",
        /// A shared album of the newer kind: a CloudKit
        /// `SharedCollection-<UUID>` zone (in the private database for the
        /// album the account owns, in the shared database for one it
        /// subscribes to).
        SharedCollection = "shared_collection",
        /// A shared album of the older kind (`sharedstreams`): the zone name
        /// is the album's guid.
        SharedStream = "shared_stream",
    }
}

impl LibraryKind {
    /// One of iCloud's shared albums (not a photo library): kept apart from
    /// the timeline and never shown to third parties.
    pub fn is_shared_album(self) -> bool {
        matches!(self, Self::SharedCollection | Self::SharedStream)
    }
}

/// SQL, on an assets table aliased `a`: the item is in a photo library, not
/// in a shared album. A literal, for `concat!`.
macro_rules! in_photo_library {
    () => {
        "a.library_id NOT IN (SELECT id FROM libraries
                              WHERE kind IN ('shared_collection', 'shared_stream'))"
    };
}
pub(crate) use in_photo_library;

/// [`in_photo_library!`] as a constant.
pub(crate) const IN_PHOTO_LIBRARY: &str = in_photo_library!();

word_enum! {
    /// Which resource of an asset a file is. The word is stored; later
    /// kinds can be added without a schema change.
    FileKind {
        /// The original as imported.
        Original = "original",
        /// The other half of a RAW + JPEG pair.
        OriginalAlt = "original_alt",
        /// The video of a Live Photo.
        LiveVideo = "live_video",
        /// Full-size rendition; on the asset, the edited version.
        Full = "full",
        Large = "large",
        Medium = "medium",
        Thumb = "thumb",
        /// Full-size video; on the asset, the edited video.
        VideoFull = "video_full",
        VideoMedium = "video_medium",
        VideoSmall = "video_small",
        /// The edited video of a Live Photo.
        LiveVideoEdited = "live_video_edited",
        /// Adjustment data.
        Sidecar = "sidecar",
    }
}

word_enum! {
    /// Where a downloaded file goes.
    Destination {
        /// The account's backup folder: the files a backup keeps.
        Backup = "backup",
        /// The cache: renditions used only by the website.
        Cache = "cache",
        /// The account's shared-albums folder: the files of its shared
        /// albums.
        SharedAlbums = "shared_albums",
    }
}

impl Destination {
    /// A folder of the account's backup (not the cache).
    pub fn is_kept(self) -> bool {
        !matches!(self, Self::Cache)
    }
}

word_enum! {
    /// Download state of a file.
    FileState {
        /// Wanted, not downloaded yet (also: waiting for a retry).
        Pending = "pending",
        /// Claimed by a downloader.
        Downloading = "downloading",
        /// Written, not verified.
        Downloaded = "downloaded",
        /// Written and verified.
        Verified = "verified",
        /// Gave up after the retries; waits for a manual retry.
        Failed = "failed",
        /// Not wanted by the account's options.
        Skipped = "skipped",
        /// Gone from iCloud before it was downloaded.
        Removed = "removed",
    }
}

word_enum! {
    /// What checking a written file again found wrong with it.
    CheckProblem {
        /// It is not there.
        Missing = "missing",
        /// It is not of the recorded size.
        Size = "size",
        /// Its content is not the recorded one (another SHA-256).
        Hash = "hash",
    }
}

impl CheckProblem {
    /// The file's error as recorded (`last_error`).
    pub fn error(self) -> &'static str {
        match self {
            Self::Missing => "verification: missing",
            Self::Size => "verification: size",
            Self::Hash => "verification: hash",
        }
    }
}

word_enum! {
    /// What a derivative is for.
    Purpose {
        /// Grid thumbnail.
        Thumb = "thumb",
        /// Viewer-size still.
        Preview = "preview",
        /// Video a browser can play.
        Video = "video",
        /// Still frame of a video.
        Poster = "poster",
    }
}

word_enum! {
    /// Where a derivative came from.
    DerivativeSource {
        /// A rendition Apple made, downloaded from iCloud.
        Apple = "apple",
        /// Made here.
        Local = "local",
    }
}

word_enum! {
    /// State of a derivative.
    DerivativeState {
        Pending = "pending",
        Ready = "ready",
        Failed = "failed",
    }
}

word_enum! {
    /// What an API token may do.
    TokenScope {
        /// Search, read metadata, read events.
        CatalogRead = "catalog:read",
        /// Download originals and derivatives.
        FilesRead = "files:read",
        /// Read the backup of iCloud Drive: folders, items, contents,
        /// search and the `file.*` events.
        DriveRead = "drive:read",
        /// Write annotations in the token's namespace.
        AnnotationsWrite = "annotations:write",
    }
}

word_enum! {
    /// What an item of iCloud Drive is.
    DriveKind {
        Folder = "folder",
        File = "file",
    }
}

word_enum! {
    /// What iCloud deletions do to an account's photos here.
    VaultMode {
        /// Nothing: the NAS keeps every photo it backed up (the default).
        Vault = "vault",
        /// A photo that left iCloud goes to the vault's trash, at once or
        /// some days later.
        Mirror = "mirror",
    }
}

word_enum! {
    /// Why an asset is in the vault's trash.
    TrashReason {
        /// A person removed it from the vault.
        Removed = "removed",
        /// The account mirrors iCloud and the photo left iCloud.
        Mirror = "mirror",
    }
}

/// An account's vault policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultPolicy {
    pub mode: VaultMode,
    /// Mirror mode: days after a photo left iCloud before it goes to the
    /// trash (0: at once).
    pub mirror_after_days: i64,
    /// Days a photo stays in the trash before it is purged.
    pub trash_days: i64,
}

impl Default for VaultPolicy {
    fn default() -> Self {
        Self {
            mode: VaultMode::Vault,
            mirror_after_days: 0,
            trash_days: 30,
        }
    }
}

const DAY_MS: i64 = 86_400_000;

impl VaultPolicy {
    /// Mirror mode: photos that left iCloud before this time go to the
    /// trash. `None` in vault mode.
    pub fn mirror_before(&self, now: i64) -> Option<i64> {
        (self.mode == VaultMode::Mirror)
            .then(|| now.saturating_sub(self.mirror_after_days.max(0).saturating_mul(DAY_MS)))
    }

    /// Photos put in the trash before this time are purged.
    pub fn purge_before(&self, now: i64) -> i64 {
        now.saturating_sub(self.trash_days.max(0).saturating_mul(DAY_MS))
    }
}

/// Where an asset is shown. It does not follow the asset's state in
/// iCloud: the NAS is the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// The timeline, albums, smart albums.
    Library,
    /// Hidden in iCloud; shown only after the password is confirmed again.
    Hidden,
    /// The vault's trash: removed from the vault, purged after a while.
    Trash,
}

impl Area {
    pub fn code(self) -> i64 {
        match self {
            Self::Library => 0,
            Self::Hidden => 1,
            Self::Trash => 2,
        }
    }

    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Hidden,
            2 => Self::Trash,
            _ => Self::Library,
        }
    }

    pub(crate) fn of(hidden: bool) -> Self {
        if hidden { Self::Hidden } else { Self::Library }
    }
}

/// Where a record is in iCloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IcloudState {
    /// In the library.
    Present,
    /// In iCloud's Recently Deleted (still recoverable there).
    RecentlyDeleted,
    /// No longer in iCloud: expunged, deleted for good, or missing from a
    /// full listing.
    Gone,
}

impl IcloudState {
    pub fn code(self) -> i64 {
        match self {
            Self::Present => 0,
            Self::RecentlyDeleted => 1,
            Self::Gone => 2,
        }
    }

    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::RecentlyDeleted,
            c if c >= 2 => Self::Gone,
            _ => Self::Present,
        }
    }
}

/// Photo or video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    #[default]
    Unknown,
    Photo,
    Video,
}

impl MediaKind {
    pub fn code(self) -> i64 {
        match self {
            Self::Unknown => 0,
            Self::Photo => 1,
            Self::Video => 2,
        }
    }

    pub fn from_code(code: i64) -> Self {
        match code {
            1 => Self::Photo,
            2 => Self::Video,
            _ => Self::Unknown,
        }
    }
}

/// What kind of photo or video an asset is, beyond photo or video. The
/// sync engine decides the bits from iCloud's subtypes and the files; the
/// catalog only stores and filters them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MediaFlags(pub i64);

impl MediaFlags {
    pub const LIVE_PHOTO: Self = Self(1);
    pub const SCREENSHOT: Self = Self(1 << 1);
    pub const PANORAMA: Self = Self(1 << 2);
    pub const SLOW_MOTION: Self = Self(1 << 3);
    pub const TIME_LAPSE: Self = Self(1 << 4);
    pub const BURST: Self = Self(1 << 5);
    pub const SELFIE: Self = Self(1 << 6);
    pub const PORTRAIT: Self = Self(1 << 7);
    pub const HDR: Self = Self(1 << 8);
    pub const RAW: Self = Self(1 << 9);
    pub const CINEMATIC: Self = Self(1 << 10);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitOr for MediaFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

/// The smart albums: server-side groups computed from an asset's flags.
/// They contain only assets of the library area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartAlbum {
    Favorites,
    Videos,
    LivePhotos,
    Selfies,
    Portraits,
    Screenshots,
    Panoramas,
    SlowMotion,
    TimeLapse,
    Bursts,
    Raw,
}

impl SmartAlbum {
    pub const ALL: &'static [Self] = &[
        Self::Favorites,
        Self::Videos,
        Self::LivePhotos,
        Self::Selfies,
        Self::Portraits,
        Self::Screenshots,
        Self::Panoramas,
        Self::SlowMotion,
        Self::TimeLapse,
        Self::Bursts,
        Self::Raw,
    ];

    pub(crate) fn flag(self) -> Option<MediaFlags> {
        Some(match self {
            Self::Favorites | Self::Videos => return None,
            Self::LivePhotos => MediaFlags::LIVE_PHOTO,
            Self::Selfies => MediaFlags::SELFIE,
            Self::Portraits => MediaFlags::PORTRAIT,
            Self::Screenshots => MediaFlags::SCREENSHOT,
            Self::Panoramas => MediaFlags::PANORAMA,
            Self::SlowMotion => MediaFlags::SLOW_MOTION,
            Self::TimeLapse => MediaFlags::TIME_LAPSE,
            Self::Bursts => MediaFlags::BURST,
            Self::Raw => MediaFlags::RAW,
        })
    }
}

/// How often and how late to try again after a failure: exponential
/// backoff from `base_delay_ms`, capped at `max_delay_ms`, giving up after
/// `max_attempts` attempts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: i64,
    pub base_delay_ms: i64,
    pub max_delay_ms: i64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 8,
            base_delay_ms: 30_000,
            max_delay_ms: 6 * 3_600_000,
        }
    }
}

impl RetryPolicy {
    /// The wait before the next try, after `attempts` failed ones.
    pub fn delay(&self, attempts: i64) -> i64 {
        let shift = u32::try_from(attempts.clamp(1, 32) - 1).unwrap_or(31);
        self.base_delay_ms
            .saturating_mul(1_i64 << shift)
            .min(self.max_delay_ms)
            .max(0)
    }
}

/// Reads a word column into an enum.
pub(crate) fn parse_word<T>(word: &str, parse: fn(&str) -> Result<T>) -> rusqlite::Result<T> {
    parse(word).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip() {
        for k in FileKind::ALL {
            assert_eq!(FileKind::parse(k.as_str()).unwrap(), *k);
        }
        for s in TokenScope::ALL {
            assert_eq!(TokenScope::parse(s.as_str()).unwrap(), *s);
        }
        assert!(Role::parse("root").is_err());
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        let p = RetryPolicy {
            max_attempts: 5,
            base_delay_ms: 1000,
            max_delay_ms: 5000,
        };
        assert_eq!(p.delay(1), 1000);
        assert_eq!(p.delay(2), 2000);
        assert_eq!(p.delay(3), 4000);
        assert_eq!(p.delay(4), 5000);
        assert_eq!(p.delay(60), 5000);
    }

    #[test]
    fn areas_and_states_round_trip() {
        for a in [Area::Library, Area::Hidden, Area::Trash] {
            assert_eq!(Area::from_code(a.code()), a);
        }
        for st in [
            IcloudState::Present,
            IcloudState::RecentlyDeleted,
            IcloudState::Gone,
        ] {
            assert_eq!(IcloudState::from_code(st.code()), st);
        }
        assert_eq!(Area::of(true), Area::Hidden);
        let p = VaultPolicy::default();
        assert_eq!(p.mirror_before(10 * DAY_MS), None);
        assert_eq!(p.purge_before(40 * DAY_MS), 10 * DAY_MS);
        let m = VaultPolicy {
            mode: VaultMode::Mirror,
            mirror_after_days: 2,
            trash_days: 7,
        };
        assert_eq!(m.mirror_before(10 * DAY_MS), Some(8 * DAY_MS));
    }
}
