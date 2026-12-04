//! Client for Apple ID sign-in and the iCloud web services that
//! icloud-vault uses. Apple publishes no API for these; the requests follow
//! what the icloud.com web client sends.

pub mod auth;
pub mod cookies;
pub mod drive;
pub mod photos;
pub mod session;
pub mod shared_albums;
pub mod srp;

pub use auth::{
    AccountLogin, AuthClient, AuthError, CodeOutcome, CodeRequest, Realm, SignInOutcome,
};
pub use session::SessionState;
