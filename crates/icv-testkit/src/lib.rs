//! Test support shared by the crates of icloud-vault: a stand-in for
//! iCloud's web services on a loopback port ([`icloud::Fake`]), with
//! Apple's sign-in service ([`apple`]) on the same address, and a server
//! that records what is sent to it ([`capture`]). Nothing here talks to
//! Apple.

#![allow(clippy::missing_panics_doc)]

pub mod apple;
pub mod capture;
pub mod icloud;

pub use apple::{AppleAccount, AppleStats, AuthFault, AuthStep};
pub use capture::{Capture, Captured};
pub use icloud::*;
