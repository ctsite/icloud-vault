//! Test support shared by the crates of icloud-vault: a stand-in for
//! iCloud's web services on a loopback port ([`icloud::Fake`]), with
//! Apple's sign-in service ([`apple`]), iCloud Drive ([`drive`]) and shared
//! albums ([`shared_albums`]) on the same address, and a server
//! that records what is sent to it ([`capture`]), and stand-ins for
//! GitHub's releases API ([`github`]), the Docker Engine API
//! ([`docker`]) and the QNAP package's manager ([`qpkg`]), and a software
//! authenticator for passkeys ([`webauthn`]). Nothing here talks to Apple,
//! GitHub or a real Docker.

#![allow(clippy::missing_panics_doc)]

pub mod apple;
pub mod capture;
pub mod collections;
pub mod docker;
pub mod drive;
pub mod github;
pub mod icloud;
pub mod library;
pub mod qpkg;
pub mod shared_albums;
pub mod webauthn;

pub use apple::{AppleAccount, AppleStats, AuthFault, AuthStep};
pub use capture::{Capture, Captured};
pub use collections::{Collection, CollectionItem, CollectionMember};
pub use icloud::*;
