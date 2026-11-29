//! Who is in a photo: the `faces` field of a `CPLAsset`.
//!
//! On an account without Advanced Data Protection the field arrives in
//! clear (base64 in the JSON) as a protocol buffers message, the face
//! analysis of the photo. Only what the user confirmed or named on a device
//! is synced: each device detects and groups faces itself. An empty field
//! means no faces.
//!
//! The message, by field number (wire type in brackets):
//!
//! - 1 the analysis finished (varint);
//! - 2 a face (message, repeated); 3 a pet's face, in the same form (none
//!   seen yet); 4 is read as torsos and skipped;
//! - in a face: 1 the person, the record name of a `CPLPerson` (string);
//!   2, 3, 4 the centre and the size (doubles); 5 its state, bits for a face
//!   the user placed and for the person's key face (varint); 6 people the
//!   user said it is not (strings, repeated); 7 how the name was given
//!   (varint); 8 the kind of detection (varint); 9 to 12 the body around
//!   it: centre and size (doubles).
//!
//! Positions are fractions of the picture as shown (upright, the version
//! the analysis ran on), measured from its bottom-left corner; the size is
//! the side of a square, a fraction of the picture's longer side. Fields
//! not listed here are skipped, so a newer form of the message still reads.

use std::fmt;

/// The faces of a photo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FaceAnalysis {
    /// Field 1.
    pub finished: Option<bool>,
    /// Field 2: people's faces.
    pub faces: Vec<Face>,
    /// Field 3: pets' faces.
    pub pets: Vec<Face>,
}

/// One face, as the analysis gives it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Face {
    /// The `CPLPerson` it is (field 1).
    pub person: Option<String>,
    /// Centre, from the left (field 2).
    pub center_x: Option<f64>,
    /// Centre, from the bottom (field 3).
    pub center_y: Option<f64>,
    /// Side of the face's square, a fraction of the longer side (field 4).
    pub size: Option<f64>,
    /// Bits: placed by the user, the person's key face (field 5).
    pub state: Option<u64>,
    /// People the user said it is not (field 6).
    pub rejected: Vec<String>,
    /// How its name was given (field 7).
    pub name_source: Option<u64>,
    /// The kind of detection (field 8).
    pub detection_type: Option<u64>,
    /// The body around it: centre x, centre y, width, height (fields 9-12).
    pub body: Option<[f64; 4]>,
}

impl Face {
    /// The face's square as a box in fractions of a picture `width` ×
    /// `height` as shown, from its top-left corner, cut to the picture:
    /// `(x, y, width, height)`. `None` without a usable centre and size.
    pub fn shown_box(&self, width: f64, height: f64) -> Option<(f64, f64, f64, f64)> {
        let (cx, cy, size) = (self.center_x?, self.center_y?, self.size?);
        shown_box(cx, cy, size, width, height)
    }
}

/// See [`Face::shown_box`].
pub fn shown_box(
    center_x: f64,
    center_y: f64,
    size: f64,
    width: f64,
    height: f64,
) -> Option<(f64, f64, f64, f64)> {
    if !(width > 0.0 && height > 0.0 && size > 0.0) {
        return None;
    }
    let longer = width.max(height);
    let w = size * longer / width;
    let h = size * longer / height;
    let left = center_x - w / 2.0;
    let top = (1.0 - center_y) - h / 2.0;
    let x0 = left.clamp(0.0, 1.0);
    let y0 = top.clamp(0.0, 1.0);
    let x1 = (left + w).clamp(0.0, 1.0);
    let y1 = (top + h).clamp(0.0, 1.0);
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
}

/// Why the field could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacesError(&'static str);

impl fmt::Display for FacesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unreadable face analysis: {}", self.0)
    }
}

impl std::error::Error for FacesError {}

/// One field of a message.
enum Value<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32,
}

struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, at: 0 }
    }

    fn varint(&mut self) -> Result<u64, FacesError> {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self
                .buf
                .get(self.at)
                .ok_or(FacesError("a number runs past the end"))?;
            self.at += 1;
            out |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(out);
            }
        }
        Err(FacesError("a number is too long"))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], FacesError> {
        let end = self
            .at
            .checked_add(n)
            .filter(|e| *e <= self.buf.len())
            .ok_or(FacesError("a field runs past the end"))?;
        let out = &self.buf[self.at..end];
        self.at = end;
        Ok(out)
    }

    /// The next field, or `None` at the end.
    fn next(&mut self) -> Result<Option<(u64, Value<'a>)>, FacesError> {
        if self.at >= self.buf.len() {
            return Ok(None);
        }
        let key = self.varint()?;
        let number = key >> 3;
        if number == 0 {
            return Err(FacesError("field number 0"));
        }
        let value = match key & 7 {
            0 => Value::Varint(self.varint()?),
            1 => {
                let b = self.take(8)?;
                let mut a = [0u8; 8];
                a.copy_from_slice(b);
                Value::Fixed64(u64::from_le_bytes(a))
            }
            2 => {
                let n = usize::try_from(self.varint()?)
                    .map_err(|_| FacesError("a field is too long"))?;
                Value::Bytes(self.take(n)?)
            }
            5 => {
                self.take(4)?;
                Value::Fixed32
            }
            _ => return Err(FacesError("an unknown wire type")),
        };
        Ok(Some((number, value)))
    }
}

/// A double within 0 to 1 (a little over is cut back: a face at an edge).
fn fraction(v: u64) -> Option<f64> {
    let f = f64::from_bits(v);
    (f.is_finite() && (-0.5..=1.5).contains(&f)).then_some(f)
}

fn text(b: &[u8]) -> Result<String, FacesError> {
    String::from_utf8(b.to_vec()).map_err(|_| FacesError("a name is not text"))
}

fn face(buf: &[u8]) -> Result<Face, FacesError> {
    let mut f = Face::default();
    let mut body = [None; 4];
    let mut r = Reader::new(buf);
    while let Some((number, value)) = r.next()? {
        match (number, value) {
            (1, Value::Bytes(b)) => f.person = Some(text(b)?).filter(|s| !s.is_empty()),
            (2, Value::Fixed64(v)) => f.center_x = fraction(v),
            (3, Value::Fixed64(v)) => f.center_y = fraction(v),
            (4, Value::Fixed64(v)) => f.size = fraction(v).filter(|s| *s > 0.0),
            (5, Value::Varint(v)) => f.state = Some(v),
            (6, Value::Bytes(b)) => f.rejected.push(text(b)?),
            (7, Value::Varint(v)) => f.name_source = Some(v),
            (8, Value::Varint(v)) => f.detection_type = Some(v),
            (n @ 9..=12, Value::Fixed64(v)) => body[(n - 9) as usize] = fraction(v),
            _ => {}
        }
    }
    if let [Some(a), Some(b), Some(c), Some(d)] = body {
        f.body = Some([a, b, c, d]);
    }
    Ok(f)
}

/// Reads the face analysis of a photo (the decoded bytes of `faces`).
pub fn parse(bytes: &[u8]) -> Result<FaceAnalysis, FacesError> {
    let mut out = FaceAnalysis::default();
    let mut r = Reader::new(bytes);
    while let Some((number, value)) = r.next()? {
        match (number, value) {
            (1, Value::Varint(v)) => out.finished = Some(v != 0),
            (2, Value::Bytes(b)) => out.faces.push(face(b)?),
            (3, Value::Bytes(b)) => out.pets.push(face(b)?),
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds made-up messages for tests.
    #[derive(Default)]
    pub(crate) struct Writer(pub Vec<u8>);

    impl Writer {
        fn varint(&mut self, mut v: u64) {
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                if v == 0 {
                    self.0.push(b);
                    return;
                }
                self.0.push(b | 0x80);
            }
        }
        pub(crate) fn int(mut self, field: u64, v: u64) -> Self {
            self.varint(field << 3);
            self.varint(v);
            self
        }
        pub(crate) fn double(mut self, field: u64, v: f64) -> Self {
            self.varint((field << 3) | 1);
            self.0.extend_from_slice(&v.to_bits().to_le_bytes());
            self
        }
        pub(crate) fn bytes(mut self, field: u64, b: &[u8]) -> Self {
            self.varint((field << 3) | 2);
            self.varint(b.len() as u64);
            self.0.extend_from_slice(b);
            self
        }
        pub(crate) fn fixed32(mut self, field: u64) -> Self {
            self.varint((field << 3) | 5);
            self.0.extend_from_slice(&[1, 2, 3, 4]);
            self
        }
    }

    /// A made-up face of `person` at a centre and size.
    pub(crate) fn face_bytes(person: Option<&str>, cx: f64, cy: f64, size: f64) -> Vec<u8> {
        let mut w = Writer::default();
        if let Some(p) = person {
            w = w.bytes(1, p.as_bytes());
        }
        w.double(2, cx).double(3, cy).double(4, size).int(5, 0).0
    }

    #[test]
    fn reads_nothing_from_an_empty_field() {
        assert_eq!(parse(&[]).unwrap(), FaceAnalysis::default());
    }

    #[test]
    fn reads_several_faces_with_everything_they_carry() {
        let first = Writer::default()
            .bytes(1, b"PERSON-A")
            .double(2, 0.25)
            .double(3, 0.75)
            .double(4, 0.1)
            .int(5, 1)
            .int(7, 6)
            .int(8, 1)
            .double(9, 0.3)
            .double(10, 0.5)
            .double(11, 0.4)
            .double(12, 0.6)
            .0;
        let second = Writer::default()
            .double(2, 0.6)
            .double(3, 0.4)
            .double(4, 0.05)
            .bytes(6, b"PERSON-B")
            .bytes(6, b"PERSON-C")
            .0;
        let msg = Writer::default()
            .int(1, 1)
            .bytes(2, &first)
            .bytes(2, &second)
            .0;
        let a = parse(&msg).unwrap();
        assert_eq!(a.finished, Some(true));
        assert_eq!(a.faces.len(), 2);
        let f = &a.faces[0];
        assert_eq!(f.person.as_deref(), Some("PERSON-A"));
        assert_eq!(
            (f.center_x, f.center_y, f.size),
            (Some(0.25), Some(0.75), Some(0.1))
        );
        assert_eq!(
            (f.state, f.name_source, f.detection_type),
            (Some(1), Some(6), Some(1))
        );
        assert_eq!(f.body, Some([0.3, 0.5, 0.4, 0.6]));
        // A face the user said is neither of two people, and is nobody yet.
        let g = &a.faces[1];
        assert_eq!(g.person, None);
        assert_eq!(g.rejected, ["PERSON-B", "PERSON-C"]);
        assert_eq!(g.body, None);
    }

    #[test]
    fn reads_pets_apart_and_skips_what_it_does_not_know() {
        let pet = face_bytes(Some("PET-1"), 0.5, 0.5, 0.2);
        let mut with_unknown = face_bytes(Some("PERSON-A"), 0.1, 0.9, 0.05);
        with_unknown.extend(
            Writer::default()
                .int(40, 7)
                .bytes(41, b"later")
                .fixed32(42)
                .double(43, 2.0)
                .0,
        );
        let msg = Writer::default()
            .bytes(2, &with_unknown)
            .bytes(3, &pet)
            .bytes(4, b"\x0a\x00")
            .int(99, 3)
            .0;
        let a = parse(&msg).unwrap();
        assert_eq!(a.faces.len(), 1);
        assert_eq!(a.faces[0].person.as_deref(), Some("PERSON-A"));
        assert_eq!(a.pets.len(), 1);
        assert_eq!(a.pets[0].person.as_deref(), Some("PET-1"));
    }

    #[test]
    fn refuses_a_cut_message_and_garbage() {
        let msg = Writer::default()
            .bytes(2, &face_bytes(Some("PERSON-A"), 0.5, 0.5, 0.1))
            .0;
        assert!(parse(&msg[..msg.len() - 3]).is_err());
        assert!(parse(&[0x07]).is_err());
        assert!(parse(&[0xff; 12]).is_err());
        // A name that is not text.
        let bad = Writer::default()
            .bytes(2, &Writer::default().bytes(1, &[0xff, 0xfe]).0)
            .0;
        assert!(parse(&bad).is_err());
    }

    #[test]
    fn leaves_out_positions_that_are_not_fractions() {
        let f = Writer::default()
            .double(2, f64::NAN)
            .double(3, 7.0)
            .double(4, -0.2)
            .0;
        let a = parse(&Writer::default().bytes(2, &f).0).unwrap();
        assert_eq!(
            (a.faces[0].center_x, a.faces[0].center_y, a.faces[0].size),
            (None, None, None)
        );
        assert_eq!(a.faces[0].shown_box(100.0, 100.0), None);
    }

    #[test]
    fn places_a_square_from_the_bottom_left_on_the_longer_side() {
        // A landscape picture 4:3: the square is 0.2 of the width wide and
        // 0.2 × 4/3 of the height tall, centred a quarter from the left
        // and a quarter from the bottom.
        let (x, y, w, h) = shown_box(0.25, 0.25, 0.2, 4000.0, 3000.0).unwrap();
        assert!((w - 0.2).abs() < 1e-9);
        assert!((h - 0.2 * 4.0 / 3.0).abs() < 1e-9);
        assert!((x - 0.15).abs() < 1e-9);
        assert!((y - (0.75 - h / 2.0)).abs() < 1e-9);
        // In portrait the same face is taller than wide in fractions the other way.
        let (_, _, w, h) = shown_box(0.5, 0.5, 0.2, 3000.0, 4000.0).unwrap();
        assert!((w - 0.2 * 4.0 / 3.0).abs() < 1e-9);
        assert!((h - 0.2).abs() < 1e-9);
        // At an edge it is cut to the picture.
        let (x, y, w, h) = shown_box(0.02, 0.98, 0.1, 1000.0, 1000.0).unwrap();
        assert_eq!((x, y), (0.0, 0.0));
        assert!((w - 0.07).abs() < 1e-9 && (h - 0.07).abs() < 1e-9);
        assert_eq!(shown_box(0.5, 0.5, 0.1, 0.0, 100.0), None);
    }
}
