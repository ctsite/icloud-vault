//! The little CBOR (RFC 8949) WebAuthn needs: the attestation object, the
//! attested credential's COSE key, and authenticator extensions.
//!
//! Strict on purpose: definite lengths only (authenticators write
//! canonical CBOR), no tags, a bounded depth, every length checked against
//! what is left, and no duplicate map keys. Anything else is refused as
//! malformed rather than guessed at.

/// A decoded CBOR item.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A non-negative integer.
    Uint(u64),
    /// A negative integer, `-1 - n`.
    Nint(u64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    /// Entries in the order written.
    Map(Vec<(Value, Value)>),
    Bool(bool),
    Null,
    Undefined,
    /// Floating-point numbers are skipped over, not read.
    Float,
}

impl Value {
    /// The value as an integer, if it is one that fits.
    pub fn as_int(&self) -> Option<i64> {
        match *self {
            Self::Uint(n) => i64::try_from(n).ok(),
            Self::Nint(n) => i64::try_from(n).ok().map(|n| -1 - n),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The entry of a map whose key is the integer `key`.
    pub fn get_int(&self, key: i64) -> Option<&Value> {
        match self {
            Self::Map(m) => m
                .iter()
                .find(|(k, _)| k.as_int() == Some(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// The entry of a map whose key is the text `key`.
    pub fn get_text(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Map(m) => m
                .iter()
                .find(|(k, _)| k.as_text() == Some(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Malformed or unsupported CBOR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

const MAX_DEPTH: usize = 8;
const MAX_ITEMS: usize = 4096;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    items: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, Malformed> {
        let b = *self.bytes.get(self.at).ok_or(Malformed)?;
        self.at += 1;
        Ok(b)
    }

    fn take(&mut self, n: u64) -> Result<&[u8], Malformed> {
        let n = usize::try_from(n).map_err(|_| Malformed)?;
        let end = self.at.checked_add(n).ok_or(Malformed)?;
        let out = self.bytes.get(self.at..end).ok_or(Malformed)?;
        self.at = end;
        Ok(out)
    }

    /// The argument of a head: the value, or a length.
    fn argument(&mut self, info: u8) -> Result<u64, Malformed> {
        Ok(match info {
            0..=23 => u64::from(info),
            24 => u64::from(self.byte()?),
            25 => u64::from(u16::from_be_bytes(
                self.take(2)?.try_into().map_err(|_| Malformed)?,
            )),
            26 => u64::from(u32::from_be_bytes(
                self.take(4)?.try_into().map_err(|_| Malformed)?,
            )),
            27 => u64::from_be_bytes(self.take(8)?.try_into().map_err(|_| Malformed)?),
            // 28-30 are reserved; 31 is an indefinite length.
            _ => return Err(Malformed),
        })
    }

    /// A count of items still to read must fit in what is left (each item
    /// is at least one byte), which bounds every allocation.
    fn count(&self, n: u64, per_item: u64) -> Result<usize, Malformed> {
        let left = (self.bytes.len() - self.at) as u64;
        if n.saturating_mul(per_item) > left {
            return Err(Malformed);
        }
        usize::try_from(n).map_err(|_| Malformed)
    }

    fn item(&mut self, depth: usize) -> Result<Value, Malformed> {
        if depth > MAX_DEPTH {
            return Err(Malformed);
        }
        self.items += 1;
        if self.items > MAX_ITEMS {
            return Err(Malformed);
        }
        let head = self.byte()?;
        let (major, info) = (head >> 5, head & 0x1f);
        Ok(match major {
            0 => Value::Uint(self.argument(info)?),
            1 => Value::Nint(self.argument(info)?),
            2 => {
                let n = self.argument(info)?;
                Value::Bytes(self.take(n)?.to_vec())
            }
            3 => {
                let n = self.argument(info)?;
                let t = std::str::from_utf8(self.take(n)?).map_err(|_| Malformed)?;
                Value::Text(t.to_owned())
            }
            4 => {
                let n = self.argument(info)?;
                let n = self.count(n, 1)?;
                let mut out = Vec::with_capacity(n);
                for _ in 0..n {
                    out.push(self.item(depth + 1)?);
                }
                Value::Array(out)
            }
            5 => {
                let n = self.argument(info)?;
                let n = self.count(n, 2)?;
                let mut out: Vec<(Value, Value)> = Vec::with_capacity(n);
                for _ in 0..n {
                    let k = self.item(depth + 1)?;
                    if !matches!(k, Value::Uint(_) | Value::Nint(_) | Value::Text(_))
                        || out.iter().any(|(seen, _)| *seen == k)
                    {
                        return Err(Malformed);
                    }
                    let v = self.item(depth + 1)?;
                    out.push((k, v));
                }
                Value::Map(out)
            }
            // Tags are not used by WebAuthn.
            6 => return Err(Malformed),
            _ => match info {
                20 => Value::Bool(false),
                21 => Value::Bool(true),
                22 => Value::Null,
                23 => Value::Undefined,
                25 => {
                    self.take(2)?;
                    Value::Float
                }
                26 => {
                    self.take(4)?;
                    Value::Float
                }
                27 => {
                    self.take(8)?;
                    Value::Float
                }
                _ => return Err(Malformed),
            },
        })
    }
}

/// Decodes one item at the start of `bytes`; returns it and the bytes it
/// took.
pub fn decode_prefix(bytes: &[u8]) -> Result<(Value, usize), Malformed> {
    let mut r = Reader {
        bytes,
        at: 0,
        items: 0,
    };
    let v = r.item(0)?;
    Ok((v, r.at))
}

/// Decodes `bytes`, which must hold exactly one item.
pub fn decode(bytes: &[u8]) -> Result<Value, Malformed> {
    let (v, used) = decode_prefix(bytes)?;
    if used == bytes.len() {
        Ok(v)
    } else {
        Err(Malformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn reads_the_items_webauthn_uses() {
        // RFC 8949 appendix A examples.
        assert_eq!(decode(&hex("00")).unwrap(), Value::Uint(0));
        assert_eq!(decode(&hex("1903e8")).unwrap(), Value::Uint(1000));
        assert_eq!(
            decode(&hex("1bffffffffffffffff")).unwrap(),
            Value::Uint(u64::MAX)
        );
        assert_eq!(decode(&hex("20")).unwrap().as_int(), Some(-1));
        assert_eq!(decode(&hex("390100")).unwrap().as_int(), Some(-257));
        assert_eq!(
            decode(&hex("4401020304")).unwrap(),
            Value::Bytes(vec![1, 2, 3, 4])
        );
        assert_eq!(
            decode(&hex("6449455446")).unwrap(),
            Value::Text("IETF".into())
        );
        assert_eq!(
            decode(&hex("83010203")).unwrap(),
            Value::Array(vec![Value::Uint(1), Value::Uint(2), Value::Uint(3)])
        );
        let m = decode(&hex("a26161016162820203")).unwrap();
        assert_eq!(m.get_text("a"), Some(&Value::Uint(1)));
        assert_eq!(decode(&hex("f5")).unwrap(), Value::Bool(true));
        assert_eq!(decode(&hex("f6")).unwrap(), Value::Null);
        assert_eq!(decode(&hex("fb3ff199999999999a")).unwrap(), Value::Float);
        // A prefix and what follows it.
        assert_eq!(decode_prefix(&hex("0102")).unwrap(), (Value::Uint(1), 1));
    }

    #[test]
    fn refuses_what_it_does_not_trust() {
        for bad in [
            "",                   // nothing
            "18",                 // argument cut off
            "5f42010243030405ff", // indefinite byte string
            "9fff",               // indefinite array
            "c11a514b67b0",       // a tag
            "45010203",           // shorter than it says
            "a2616101616102",     // a duplicate key
            "a1f601",             // a key that is not an integer or text
            "62c328",             // text that is not UTF-8
            "9b00000000ffffffff", // an array longer than the input
            "fc",                 // a reserved simple value
            "0001",               // trailing bytes
        ] {
            assert_eq!(decode(&hex(bad)), Err(Malformed), "{bad}");
        }
        // Too deep.
        let deep = "81".repeat(20) + "00";
        assert_eq!(decode(&hex(&deep)), Err(Malformed));
    }

    /// Random input never panics.
    #[test]
    fn survives_noise() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let len = usize::try_from(next() % 40).unwrap();
            let bytes: Vec<u8> = (0..len).map(|_| next().to_le_bytes()[0]).collect();
            let _ = decode(&bytes);
        }
    }
}
