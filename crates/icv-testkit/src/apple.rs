//! A stand-in for Apple's sign-in service (idmsa: SRP, the code on the
//! trusted devices, trust, escrow) and the account login and session check
//! of iCloud's setup service, as far as icloud-vault uses them.
//!
//! Modelled on what a real account did (the steps, status codes, headers
//! and cookies of the first sign-in, the session reuse through
//! `/validate`, a sign-in with only the trust token):
//! * `signin/init` answers 200 with `iteration`, `salt`, `protocol`
//!   (`s2k_fo`), `b` and an opaque `c`, and hands out `scnt` and
//!   `X-Apple-ID-Session-Id`, which the client echoes;
//! * `signin/complete` answers 409 `{"authType":"hsa2"}` with a session
//!   token when a second factor is due, 200 when a valid trust token was
//!   offered, 401 for a wrong password, 403 with service error `-20209` for
//!   a locked account;
//! * `PUT verify/trusteddevice/securitycode` answers 202 with
//!   `trustedDeviceCount` and `securityCode`; the code it "shows" replaces
//!   any earlier one; `POST` with the code answers 204 and a new session
//!   token, or service error `-21669` for a wrong code;
//! * `2sv/trust` answers 204 with `X-Apple-TwoSV-Trust-Token`;
//! * `accountLogin` answers with `dsInfo`, `hsaTrustedBrowser`,
//!   `hsaChallengeRequired`, `iCDPEnabled` and `webservices.ckdatabasews`,
//!   and sets `X-APPLE-WEBAUTH-TOKEN` only for a trusted session;
//!   `/validate` answers the same for a live web session and 421
//!   otherwise, renewing the cookie.
//!
//! Assumed (not seen on a real account): the escrow exchange (from
//! another client's notes: SRP with an empty account name, `k` sent back);
//! a wrong code and an expired code looking the same (`-21669`); the code
//! living 300 s (the `speedbump-token` cookie's `Max-Age`); the shape of
//! the security-key answer (`fsaChallenge`, `keyNames`); a code request on
//! an account without trusted devices answering `trustedDeviceCount: 0`;
//! throttling as 503 with `Retry-After`; an account locking after a number
//! of wrong passwords. Cookies are host-only, because the stand-in serves
//! idmsa, setup and CloudKit from one loopback address (a real `Domain`
//! attribute would not match it).

use std::collections::{HashMap, VecDeque};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use icv_icloud::srp::Protocol;
use icv_icloud::srp::server::{Exchange, Verifier};
use serde_json::{Value, json};

/// An Apple ID the stand-in knows.
#[derive(Debug, Clone)]
pub struct AppleAccount {
    pub apple_id: String,
    pub password: String,
    pub dsid: String,
    /// Trusted devices that can show a code; 0: codes only by text message.
    pub trusted_devices: i64,
    /// Signs in with a security key (FIDO), which icloud-vault does not do.
    pub security_keys: bool,
    /// Advanced Data Protection.
    pub adp: bool,
    /// "Access iCloud Data on the Web".
    pub web_access: bool,
    /// Needs an action at icloud.com first (new terms).
    pub repair_needed: bool,
    /// Locked for security reasons.
    pub locked: bool,
    /// Locks after this many wrong passwords in a row.
    pub lock_after: Option<u32>,
    /// Asks for the escrow proof after a sign-in with a trust token.
    pub escrow_with_trust: bool,
    /// Asks for the escrow proof after the code.
    pub escrow_after_code: bool,
    /// Belongs to the other realm (accountLogin names `domainToUse`).
    pub other_realm: bool,
}

impl AppleAccount {
    pub fn new(apple_id: &str, password: &str) -> Self {
        Self {
            apple_id: apple_id.to_owned(),
            password: password.to_owned(),
            dsid: format!("{}", 10_000_000 + apple_id.len() as u64 * 7919),
            trusted_devices: 2,
            security_keys: false,
            adp: false,
            web_access: true,
            repair_needed: false,
            locked: false,
            lock_after: None,
            escrow_with_trust: false,
            escrow_after_code: false,
            other_realm: false,
        }
    }
}

/// What happened to one Apple ID, for assertions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppleStats {
    /// `signin/init` calls (each one is an SRP attempt).
    pub sign_ins: u32,
    pub wrong_passwords: u32,
    pub codes_sent: u32,
    pub codes_submitted: u32,
    pub wrong_codes: u32,
    pub escrows: u32,
    pub trusts: u32,
    pub account_logins: u32,
    pub validations: u32,
}

/// The steps of the sign-in service, for faults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthStep {
    SignInInit,
    SignInComplete,
    CodeRequest,
    CodeSubmit,
    Trust,
    AccountLogin,
    Validate,
}

/// A fault for the next request to a step.
#[derive(Debug, Clone)]
pub enum AuthFault {
    /// HTTP 503 with `Retry-After`.
    Throttled(u64),
    /// Any status with an empty JSON body.
    Status(u16),
    /// Any status with one service error code (and a made-up message).
    ServiceError(u16, String),
}

struct Pending {
    apple_id: String,
    account_name: String,
    exchange: Exchange,
    session: String,
    escrow: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Password right; the code is due.
    NeedsCode,
    /// Password right and code right (or a trust token): trust may follow.
    Verified,
    /// Waiting for the escrow proof, then `Verified` (and trusted when
    /// `trusted_after_escrow`).
    Escrow,
}

struct IdSession {
    apple_id: String,
    stage: Stage,
    trusted_after_escrow: bool,
    /// The code the devices show and when it was made (seconds).
    code: Option<(String, i64)>,
    /// Which code this is, counting every code made: the newest is the
    /// one the devices show (several can be made within a second).
    code_order: u64,
}

struct Token {
    apple_id: String,
    /// The second factor (or a trust token) was passed.
    verified: bool,
    /// The session is trusted (trust token given out, or used).
    trusted: bool,
}

/// The stand-in's state.
pub struct Identity {
    /// `/validate` needs the cookie that `accountLogin` set. Off: any
    /// session validates (the engine's tests start from an empty one).
    pub strict: bool,
    accounts: HashMap<String, AppleAccount>,
    verifiers: HashMap<String, Verifier>,
    pending: HashMap<String, Pending>,
    /// The client's `A` of each pending exchange, by `c`.
    client_public: HashMap<String, String>,
    sessions: HashMap<String, IdSession>,
    tokens: HashMap<String, Token>,
    /// Trust token → (Apple ID, expiry in seconds).
    trust: HashMap<String, (String, i64)>,
    /// `X-APPLE-WEBAUTH-TOKEN` value → (Apple ID, expiry in seconds).
    web: HashMap<String, (String, i64)>,
    stats: HashMap<String, AppleStats>,
    wrong_in_row: HashMap<String, u32>,
    faults: VecDeque<(AuthStep, AuthFault)>,
    /// Seconds a code stays valid.
    pub code_lifetime: i64,
    /// Seconds a trust token stays valid.
    pub trust_lifetime: i64,
    /// Seconds a web session stays valid without use.
    pub web_lifetime: i64,
    /// The code the devices show, always the same (a stand-in run by
    /// hand); a random one each time when unset.
    pub fixed_code: Option<String>,
    /// Codes made so far.
    codes_made: u64,
}

impl Default for Identity {
    fn default() -> Self {
        Self {
            strict: false,
            accounts: HashMap::new(),
            verifiers: HashMap::new(),
            pending: HashMap::new(),
            client_public: HashMap::new(),
            sessions: HashMap::new(),
            tokens: HashMap::new(),
            trust: HashMap::new(),
            web: HashMap::new(),
            stats: HashMap::new(),
            wrong_in_row: HashMap::new(),
            faults: VecDeque::new(),
            code_lifetime: 300,
            trust_lifetime: 30 * 86_400,
            web_lifetime: 30 * 86_400,
            fixed_code: None,
            codes_made: 0,
        }
    }
}

/// A response of the stand-in: status, headers, JSON body (or none).
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Option<Value>,
}

impl Answer {
    fn json(status: u16, body: Value) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Some(body),
        }
    }

    fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: None,
        }
    }

    fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    fn service_error(status: u16, code: &str, message: &str) -> Self {
        Self::json(
            status,
            json!({"serviceErrors": [{"code": code, "message": message, "suppressDismissal": false}]}),
        )
    }
}

fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("random bytes");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn random_code() -> String {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).expect("random bytes");
    format!("{:06}", u32::from_le_bytes(b) % 1_000_000)
}

/// The request's parts the stand-in looks at.
pub struct Asked<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: &'a hyper::HeaderMap,
    pub body: &'a Value,
    pub now: i64,
    /// The stand-in's own address, for the CloudKit URL.
    pub base: &'a str,
}

impl Asked<'_> {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    fn cookie(&self, name: &str) -> Option<String> {
        for h in self.headers.get_all("cookie") {
            let Ok(text) = h.to_str() else { continue };
            for pair in text.split(';') {
                if let Some((k, v)) = pair.trim().split_once('=')
                    && k.trim() == name
                {
                    return Some(v.trim().to_owned());
                }
            }
        }
        None
    }
}

impl Identity {
    pub fn add_account(&mut self, account: AppleAccount) {
        let key = account.apple_id.to_lowercase();
        let mut salt = [0u8; 16];
        getrandom::fill(&mut salt).expect("random bytes");
        let v = Verifier::new(&account.password, Protocol::S2kFo, &salt, 1000)
            .expect("a verifier for the stand-in");
        self.verifiers.insert(key.clone(), v);
        self.accounts.insert(key, account);
    }

    pub fn account_mut(&mut self, apple_id: &str) -> Option<&mut AppleAccount> {
        self.accounts.get_mut(&apple_id.to_lowercase())
    }

    /// Changes the password (a new verifier).
    pub fn set_password(&mut self, apple_id: &str, password: &str) {
        if let Some(mut a) = self.accounts.get(&apple_id.to_lowercase()).cloned() {
            a.password = password.to_owned();
            self.add_account(a);
        }
    }

    pub fn stats(&self, apple_id: &str) -> AppleStats {
        self.stats
            .get(&apple_id.to_lowercase())
            .cloned()
            .unwrap_or_default()
    }

    /// The code the Apple ID's devices show now, if any.
    pub fn current_code(&self, apple_id: &str) -> Option<String> {
        let key = apple_id.to_lowercase();
        self.sessions
            .values()
            .filter(|s| s.apple_id == key && s.code.is_some())
            .max_by_key(|s| s.code_order)
            .and_then(|s| s.code.as_ref())
            .map(|(c, _)| c.clone())
    }

    /// Makes every code of the Apple ID `seconds` older.
    pub fn age_codes(&mut self, apple_id: &str, seconds: i64) {
        let key = apple_id.to_lowercase();
        for s in self.sessions.values_mut().filter(|s| s.apple_id == key) {
            if let Some((_, at)) = s.code.as_mut() {
                *at -= seconds;
            }
        }
    }

    /// Ends the Apple ID's web sessions (as after a long idle time).
    pub fn expire_web_sessions(&mut self, apple_id: &str) {
        let key = apple_id.to_lowercase();
        self.web.retain(|_, (a, _)| *a != key);
    }

    /// Ends the Apple ID's trust tokens.
    pub fn expire_trust(&mut self, apple_id: &str) {
        let key = apple_id.to_lowercase();
        self.trust.retain(|_, (a, _)| *a != key);
    }

    pub fn fail_next(&mut self, step: AuthStep, fault: AuthFault) {
        self.faults.push_back((step, fault));
    }

    fn take_fault(&mut self, step: AuthStep) -> Option<AuthFault> {
        let i = self.faults.iter().position(|(s, _)| *s == step)?;
        self.faults.remove(i).map(|(_, f)| f)
    }

    fn stat(&mut self, apple_id: &str) -> &mut AppleStats {
        self.stats.entry(apple_id.to_owned()).or_default()
    }

    /// Answers a request for the sign-in or setup service, or `None` when
    /// the path is not one of theirs.
    pub fn handle(&mut self, q: &Asked<'_>) -> Option<Answer> {
        let p = q.path;
        let step = if p.ends_with("/appleauth/auth/signin/init") {
            AuthStep::SignInInit
        } else if p.ends_with("/appleauth/auth/signin/complete") {
            AuthStep::SignInComplete
        } else if p.ends_with("/appleauth/auth/verify/trusteddevice/securitycode") {
            if q.method == "PUT" {
                AuthStep::CodeRequest
            } else {
                AuthStep::CodeSubmit
            }
        } else if p.ends_with("/appleauth/auth/2sv/trust") {
            AuthStep::Trust
        } else if p.ends_with("/setup/ws/1/accountLogin") {
            AuthStep::AccountLogin
        } else if p.ends_with("/setup/ws/1/validate") && self.strict {
            AuthStep::Validate
        } else if p.ends_with("/appleauth/auth/escrow/init") {
            return Some(self.escrow_init(q));
        } else if p.ends_with("/appleauth/auth/escrow/complete") {
            return Some(self.escrow_complete(q));
        } else if p.ends_with("/appleauth/auth") {
            return Some(Answer::json(
                200,
                json!({"securityCode": {"length": 6}, "trustedPhoneNumbers": []}),
            ));
        } else {
            return None;
        };
        if let Some(f) = self.take_fault(step) {
            return Some(match f {
                AuthFault::Throttled(s) => Answer::json(503, json!({"serviceErrors": []}))
                    .header("retry-after", s.to_string()),
                AuthFault::Status(s) => Answer::json(s, json!({})),
                AuthFault::ServiceError(s, code) => {
                    Answer::service_error(s, &code, "A made-up message.")
                }
            });
        }
        Some(match step {
            AuthStep::SignInInit => self.signin_init(q),
            AuthStep::SignInComplete => self.signin_complete(q),
            AuthStep::CodeRequest => self.code_request(q),
            AuthStep::CodeSubmit => self.code_submit(q),
            AuthStep::Trust => self.trust(q),
            AuthStep::AccountLogin => self.account_login(q),
            AuthStep::Validate => self.validate(q),
        })
    }

    fn session<'a>(&'a mut self, q: &Asked<'_>) -> Option<(&'a str, &'a mut IdSession)> {
        let id = q.header("x-apple-id-session-id")?;
        self.sessions.get_mut_with_key(id)
    }

    fn signin_init(&mut self, q: &Asked<'_>) -> Answer {
        let name = q.body["accountName"].as_str().unwrap_or("").to_owned();
        let key = name.to_lowercase();
        self.stat(&key).sign_ins += 1;
        // An unknown Apple ID gets a verifier no password matches.
        let verifier = match self.verifiers.get(&key) {
            Some(v) => v.clone(),
            None => Verifier::new(&random_hex(16), Protocol::S2kFo, b"unknown", 1000)
                .expect("a verifier"),
        };
        let Ok(exchange) = Exchange::new(&verifier) else {
            return Answer::empty(500);
        };
        let c = format!("c-{}", random_hex(8));
        let session = random_hex(16);
        let answer = Answer::json(
            200,
            json!({
                "iteration": verifier.iterations,
                "salt": B64.encode(&verifier.salt),
                "protocol": "s2k_fo",
                "b": exchange.public_ephemeral(),
                "c": c,
            }),
        )
        .header("scnt", random_hex(8))
        .header("x-apple-id-session-id", session.clone())
        .header(
            "set-cookie",
            format!("aasp={}; Path=/; HttpOnly", random_hex(8)),
        );
        let a = q.body["a"].as_str().unwrap_or("").to_owned();
        self.client_public.insert(c.clone(), a);
        self.pending.insert(
            c,
            Pending {
                apple_id: key,
                account_name: name,
                exchange,
                session,
                escrow: false,
            },
        );
        answer
    }

    fn signin_complete(&mut self, q: &Asked<'_>) -> Answer {
        let c = match &q.body["c"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let Some(p) = self.pending.remove(&c).filter(|p| !p.escrow) else {
            return Answer::json(400, json!({"serviceErrors": [{"code": "-20201"}]}));
        };
        let key = p.apple_id.clone();
        let Some(account) = self.accounts.get(&key).cloned() else {
            self.stat(&key).wrong_passwords += 1;
            return Answer::json(401, json!({"serviceErrors": [{"code": "-20101"}]}));
        };
        if account.locked {
            return Answer::service_error(
                403,
                "-20209",
                "This Apple Account has been locked for security reasons.",
            );
        }
        let m1 = q.body["m1"].as_str().unwrap_or("");
        let a_sent = self.client_public.remove(&c).unwrap_or_default();
        if p.exchange.verify(&p.account_name, &a_sent, m1).is_none() {
            self.stat(&key).wrong_passwords += 1;
            let n = {
                let n = self.wrong_in_row.entry(key.clone()).or_insert(0);
                *n += 1;
                *n
            };
            if account.lock_after.is_some_and(|l| n >= l)
                && let Some(a) = self.accounts.get_mut(&key)
            {
                a.locked = true;
            }
            return Answer::json(401, json!({"serviceErrors": [{"code": "-20101"}]}));
        }
        self.wrong_in_row.remove(&key);
        let token = random_hex(24);
        let now = q.now;
        let trusted = q.body["trustTokens"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|t| {
                self.trust
                    .get(t)
                    .is_some_and(|(a, exp)| *a == key && *exp > now)
            });
        let session = p.session.clone();
        if trusted {
            if account.escrow_with_trust {
                self.sessions.insert(
                    session,
                    IdSession {
                        apple_id: key.clone(),
                        stage: Stage::Escrow,
                        trusted_after_escrow: true,
                        code: None,
                        code_order: 0,
                    },
                );
                self.tokens.insert(
                    token.clone(),
                    Token {
                        apple_id: key,
                        verified: false,
                        trusted: false,
                    },
                );
                return Answer::json(409, json!({"authType": "hsa2"}))
                    .header("x-apple-session-token", token)
                    .header("x-apple-edp", "1");
            }
            self.tokens.insert(
                token.clone(),
                Token {
                    apple_id: key.clone(),
                    verified: true,
                    trusted: true,
                },
            );
            self.sessions.insert(
                session,
                IdSession {
                    apple_id: key,
                    stage: Stage::Verified,
                    trusted_after_escrow: false,
                    code: None,
                    code_order: 0,
                },
            );
            return Answer::json(200, json!({"authType": "hsa2"}))
                .header("x-apple-session-token", token)
                .header("x-apple-id-account-country", "USA");
        }
        if account.security_keys {
            return Answer::json(
                409,
                json!({"authType": "hsa2", "fsaChallenge": {"challenge": "x", "keyHandles": ["k"], "rpId": "apple.com"}, "keyNames": ["Key"]}),
            )
            .header("x-apple-session-token", token);
        }
        self.sessions.insert(
            session,
            IdSession {
                apple_id: key.clone(),
                stage: Stage::NeedsCode,
                trusted_after_escrow: false,
                code: None,
                code_order: 0,
            },
        );
        self.tokens.insert(
            token.clone(),
            Token {
                apple_id: key,
                verified: false,
                trusted: false,
            },
        );
        Answer::json(409, json!({"authType": "hsa2"}))
            .header("x-apple-session-token", token)
            .header("x-apple-twosv-trust-eligible", "true")
            .header("x-apple-id-account-country", "USA")
    }

    fn code_request(&mut self, q: &Asked<'_>) -> Answer {
        let now = q.now;
        let Some((_, s)) = self.session(q) else {
            return Answer::json(403, json!({}));
        };
        if s.stage != Stage::NeedsCode {
            return Answer::json(403, json!({}));
        }
        let key = s.apple_id.clone();
        let devices = self.accounts.get(&key).map_or(0, |a| a.trusted_devices);
        if devices > 0 {
            let code = self.fixed_code.clone().unwrap_or_else(random_code);
            self.codes_made += 1;
            let order = self.codes_made;
            if let Some((_, s)) = self.session(q) {
                s.code = Some((code, now));
                s.code_order = order;
            }
        }
        self.stat(&key).codes_sent += 1;
        Answer::json(
            202,
            json!({
                "trustedDeviceCount": devices,
                "securityCode": {"length": 6, "tooManyCodesSent": false, "tooManyCodesValidated": false,
                                 "securityCodeLocked": false, "securityCodeCooldown": false},
            }),
        )
        .header("set-cookie", "speedbump-token=x; Path=/; Max-Age=300")
    }

    fn code_submit(&mut self, q: &Asked<'_>) -> Answer {
        let now = q.now;
        let lifetime = self.code_lifetime;
        let sent = q
            .body
            .pointer("/securityCode/code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let Some((_, s)) = self.session(q) else {
            return Answer::json(403, json!({}));
        };
        let key = s.apple_id.clone();
        let right = s.stage == Stage::NeedsCode
            && s.code
                .as_ref()
                .is_some_and(|(c, at)| *c == sent && now - at <= lifetime);
        if !right {
            self.stat(&key).codes_submitted += 1;
            self.stat(&key).wrong_codes += 1;
            return Answer::json(
                400,
                json!({"service_errors": [{"code": "-21669", "message": "Incorrect verification code."}], "hasError": true}),
            );
        }
        let escrow = self.accounts.get(&key).is_some_and(|a| a.escrow_after_code);
        if let Some((_, s)) = self.session(q) {
            s.code = None;
            s.stage = if escrow {
                Stage::Escrow
            } else {
                Stage::Verified
            };
        }
        self.stat(&key).codes_submitted += 1;
        let token = random_hex(32);
        self.tokens.insert(
            token.clone(),
            Token {
                apple_id: key,
                verified: !escrow,
                trusted: false,
            },
        );
        let mut a = Answer::empty(204).header("x-apple-session-token", token);
        if escrow {
            a = a.header("x-apple-edp", "1");
        }
        a.header("set-cookie", "speedbump-token=; Path=/; Max-Age=0")
    }

    fn trust(&mut self, q: &Asked<'_>) -> Answer {
        let now = q.now;
        let lifetime = self.trust_lifetime;
        let Some((_, s)) = self.session(q) else {
            return Answer::json(403, json!({}));
        };
        if s.stage != Stage::Verified {
            return Answer::json(403, json!({}));
        }
        let key = s.apple_id.clone();
        self.stat(&key).trusts += 1;
        let trust = random_hex(48);
        self.trust
            .insert(trust.clone(), (key.clone(), now + lifetime));
        let token = random_hex(32);
        self.tokens.insert(
            token.clone(),
            Token {
                apple_id: key,
                verified: true,
                trusted: true,
            },
        );
        Answer::empty(204)
            .header("x-apple-twosv-trust-token", trust.clone())
            .header("x-apple-session-token", token)
            .header(
                "set-cookie",
                format!("DES{}={trust}; Path=/; Max-Age={lifetime}", &trust[..8]),
            )
    }

    fn escrow_init(&mut self, q: &Asked<'_>) -> Answer {
        let Some((id, s)) = self.session(q) else {
            return Answer::json(403, json!({}));
        };
        if s.stage != Stage::Escrow {
            return Answer::json(403, json!({}));
        }
        let key = s.apple_id.clone();
        let session = id.to_owned();
        let Some(v) = self.verifiers.get(&key).cloned() else {
            return Answer::json(403, json!({}));
        };
        let Ok(exchange) = Exchange::new(&v) else {
            return Answer::empty(500);
        };
        let c = format!("e-{}", random_hex(8));
        let a = q.body["a"].as_str().unwrap_or("").to_owned();
        self.client_public.insert(c.clone(), a);
        let answer = Answer::json(
            200,
            json!({"iteration": v.iterations, "salt": B64.encode(&v.salt), "protocol": "s2k_fo",
                   "b": exchange.public_ephemeral(), "c": c}),
        );
        self.pending.insert(
            c,
            Pending {
                apple_id: key,
                account_name: String::new(),
                exchange,
                session,
                escrow: true,
            },
        );
        answer
    }

    fn escrow_complete(&mut self, q: &Asked<'_>) -> Answer {
        let c = q.body["c"].as_str().unwrap_or("").to_owned();
        let Some(p) = self.pending.remove(&c) else {
            return Answer::json(400, json!({}));
        };
        let a_sent = self.client_public.remove(&c).unwrap_or_default();
        let m1 = q.body["m1"].as_str().unwrap_or("");
        let k = q.body["k"].as_str().unwrap_or("");
        let ok = p.escrow
            && p.exchange
                .verify("", &a_sent, m1)
                .is_some_and(|acc| acc.session_key == k);
        let key = p.apple_id.clone();
        self.stat(&key).escrows += 1;
        if !ok {
            return Answer::json(401, json!({"serviceErrors": [{"code": "-20101"}]}));
        }
        let trusted = match self.sessions.get_mut(&p.session) {
            Some(s) => {
                s.stage = Stage::Verified;
                s.trusted_after_escrow
            }
            None => return Answer::json(403, json!({})),
        };
        let token = random_hex(32);
        self.tokens.insert(
            token.clone(),
            Token {
                apple_id: key,
                verified: true,
                trusted,
            },
        );
        Answer::json(200, json!({})).header("x-apple-session-token", token)
    }

    fn login_body(&self, account: &AppleAccount, trusted: bool, base: &str) -> Value {
        let mut body = json!({
            "dsInfo": {"dsid": account.dsid, "hsaVersion": 2, "isWebAccessAllowed": account.web_access,
                       "hasICloudQualifyingDevice": true},
            "hsaChallengeRequired": !trusted,
            "hsaTrustedBrowser": trusted,
            "iCDPEnabled": account.adp,
            "isRepairNeeded": account.repair_needed,
            "isExtendedLogin": true,
            "webservices": {
                "ckdatabasews": {"url": base, "status": "active", "pcsRequired": true},
                "drivews": {"url": format!("{base}/drivews"), "status": "active", "pcsRequired": true},
                "docws": {"url": format!("{base}/docws"), "status": "active", "pcsRequired": true},
                "sharedstreams": {"url": format!("{base}{}", crate::shared_albums::SERVICE_PATH), "status": "active"},
            },
        });
        if account.other_realm {
            body["domainToUse"] = json!("iCloud.com.cn");
        }
        body
    }

    fn web_cookie(&mut self, apple_id: &str, now: i64) -> String {
        let v = format!("\"v=2:t={}\"", random_hex(16));
        self.web
            .insert(v.clone(), (apple_id.to_owned(), now + self.web_lifetime));
        format!(
            "X-APPLE-WEBAUTH-TOKEN={v}; Path=/; Max-Age={}; HttpOnly",
            self.web_lifetime
        )
    }

    fn account_login(&mut self, q: &Asked<'_>) -> Answer {
        let token = q.body["dsWebAuthToken"].as_str().unwrap_or("");
        let Some(t) = self.tokens.get(token) else {
            return Answer::json(421, json!({}));
        };
        let key = t.apple_id.clone();
        let trusted = t.verified && t.trusted;
        let Some(account) = self.accounts.get(&key).cloned() else {
            return Answer::json(421, json!({}));
        };
        self.stat(&key).account_logins += 1;
        let body = self.login_body(&account, trusted, q.base);
        let mut a = Answer::json(200, body).header(
            "set-cookie",
            "X-APPLE-WEBAUTH-USER=\"v=1:s=0\"; Path=/; Max-Age=2592000",
        );
        if trusted && !account.repair_needed {
            let cookie = self.web_cookie(&key, q.now);
            a = a.header("set-cookie", cookie);
        }
        a
    }

    fn validate(&mut self, q: &Asked<'_>) -> Answer {
        let now = q.now;
        let found = q
            .cookie("X-APPLE-WEBAUTH-TOKEN")
            .and_then(|c| self.web.get(&c).cloned().map(|v| (c, v)));
        let Some((cookie, (key, expires))) = found else {
            return Answer::json(421, json!({}));
        };
        if expires <= now {
            self.web.remove(&cookie);
            return Answer::json(421, json!({}));
        }
        let Some(account) = self.accounts.get(&key).cloned() else {
            return Answer::json(421, json!({}));
        };
        self.stat(&key).validations += 1;
        // The old cookie value keeps working until it expires; a fresh
        // one is issued, as Apple renews the cookies.
        let renewed = self.web_cookie(&key, now);
        Answer::json(200, self.login_body(&account, true, q.base)).header("set-cookie", renewed)
    }
}

trait GetWithKey<V> {
    fn get_mut_with_key(&mut self, k: &str) -> Option<(&str, &mut V)>;
}

impl<V> GetWithKey<V> for HashMap<String, V> {
    fn get_mut_with_key(&mut self, k: &str) -> Option<(&str, &mut V)> {
        self.iter_mut()
            .find(|(key, _)| key.as_str() == k)
            .map(|(k, v)| (k.as_str(), v))
    }
}
