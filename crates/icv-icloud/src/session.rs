//! What has to be kept between runs to resume a signed-in session.
//!
//! Every field is a credential or routing state that Apple hands out; treat
//! the whole value as a secret.

use serde::{Deserialize, Serialize};

use crate::cookies::StoredCookie;

const VERSION: u32 = 1;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SessionState {
    #[serde(default = "version")]
    pub version: u32,
    /// Random id of the current sign-in flow, sent as `X-Apple-OAuth-State`
    /// and `X-Apple-Frame-Id`. A new one is made at every sign-in.
    pub frame_id: Option<String>,
    /// Rotating routing token from idmsa (`scnt`), echoed on the next call.
    pub scnt: Option<String>,
    /// `X-Apple-ID-Session-Id`, echoed on idmsa calls.
    pub session_id: Option<String>,
    /// `X-Apple-Auth-Attributes`, echoed on idmsa calls.
    pub auth_attributes: Option<String>,
    /// `X-Apple-Session-Token`, sent as `dsWebAuthToken` to accountLogin.
    pub session_token: Option<String>,
    /// `X-Apple-TwoSV-Trust-Token`: lets a later sign-in skip 2FA.
    pub trust_token: Option<String>,
    /// `X-Apple-ID-Account-Country`, sent as `accountCountryCode`.
    pub account_country: Option<String>,
    /// The `clientId` the web client sends to CloudKit: a random id that
    /// stays the same for as long as the session is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default)]
    pub cookies: Vec<StoredCookie>,
}

fn version() -> u32 {
    VERSION
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            version: VERSION,
            ..Self::default()
        }
    }

    /// Forgets everything tied to the current session but keeps the trust
    /// token, so the next sign-in starts from SRP without asking for 2FA.
    pub fn reset_keeping_trust(&mut self) {
        *self = Self {
            trust_token: self.trust_token.take(),
            ..Self::new()
        };
    }
}

impl std::fmt::Debug for SessionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn present(v: &Option<String>) -> &'static str {
            if v.is_some() { "<set>" } else { "<none>" }
        }
        f.debug_struct("SessionState")
            .field("version", &self.version)
            .field("frame_id", &self.frame_id)
            .field("scnt", &present(&self.scnt))
            .field("session_id", &present(&self.session_id))
            .field("auth_attributes", &present(&self.auth_attributes))
            .field("session_token", &present(&self.session_token))
            .field("trust_token", &present(&self.trust_token))
            .field("account_country", &self.account_country)
            .field("client_id", &present(&self.client_id))
            .field("cookies", &self.cookies)
            .finish()
    }
}
