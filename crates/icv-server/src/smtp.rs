//! A small SMTP client for the email notification channel: one plain
//! text message to one address, over TLS from the start (`tls`, usually
//! port 465), upgraded with STARTTLS (`starttls`, usually 587), or in the
//! clear (`none`, for a relay in the local network; a password is never
//! sent that way). TLS is rustls with the system's certificate roots.
//!
//! Errors are technical English for the delivery record. They hold the
//! server's reply code and the start of its text, never the password.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

/// How the connection is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// STARTTLS after the greeting; refused when the server does not offer
    /// it.
    StartTls,
    /// TLS from the start.
    Tls,
    /// No TLS.
    None,
}

impl Security {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "starttls" => Some(Self::StartTls),
            "tls" => Some(Self::Tls),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::StartTls => "starttls",
            Self::Tls => "tls",
            Self::None => "none",
        }
    }
}

/// Where and how to send.
pub struct Server<'a> {
    pub host: &'a str,
    pub port: u16,
    pub security: Security,
    pub username: Option<&'a str>,
    pub password: Option<&'a str>,
    /// The sender's address.
    pub from: &'a str,
    /// The time each step may take.
    pub timeout: Duration,
    pub tls: Arc<rustls::ClientConfig>,
}

/// One message.
pub struct Mail<'a> {
    pub to: &'a str,
    /// The name shown beside the sender's address (the instance's name).
    pub from_name: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
}

/// The TLS settings for mail servers: the system's certificate roots.
pub fn tls_config() -> Result<Arc<rustls::ClientConfig>, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(BuilderVerifierExt::with_platform_verifier)
        .map_err(|e| format!("TLS cannot be set up: {e}"))?
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// TLS settings that trust only the given certificates (tests).
pub fn tls_config_with_roots(roots: rustls::RootCertStore) -> Arc<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("the default protocol versions")
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// Whether `addr` looks like an email address we can put in a header and
/// an SMTP command: `local@domain`, no spaces, brackets or line breaks.
pub fn valid_address(addr: &str) -> bool {
    let Some((local, domain)) = addr.rsplit_once('@') else {
        return false;
    };
    addr.len() <= 254
        && !local.is_empty()
        && local.len() <= 64
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && addr
            .chars()
            .all(|c| !c.is_control() && !c.is_whitespace() && !"<>()[]\\,;:\"".contains(c))
        && domain
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '.')
}

/// Whether `host` is a host name or an IP address.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && (host.parse::<std::net::IpAddr>().is_ok()
            || host
                .split('.')
                .all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')))
}

/// A header's text on one line, encoded when it is not plain ASCII.
fn header_text(text: &str) -> String {
    let one_line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if one_line.is_ascii() {
        one_line
    } else {
        format!("=?UTF-8?B?{}?=", STANDARD.encode(one_line.as_bytes()))
    }
}

/// The message as sent after DATA: headers, then the text in base64
/// (which never starts a line with a dot).
pub fn message(from: &str, mail: &Mail<'_>, date: &str, id: &str) -> String {
    let mut out = String::new();
    let name = header_text(mail.from_name);
    out.push_str(&format!("From: {name} <{from}>\r\n"));
    out.push_str(&format!("To: <{}>\r\n", mail.to));
    out.push_str(&format!("Subject: {}\r\n", header_text(mail.subject)));
    out.push_str(&format!("Date: {date}\r\n"));
    out.push_str(&format!("Message-ID: <{id}>\r\n"));
    out.push_str("MIME-Version: 1.0\r\n");
    out.push_str("Content-Type: text/plain; charset=utf-8\r\n");
    out.push_str("Content-Transfer-Encoding: base64\r\n");
    out.push_str("Auto-Submitted: auto-generated\r\n");
    out.push_str("\r\n");
    let text = mail.body.replace("\r\n", "\n").replace('\n', "\r\n");
    let encoded = STANDARD.encode(text.as_bytes());
    for chunk in encoded.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\r\n");
    }
    out
}

/// The time now as an email's `Date`.
fn date_now() -> String {
    httpdate::fmt_http_date(std::time::SystemTime::now()).replace(" GMT", " +0000")
}

/// A reply: its code and its last line's text.
struct Reply {
    code: u16,
    text: String,
    lines: Vec<String>,
}

fn reply_error(step: &str, r: &Reply) -> String {
    let text: String = r
        .text
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    format!("the mail server answered {} to {step}: {text}", r.code)
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

struct Conn {
    io: BufReader<Box<dyn Stream>>,
    timeout: Duration,
}

impl Conn {
    async fn read_reply(&mut self) -> Result<Reply, String> {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            let n = tokio::time::timeout(self.timeout, self.io.read_line(&mut line))
                .await
                .map_err(|_| "the mail server did not answer in time".to_owned())?
                .map_err(|e| format!("reading from the mail server: {}", e.kind()))?;
            if n == 0 {
                return Err("the mail server closed the connection".into());
            }
            if line.len() > 4096 || lines.len() > 100 {
                return Err("the mail server's answer is too long".into());
            }
            let line = line.trim_end_matches(['\r', '\n']).to_owned();
            let code = line
                .get(..3)
                .and_then(|c| c.parse::<u16>().ok())
                .ok_or_else(|| "the mail server's answer cannot be read".to_owned())?;
            let more = line.as_bytes().get(3) == Some(&b'-');
            let text = line.get(4..).unwrap_or("").to_owned();
            lines.push(text.clone());
            if !more {
                return Ok(Reply { code, text, lines });
            }
        }
    }

    async fn send_line(&mut self, line: &str) -> Result<(), String> {
        let w = self.io.get_mut();
        tokio::time::timeout(self.timeout, async {
            w.write_all(line.as_bytes()).await?;
            w.write_all(b"\r\n").await?;
            w.flush().await
        })
        .await
        .map_err(|_| "the mail server did not take the message in time".to_owned())?
        .map_err(|e| format!("writing to the mail server: {}", e.kind()))
    }

    /// Sends a command and checks the reply's code.
    async fn command(&mut self, line: &str, step: &str, ok: &[u16]) -> Result<Reply, String> {
        self.send_line(line).await?;
        let r = self.read_reply().await?;
        if ok.contains(&r.code) {
            Ok(r)
        } else {
            Err(reply_error(step, &r))
        }
    }
}

async fn tls_wrap(
    stream: Box<dyn Stream>,
    host: &str,
    config: Arc<rustls::ClientConfig>,
    timeout: Duration,
) -> Result<Box<dyn Stream>, String> {
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| "the mail server's name cannot be used for TLS".to_owned())?;
    let connector = tokio_rustls::TlsConnector::from(config);
    let tls = tokio::time::timeout(timeout, connector.connect(name, stream))
        .await
        .map_err(|_| "the TLS handshake with the mail server timed out".to_owned())?
        .map_err(|e| format!("TLS with the mail server failed: {e}"))?;
    Ok(Box::new(tls))
}

fn has(ehlo: &Reply, word: &str) -> bool {
    ehlo.lines.iter().any(|l| {
        l.split_whitespace()
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case(word))
    })
}

fn auth_methods(ehlo: &Reply) -> Vec<String> {
    ehlo.lines
        .iter()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            words
                .next()
                .filter(|w| w.eq_ignore_ascii_case("AUTH"))
                .map(|_| words.map(str::to_ascii_uppercase).collect::<Vec<_>>())
        })
        .flatten()
        .collect()
}

/// Sends one message.
pub async fn send(server: &Server<'_>, mail: &Mail<'_>) -> Result<(), String> {
    if !valid_address(server.from) || !valid_address(mail.to) {
        return Err("an address is not a valid email address".into());
    }
    let tcp = tokio::time::timeout(
        server.timeout,
        TcpStream::connect((server.host, server.port)),
    )
    .await
    .map_err(|_| "the mail server could not be reached in time".to_owned())?
    .map_err(|e| format!("the mail server could not be reached: {}", e.kind()))?;
    let mut stream: Box<dyn Stream> = Box::new(tcp);
    if server.security == Security::Tls {
        stream = tls_wrap(stream, server.host, server.tls.clone(), server.timeout).await?;
    }
    let mut c = Conn {
        io: BufReader::new(stream),
        timeout: server.timeout,
    };
    let greeting = c.read_reply().await?;
    if greeting.code != 220 {
        return Err(reply_error("the connection", &greeting));
    }
    let ehlo_line = "EHLO icloud-vault";
    let mut ehlo = c.command(ehlo_line, "EHLO", &[250]).await?;
    if server.security == Security::StartTls {
        if !has(&ehlo, "STARTTLS") {
            return Err("the mail server does not offer STARTTLS".into());
        }
        c.command("STARTTLS", "STARTTLS", &[220]).await?;
        // Nothing read before the handshake may be used after it.
        let inner = c.io.into_inner();
        let tls = tls_wrap(inner, server.host, server.tls.clone(), server.timeout).await?;
        c = Conn {
            io: BufReader::new(tls),
            timeout: server.timeout,
        };
        ehlo = c.command(ehlo_line, "EHLO", &[250]).await?;
    }
    if let (Some(user), Some(password)) = (
        server.username.filter(|u| !u.is_empty()),
        server.password.filter(|p| !p.is_empty()),
    ) {
        if server.security == Security::None {
            return Err("a password is sent only over TLS; choose STARTTLS or TLS".into());
        }
        let methods = auth_methods(&ehlo);
        if methods.iter().any(|m| m == "PLAIN") {
            let token = zeroize::Zeroizing::new(STANDARD.encode(format!("\0{user}\0{password}")));
            c.command(&format!("AUTH PLAIN {}", token.as_str()), "AUTH", &[235])
                .await?;
        } else if methods.iter().any(|m| m == "LOGIN") {
            c.command("AUTH LOGIN", "AUTH", &[334]).await?;
            c.command(&STANDARD.encode(user), "AUTH", &[334]).await?;
            let p = zeroize::Zeroizing::new(STANDARD.encode(password));
            c.command(p.as_str(), "AUTH", &[235]).await?;
        } else {
            return Err(
                "the mail server offers no sign-in this client knows (PLAIN, LOGIN)".into(),
            );
        }
    }
    c.command(&format!("MAIL FROM:<{}>", server.from), "MAIL FROM", &[250])
        .await?;
    c.command(&format!("RCPT TO:<{}>", mail.to), "RCPT TO", &[250, 251])
        .await?;
    c.command("DATA", "DATA", &[354]).await?;
    let domain = server.from.rsplit_once('@').map_or("localhost", |(_, d)| d);
    let id = format!("{}@{domain}", crate::util::random_alphanumeric(24));
    let text = message(server.from, mail, &date_now(), &id);
    // The text ends with CRLF; the lone dot ends the message.
    c.send_line(text.trim_end_matches("\r\n")).await?;
    c.command(".", "the message", &[250]).await?;
    let _ = c.command("QUIT", "QUIT", &[221]).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_hosts_and_headers() {
        assert!(valid_address("ann@example.com"));
        assert!(valid_address("first.last+tag@mail.example.co.uk"));
        for bad in [
            "",
            "ann",
            "ann@localhost",
            "a b@example.com",
            "ann@example.com\r\nBcc: x@y.z",
            "<ann@example.com>",
            "ann@.example.com",
        ] {
            assert!(!valid_address(bad), "{bad:?}");
        }
        assert!(valid_host("smtp.example.com") && valid_host("192.168.1.5"));
        assert!(!valid_host("smtp example") && !valid_host("") && !valid_host("a..b"));
        assert_eq!(header_text("Plain"), "Plain");
        assert_eq!(header_text("Two\r\nlines"), "Two  lines");
        assert!(header_text("Caf\u{e9} \u{5df2}\u{65b0}\u{589e}").starts_with("=?UTF-8?B?"));
    }

    #[test]
    fn messages_have_safe_headers_and_base64_text() {
        let m = message(
            "vault@example.com",
            &Mail {
                to: "ann@example.com",
                from_name: "Vault for iCloud",
                subject: "A passkey was added\r\nBcc: evil@example.com",
                body: "Line one\n.\nLine three",
            },
            "Fri, 27 Nov 2026 08:00:00 +0000",
            "id@example.com",
        );
        let (head, body) = m.split_once("\r\n\r\n").unwrap();
        assert!(!head.contains("\r\nBcc:"));
        assert!(head.contains("Subject: A passkey was added  Bcc: evil@example.com"));
        assert!(head.contains("From: Vault for iCloud <vault@example.com>"));
        let text = STANDARD
            .decode(body.replace("\r\n", ""))
            .map(|b| String::from_utf8(b).unwrap())
            .unwrap();
        assert_eq!(text, "Line one\r\n.\r\nLine three");
        assert!(body.lines().all(|l| !l.starts_with('.')));
    }
}
