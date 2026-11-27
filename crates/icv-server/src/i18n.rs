//! Sentences the server words itself: notifications sent to external
//! channels (ntfy), in the recipient's language at the time they are sent.
//!
//! Everything else the server says leaves as an English message key with
//! its arguments, for the website to translate. Messages that go out
//! through a channel never reach the website, so the server keeps its own
//! copy of their translations (`locales/zh-TW.json`), keyed by the same
//! English text. A test keeps that copy complete and in step with the
//! website's own translation file where both have a sentence. The copy is
//! small and built into the program, so the server needs nothing from the
//! website's sources to build.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{Map, Value};

/// The server's own translations, by language.
const ZH_TW: &str = include_str!("../locales/zh-TW.json");

fn zh_tw() -> &'static HashMap<String, String> {
    static T: OnceLock<HashMap<String, String>> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(ZH_TW).unwrap_or_default())
}

/// The languages the server can word messages in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    ZhTw,
}

impl Lang {
    /// From a language tag (a user's choice, or the instance default):
    /// any Chinese written in traditional characters, as the website does.
    pub fn of(tag: Option<&str>) -> Self {
        let Some(t) = tag else { return Self::En };
        let t = t.to_ascii_lowercase();
        if t.starts_with("zh")
            && (t.contains("hant")
                || t.ends_with("-tw")
                || t.ends_with("-hk")
                || t.ends_with("-mo")
                || t == "zh")
        {
            Self::ZhTw
        } else {
            Self::En
        }
    }

    /// The language's tag.
    pub fn tag(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhTw => "zh-TW",
        }
    }
}

/// The English keys the server has a Traditional Chinese text for.
pub fn zh_tw_keys() -> impl Iterator<Item = &'static str> {
    zh_tw().keys().map(String::as_str)
}

/// The text of `key` in `lang` (the English key when there is no
/// translation).
pub fn translate(lang: Lang, key: &str) -> &str {
    match lang {
        Lang::En => key,
        Lang::ZhTw => zh_tw().get(key).map_or(key, String::as_str),
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0x3040..=0x30FF | 0xF900..=0xFAFF)
}

fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// A size in bytes for people: `2.1 GB`.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

/// A value for a placeholder: `…Bytes` as a size, `…At` as a date (UTC),
/// numbers with thousands separators.
fn value_text(name: &str, v: &Value) -> String {
    if name.ends_with("Bytes")
        && let Some(n) = v.as_u64()
    {
        return size(n);
    }
    if name.ends_with("At") {
        let ms = v.as_i64().or_else(|| v.as_str().and_then(parse_rfc3339_ms));
        if let Some(ms) = ms {
            let t = crate::util::rfc3339(ms);
            return format!("{} {} UTC", &t[..10], &t[11..16]);
        }
    }
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_i64().map_or_else(|| n.to_string(), thousands),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn parse_rfc3339_ms(s: &str) -> Option<i64> {
    // `YYYY-MM-DDTHH:MM:SS[.mmm]Z`, as the server writes them.
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[10] != b'T' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, mi, se) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let days = icv_catalog::time::days_from_civil(
        i32::try_from(y).ok()?,
        u32::try_from(mo).ok()?,
        u32::try_from(d).ok()?,
    );
    Some(((days * 24 + h) * 60 + mi) * 60_000 + se * 1000)
}

/// Fills a message's placeholders. In Chinese, a value that starts or
/// ends with a Latin letter or a digit is set apart from the characters
/// around it by a space (as the website does).
pub fn fill(lang: Lang, text: &str, args: &Map<String, Value>) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else {
            break;
        };
        let name = &rest[start + 1..start + end];
        let before = &rest[..start];
        out.push_str(before);
        let value = args
            .get(name)
            .map_or_else(|| format!("{{{name}}}"), |v| value_text(name, v));
        let after = &rest[start + end + 1..];
        if lang == Lang::ZhTw {
            let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
            if out.chars().last().is_some_and(is_cjk) && latin(value.chars().next()) {
                out.push(' ');
            }
            out.push_str(&value);
            if after.chars().next().is_some_and(is_cjk) && latin(value.chars().last()) {
                out.push(' ');
            }
        } else {
            out.push_str(&value);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A notification's title and body in `lang`.
pub fn render(
    lang: Lang,
    title: &str,
    body: Option<&str>,
    args: &Map<String, Value>,
) -> (String, Option<String>) {
    (
        fill(lang, translate(lang, title), args),
        body.map(|b| fill(lang, translate(lang, b), args)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_and_filling_in() {
        assert_eq!(Lang::of(Some("zh-TW")), Lang::ZhTw);
        assert_eq!(Lang::of(Some("zh-Hant-HK")), Lang::ZhTw);
        assert_eq!(Lang::of(Some("zh-CN")), Lang::En);
        assert_eq!(Lang::of(Some("en")), Lang::En);
        assert_eq!(Lang::of(None), Lang::En);
        let args: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "account": "Ming's iCloud", "added": 1240, "updated": 3, "freeBytes": 2_100_000_000u64,
        }))
        .unwrap();
        let (t, b) = render(
            Lang::ZhTw,
            "{account} finished syncing",
            Some("{added} added, {updated} updated."),
            &args,
        );
        // Latin values are set apart from the Chinese around them.
        let title = translate(Lang::ZhTw, "{account} finished syncing");
        assert_ne!(title, "{account} finished syncing");
        assert_eq!(t, title.replace("{account}", "Ming's iCloud "));
        let body = translate(Lang::ZhTw, "{added} added, {updated} updated.");
        assert_eq!(
            b.as_deref(),
            Some(
                body.replace("{added}", " 1,240 ")
                    .replace("{updated}", " 3 ")
                    .as_str()
            )
        );
        let (t, _) = render(Lang::En, "{account} finished syncing", None, &args);
        assert_eq!(t, "Ming's iCloud finished syncing");
        assert_eq!(
            fill(Lang::En, "Only {freeBytes} left", &args),
            "Only 2.1 GB left"
        );
        assert_eq!(translate(Lang::ZhTw, "not translated"), "not translated");
        assert_eq!(
            parse_rfc3339_ms("1970-01-02T00:00:01.000Z"),
            Some(86_401_000)
        );
    }
}
