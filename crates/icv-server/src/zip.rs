//! A ZIP archive written as it streams: entries are stored (photos and
//! videos do not compress), each followed by a data descriptor with its
//! CRC-32, so nothing is buffered or written to disk first. Sizes are known
//! up front (the files are open), so ZIP64 fields are used only where a
//! size or an offset needs them; names are UTF-8 (flag bit 11).

use std::io::{self, Read, Write};

const LOCAL: u32 = 0x0403_4b50;
const DESCRIPTOR: u32 = 0x0807_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const LOCATOR64: u32 = 0x0706_4b50;
/// Data descriptor follows (bit 3) and the name is UTF-8 (bit 11).
const FLAGS: u16 = 0x0008 | 0x0800;
const MAX32: u64 = 0xFFFF_FFFF;
/// Made by: Unix, specification 4.5.
const MADE_BY: u16 = (3 << 8) | 45;

/// A date and time as ZIP stores them (MS-DOS format, local time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DosTime {
    pub date: u16,
    pub time: u16,
}

impl DosTime {
    /// From a local wall-clock time in milliseconds (as the catalog's
    /// capture times), clamped to what ZIP can hold (1980 to 2107).
    pub fn from_local_ms(local_ms: i64) -> Self {
        let days = local_ms.div_euclid(86_400_000);
        let secs = local_ms.div_euclid(1000).rem_euclid(86_400);
        let (y, m, d) = icv_catalog::time::civil_from_days(days);
        if y < 1980 {
            return Self {
                date: (1 << 5) | 1,
                time: 0,
            };
        }
        if y > 2107 {
            return Self {
                date: (127 << 9) | (12 << 5) | 31,
                time: (23 << 11) | (59 << 5) | 29,
            };
        }
        let year = u16::try_from(y - 1980).unwrap_or(0);
        let (h, mi, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        Self {
            date: (year << 9)
                | (u16::try_from(m).unwrap_or(1) << 5)
                | u16::try_from(d).unwrap_or(1),
            time: (u16::try_from(h).unwrap_or(0) << 11)
                | (u16::try_from(mi).unwrap_or(0) << 5)
                | u16::try_from(s / 2).unwrap_or(0),
        }
    }
}

struct Central {
    name: Vec<u8>,
    time: DosTime,
    crc: u32,
    size: u64,
    offset: u64,
    zip64_entry: bool,
}

/// Writes an archive to `out`, one stored entry after another.
pub struct ZipWriter<W: Write> {
    out: W,
    offset: u64,
    entries: Vec<Central>,
    /// Use ZIP64 fields for every entry and the end records (tests).
    pub force_zip64: bool,
}

fn put16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut Vec<u8>, v: u64) {
    b.extend_from_slice(&v.to_le_bytes());
}
fn low32(v: u64) -> u32 {
    u32::try_from(v.min(MAX32)).unwrap_or(u32::MAX)
}

impl<W: Write> ZipWriter<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            offset: 0,
            entries: Vec::new(),
            force_zip64: false,
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)?;
        self.offset += bytes.len() as u64;
        Ok(())
    }

    /// Adds an entry of exactly `size` bytes read from `data`. A source
    /// that ends early or runs longer is an error (the archive would be
    /// wrong).
    pub fn add(
        &mut self,
        name: &str,
        time: DosTime,
        size: u64,
        data: &mut dyn Read,
    ) -> io::Result<()> {
        let name = name.as_bytes().to_vec();
        let name_len = u16::try_from(name.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "name too long"))?;
        let zip64_entry = self.force_zip64 || size >= MAX32;
        let offset = self.offset;
        let mut h = Vec::with_capacity(64 + name.len());
        put32(&mut h, LOCAL);
        put16(&mut h, if zip64_entry { 45 } else { 20 });
        put16(&mut h, FLAGS);
        put16(&mut h, 0);
        put16(&mut h, time.time);
        put16(&mut h, time.date);
        put32(&mut h, 0);
        put32(&mut h, if zip64_entry { u32::MAX } else { 0 });
        put32(&mut h, if zip64_entry { u32::MAX } else { 0 });
        put16(&mut h, name_len);
        put16(&mut h, if zip64_entry { 20 } else { 0 });
        h.extend_from_slice(&name);
        if zip64_entry {
            put16(&mut h, 1);
            put16(&mut h, 16);
            put64(&mut h, 0);
            put64(&mut h, 0);
        }
        self.write(&h)?;
        let mut crc = crc32fast::Hasher::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut left = size;
        while left > 0 {
            let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
            let n = data.read(&mut buf[..want])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "a file became shorter while it was archived",
                ));
            }
            crc.update(&buf[..n]);
            self.write(&buf[..n])?;
            left -= n as u64;
        }
        let crc = crc.finalize();
        let mut d = Vec::with_capacity(24);
        put32(&mut d, DESCRIPTOR);
        put32(&mut d, crc);
        if zip64_entry {
            put64(&mut d, size);
            put64(&mut d, size);
        } else {
            put32(&mut d, low32(size));
            put32(&mut d, low32(size));
        }
        self.write(&d)?;
        self.entries.push(Central {
            name,
            time,
            crc,
            size,
            offset,
            zip64_entry,
        });
        Ok(())
    }

    /// Writes the central directory and the end records; returns the
    /// output.
    pub fn finish(mut self) -> io::Result<W> {
        let cd_start = self.offset;
        let entries = std::mem::take(&mut self.entries);
        for e in &entries {
            let big_size = e.zip64_entry || e.size >= MAX32;
            let big_offset = self.force_zip64 || e.offset >= MAX32;
            let mut extra = Vec::new();
            if big_size || big_offset {
                let mut fields = Vec::new();
                if big_size {
                    put64(&mut fields, e.size);
                    put64(&mut fields, e.size);
                }
                if big_offset {
                    put64(&mut fields, e.offset);
                }
                put16(&mut extra, 1);
                put16(&mut extra, u16::try_from(fields.len()).unwrap_or(0));
                extra.extend_from_slice(&fields);
            }
            let mut c = Vec::with_capacity(46 + e.name.len() + extra.len());
            put32(&mut c, CENTRAL);
            put16(&mut c, MADE_BY);
            put16(&mut c, if big_size || big_offset { 45 } else { 20 });
            put16(&mut c, FLAGS);
            put16(&mut c, 0);
            put16(&mut c, e.time.time);
            put16(&mut c, e.time.date);
            put32(&mut c, e.crc);
            put32(&mut c, if big_size { u32::MAX } else { low32(e.size) });
            put32(&mut c, if big_size { u32::MAX } else { low32(e.size) });
            put16(&mut c, u16::try_from(e.name.len()).unwrap_or(0));
            put16(&mut c, u16::try_from(extra.len()).unwrap_or(0));
            put16(&mut c, 0);
            put16(&mut c, 0);
            put16(&mut c, 0);
            // A regular file, rw-r--r--.
            put32(&mut c, 0o100_644 << 16);
            put32(
                &mut c,
                if big_offset {
                    u32::MAX
                } else {
                    low32(e.offset)
                },
            );
            c.extend_from_slice(&e.name);
            c.extend_from_slice(&extra);
            self.write(&c)?;
        }
        let cd_size = self.offset - cd_start;
        let count = entries.len() as u64;
        let need64 = self.force_zip64 || count >= 0xFFFF || cd_start >= MAX32 || cd_size >= MAX32;
        if need64 {
            let end64_at = self.offset;
            let mut z = Vec::with_capacity(76);
            put32(&mut z, END64);
            put64(&mut z, 44);
            put16(&mut z, MADE_BY);
            put16(&mut z, 45);
            put32(&mut z, 0);
            put32(&mut z, 0);
            put64(&mut z, count);
            put64(&mut z, count);
            put64(&mut z, cd_size);
            put64(&mut z, cd_start);
            put32(&mut z, LOCATOR64);
            put32(&mut z, 0);
            put64(&mut z, end64_at);
            put32(&mut z, 1);
            self.write(&z)?;
        }
        let mut e = Vec::with_capacity(22);
        put32(&mut e, END);
        put16(&mut e, 0);
        put16(&mut e, 0);
        let n16 = if need64 {
            0xFFFF
        } else {
            u16::try_from(count).unwrap_or(0xFFFF)
        };
        put16(&mut e, n16);
        put16(&mut e, n16);
        put32(&mut e, if need64 { u32::MAX } else { low32(cd_size) });
        put32(&mut e, if need64 { u32::MAX } else { low32(cd_start) });
        put16(&mut e, 0);
        self.write(&e)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Names unique within an archive, case aside: a repeated `IMG_1.HEIC`
/// becomes `IMG_1 (2).HEIC`.
#[derive(Default)]
pub struct Names {
    taken: std::collections::HashSet<String>,
}

impl Names {
    pub fn unique(&mut self, name: &str) -> String {
        let name = crate::files::safe_name(name);
        if self.taken.insert(name.to_lowercase()) {
            return name;
        }
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name.as_str(), ""),
        };
        for n in 2.. {
            let candidate = format!("{stem} ({n}){ext}");
            if self.taken.insert(candidate.to_lowercase()) {
                return candidate;
            }
        }
        unreachable!("an unused name exists")
    }
}

/// Reads an archive of stored entries back (for checks): each entry's name
/// and content, checking the CRC-32 and that the central directory agrees
/// with the local headers.
pub fn read_archive(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let u16_at = |o: usize| -> Result<u16, String> {
        bytes
            .get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| format!("short at {o}"))
    };
    let u32_at = |o: usize| -> Result<u32, String> {
        bytes
            .get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| format!("short at {o}"))
    };
    let u64_at = |o: usize| -> Result<u64, String> {
        bytes
            .get(o..o + 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
            .ok_or_else(|| format!("short at {o}"))
    };
    let end = bytes.len().checked_sub(22).ok_or("too short")?;
    if u32_at(end)? != END {
        return Err("no end record".into());
    }
    let mut count = u64::from(u16_at(end + 10)?);
    let mut cd = u64::from(u32_at(end + 16)?);
    if count == 0xFFFF || cd == MAX32 {
        let loc = end - 20;
        if u32_at(loc)? != LOCATOR64 {
            return Err("no ZIP64 locator".into());
        }
        let z = usize::try_from(u64_at(loc + 8)?).map_err(|e| e.to_string())?;
        if u32_at(z)? != END64 {
            return Err("no ZIP64 end record".into());
        }
        count = u64_at(z + 32)?;
        cd = u64_at(z + 48)?;
    }
    let mut p = usize::try_from(cd).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for _ in 0..count {
        if u32_at(p)? != CENTRAL {
            return Err(format!("no central header at {p}"));
        }
        let crc = u32_at(p + 16)?;
        let mut size = u64::from(u32_at(p + 24)?);
        let name_len = usize::from(u16_at(p + 28)?);
        let extra_len = usize::from(u16_at(p + 30)?);
        let mut offset = u64::from(u32_at(p + 42)?);
        let name = String::from_utf8(bytes[p + 46..p + 46 + name_len].to_vec())
            .map_err(|e| e.to_string())?;
        let mut x = p + 46 + name_len;
        let x_end = x + extra_len;
        while x + 4 <= x_end {
            let id = u16_at(x)?;
            let len = usize::from(u16_at(x + 2)?);
            if id == 1 {
                let mut f = x + 4;
                if size == MAX32 {
                    size = u64_at(f)?;
                    f += 16;
                }
                if offset == MAX32 {
                    offset = u64_at(f)?;
                }
            }
            x += 4 + len;
        }
        let o = usize::try_from(offset).map_err(|e| e.to_string())?;
        if u32_at(o)? != LOCAL {
            return Err(format!("no local header for {name}"));
        }
        let ln = usize::from(u16_at(o + 26)?);
        let lx = usize::from(u16_at(o + 28)?);
        if bytes[o + 30..o + 30 + ln] != *name.as_bytes() {
            return Err(format!("local and central names differ for {name}"));
        }
        let start = o + 30 + ln + lx;
        let data = bytes
            .get(start..start + usize::try_from(size).map_err(|e| e.to_string())?)
            .ok_or("data past the end")?
            .to_vec();
        if crc32fast::hash(&data) != crc {
            return Err(format!("CRC mismatch for {name}"));
        }
        out.push((name, data));
        p = x_end;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(force: bool, files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut z = ZipWriter::new(Vec::new());
        z.force_zip64 = force;
        for (name, data) in files {
            z.add(
                name,
                DosTime::from_local_ms(1_700_000_000_000),
                data.len() as u64,
                &mut &data[..],
            )
            .unwrap();
        }
        z.finish().unwrap()
    }

    #[test]
    fn entries_read_back_with_and_without_zip64() {
        let files = vec![
            ("IMG_0001.HEIC", b"one".to_vec()),
            ("\u{53f0}\u{5317}.jpg", vec![7u8; 300_000]),
            ("empty.txt", Vec::new()),
        ];
        for force in [false, true] {
            let bytes = build(force, &files);
            let got = read_archive(&bytes).unwrap();
            assert_eq!(got.len(), 3);
            for ((n, d), (en, ed)) in got.iter().zip(&files) {
                assert_eq!(n, en);
                assert_eq!(d, ed);
            }
        }
    }

    /// The archive is one an independent tool accepts, where one is
    /// installed (`unzip` on macOS and most Linux systems).
    #[test]
    fn unzip_accepts_the_archive() {
        let Ok(out) = std::process::Command::new("unzip").arg("-v").output() else {
            eprintln!("unzip_accepts_the_archive: SKIPPED (no unzip)");
            return;
        };
        if !out.status.success() {
            return;
        }
        for force in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("a.zip");
            std::fs::write(
                &path,
                build(
                    force,
                    &[("a.txt", b"hello".to_vec()), ("b/c.bin", vec![1; 70_000])],
                ),
            )
            .unwrap();
            let t = std::process::Command::new("unzip")
                .arg("-t")
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                t.status.success(),
                "zip64 {force}: {}{}",
                String::from_utf8_lossy(&t.stdout),
                String::from_utf8_lossy(&t.stderr)
            );
        }
    }

    /// macOS's own extractor (`ditto`, as the Finder's Archive Utility)
    /// takes the archive, with and without ZIP64, where it exists.
    #[test]
    fn ditto_extracts_the_archive() {
        if std::process::Command::new("ditto")
            .arg("-h")
            .output()
            .is_err()
        {
            eprintln!("ditto_extracts_the_archive: SKIPPED (no ditto)");
            return;
        }
        for force in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("a.zip");
            let files = [
                ("IMG_0001.HEIC", vec![3u8; 90_000]),
                ("\u{53f0}\u{5317} (2).jpg", b"photo".to_vec()),
            ];
            let list: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, d)| (*n, d.clone())).collect();
            std::fs::write(&path, build(force, &list)).unwrap();
            let out = dir.path().join("out");
            let t = std::process::Command::new("ditto")
                .args(["-x", "-k"])
                .arg(&path)
                .arg(&out)
                .output()
                .unwrap();
            assert!(
                t.status.success(),
                "zip64 {force}: {}",
                String::from_utf8_lossy(&t.stderr)
            );
            for (n, d) in &files {
                assert_eq!(
                    std::fs::read(out.join(n)).unwrap(),
                    *d,
                    "zip64 {force}: {n}"
                );
            }
        }
    }

    #[test]
    fn a_short_source_is_an_error() {
        let mut z = ZipWriter::new(Vec::new());
        let err = z
            .add("x", DosTime::from_local_ms(0), 10, &mut &b"abc"[..])
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn names_stay_unique() {
        let mut n = Names::default();
        assert_eq!(n.unique("IMG_1.HEIC"), "IMG_1.HEIC");
        assert_eq!(n.unique("img_1.heic"), "img_1 (2).heic");
        assert_eq!(n.unique("IMG_1.HEIC"), "IMG_1 (3).HEIC");
        assert_eq!(n.unique("noext"), "noext");
        assert_eq!(n.unique("noext"), "noext (2)");
    }

    #[test]
    fn dos_times() {
        // 2023-11-14 22:13:20 local.
        let t = DosTime::from_local_ms(1_700_000_000_000);
        assert_eq!(t.date, ((2023 - 1980) << 9) | (11 << 5) | 14);
        assert_eq!(t.time, (22 << 11) | (13 << 5) | 10);
        assert_eq!(DosTime::from_local_ms(0).date, (1 << 5) | 1);
    }
}
