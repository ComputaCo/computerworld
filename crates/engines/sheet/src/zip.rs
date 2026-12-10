//! ZIP containers with DEFLATE (RFC 1950/1951), CRC-32 and all, in pure Rust: enough
//! to write Office Open XML and OpenDocument files byte-for-byte reproducibly and to
//! read the ones Excel, Numbers and LibreOffice write.

// ----- CRC-32 -----

const fn crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}
const CRC: [u32; 256] = crc_table();
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c = CRC[((c ^ u32::from(*b)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

// ----- DEFLATE -----

// The raw DEFLATE streams a ZIP entry holds are cw-raster's (the open core), the same compressor its zlib streams
// use: one implementation, and the bytes this module writes are pinned by `real_sheet_files_are_written_to_the_same_bytes`.
use cw_raster::zlib::{deflate, inflate};

// ----- ZIP -----

/// MS-DOS date and time fields for a calendar moment.
pub fn dos_time(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> (u16, u16) {
    let year = year.clamp(1980, 2107) as u16;
    let date = ((year - 1980) << 9) | ((month as u16) << 5) | day as u16;
    let time = ((hour as u16) << 11) | ((minute as u16) << 5) | (second as u16 / 2);
    (date, time)
}
/// A ZIP archive of `(name, bytes)` entries, deflated, all stamped with `(date, time)`.
pub fn write(entries: &[(String, Vec<u8>)], stamp: (u16, u16)) -> Vec<u8> {
    write_with(entries, stamp, false)
}
/// Like [`write`], with the first entry stored uncompressed, as OpenDocument requires
/// of its `mimetype`.
pub fn write_first_stored(entries: &[(String, Vec<u8>)], stamp: (u16, u16)) -> Vec<u8> {
    write_with(entries, stamp, true)
}
fn write_with(entries: &[(String, Vec<u8>)], stamp: (u16, u16), store_first: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (i, (name, data)) in entries.iter().enumerate() {
        let crc = crc32(data);
        let packed = deflate(data);
        let (method, body) = if packed.len() < data.len() && !(store_first && i == 0) {
            (8u16, packed)
        } else {
            (0u16, data.clone())
        };
        let offset = out.len() as u32;
        let header = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes()); // made by
            }
            h.extend_from_slice(&20u16.to_le_bytes()); // needed
            h.extend_from_slice(&0u16.to_le_bytes()); // flags
            h.extend_from_slice(&method.to_le_bytes());
            h.extend_from_slice(&stamp.1.to_le_bytes());
            h.extend_from_slice(&stamp.0.to_le_bytes());
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(body.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // extra
            if central {
                h.extend_from_slice(&0u16.to_le_bytes()); // comment
                h.extend_from_slice(&0u16.to_le_bytes()); // disk
                h.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
                h.extend_from_slice(&0u32.to_le_bytes()); // external attributes
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name.as_bytes());
            h
        };
        out.extend(header(0x0403_4b50, false));
        out.extend_from_slice(&body);
        central.extend(header(0x0201_4b50, true));
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend(central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| "truncated archive".into())
}
fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "truncated archive".into())
}
/// Every entry of a ZIP archive, decompressed and CRC-checked.
pub fn read(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    // The end-of-central-directory record, searched for from the end past any comment.
    let min = bytes.len().saturating_sub(22 + 65_535);
    let eocd = (min..=bytes.len().saturating_sub(22))
        .rev()
        .find(|i| bytes[*i..].starts_with(&0x0605_4b50u32.to_le_bytes()))
        .ok_or("not a ZIP archive")?;
    let count = usize::from(u16_at(bytes, eocd + 10)?);
    let mut at = u32_at(bytes, eocd + 16)? as usize;
    if count == 0xFFFF || at == 0xFFFF_FFFF {
        return Err("ZIP64 archives are not supported".into());
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(bytes, at)? != 0x0201_4b50 {
            return Err("damaged central directory".into());
        }
        let flags = u16_at(bytes, at + 8)?;
        let method = u16_at(bytes, at + 10)?;
        let crc = u32_at(bytes, at + 16)?;
        let packed = u32_at(bytes, at + 20)? as usize;
        let size = u32_at(bytes, at + 24)? as usize;
        let name_len = usize::from(u16_at(bytes, at + 28)?);
        let extra_len = usize::from(u16_at(bytes, at + 30)?);
        let comment_len = usize::from(u16_at(bytes, at + 32)?);
        let local = u32_at(bytes, at + 42)? as usize;
        let name = String::from_utf8_lossy(
            bytes
                .get(at + 46..at + 46 + name_len)
                .ok_or("truncated archive")?,
        )
        .into_owned();
        at += 46 + name_len + extra_len + comment_len;
        if flags & 1 != 0 {
            return Err(format!("{name} is encrypted"));
        }
        if u32_at(bytes, local)? != 0x0403_4b50 {
            return Err("damaged local header".into());
        }
        let start = local
            + 30
            + usize::from(u16_at(bytes, local + 26)?)
            + usize::from(u16_at(bytes, local + 28)?);
        let body = bytes.get(start..start + packed).ok_or("truncated entry")?;
        let data = match method {
            0 => body.to_vec(),
            8 => inflate(body, size.max(1) * 2 + 1024)?,
            m => return Err(format!("{name} uses compression method {m}")),
        };
        if data.len() != size || crc32(&data) != crc {
            return Err(format!("{name} failed its integrity check"));
        }
        out.push((name, data));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
    #[test]
    fn deflate_round_trips_and_compresses_repetition() {
        let text = "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c></row>".repeat(200);
        let packed = deflate(text.as_bytes());
        assert!(packed.len() < text.len() / 10, "{} bytes", packed.len());
        assert_eq!(inflate(&packed, 1 << 20).unwrap(), text.as_bytes());
        let noise: Vec<u8> = (0..5000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        assert_eq!(inflate(&deflate(&noise), 1 << 20).unwrap(), noise);
        assert_eq!(inflate(&deflate(b""), 10).unwrap(), b"");
    }
    #[test]
    fn inflate_reads_stored_and_dynamic_blocks() {
        // A stored block, and a dynamic-Huffman stream zlib produced at level 9.
        let stored = [1u8, 5, 0, 0xFA, 0xFF, b'h', b'e', b'l', b'l', b'o'];
        assert_eq!(inflate(&stored, 100).unwrap(), b"hello");
        let zlib_dynamic = [
            0xb5u8, 0xcb, 0xd1, 0x19, 0x80, 0x10, 0x18, 0x46, 0xe1, 0x55, 0xbe, 0xee, 0x7b, 0x5a,
            0x26, 0xb, 0x10, 0x49, 0xe1, 0x97, 0x10, 0xa6, 0xcf, 0x12, 0x5d, 0x9f, 0xf3, 0xb2,
            0x43, 0xe1, 0xce, 0x66, 0xbb, 0x20, 0x22, 0xbd, 0x1e, 0x3b, 0x55, 0x9c, 0xd9, 0x85,
            0x7, 0x54, 0x54, 0x44, 0x1a, 0xd9, 0xf2, 0xde, 0x20, 0x49, 0x2f, 0x60, 0xbf, 0xcd,
            0x6b, 0x38, 0x8c, 0xaf, 0xa0, 0x1d, 0xc2, 0xf2, 0x41, 0xee, 0xcc, 0x63, 0xea, 0xf3,
            0x0, 0x52, 0x2b, 0xb8, 0x86, 0x42, 0xef, 0xf4, 0x1,
        ];
        let expected = [
            &b"The quick brown fox jumps over the lazy dog. ".repeat(3)[..],
            b"Sphinx of black quartz, judge my vow!",
        ]
        .concat();
        assert_eq!(inflate(&zlib_dynamic, 1000).unwrap(), expected);
    }
    #[test]
    fn archives_round_trip() {
        let files = vec![
            ("[Content_Types].xml".to_string(), b"<Types/>".to_vec()),
            (
                "xl/workbook.xml".to_string(),
                "<workbook>".repeat(50).into_bytes(),
            ),
        ];
        let zip = write(&files, dos_time(2026, 9, 17, 9, 0, 0));
        assert_eq!(read(&zip).unwrap(), files);
        assert_eq!(
            zip,
            write(&files, dos_time(2026, 9, 17, 9, 0, 0)),
            "deterministic"
        );
    }
    /// Real files from Excel's and LibreOffice's formats, read and written again: the bytes
    /// this module writes (DEFLATE included) are pinned, so a change of the compressor shows.
    #[test]
    fn real_sheet_files_are_written_to_the_same_bytes() {
        let files: [(&str, &[u8]); 3] = [
            (
                "libreoffice-features.xlsx",
                include_bytes!("../tests/fixtures/libreoffice-features.xlsx"),
            ),
            (
                "libreoffice-features.ods",
                include_bytes!("../tests/fixtures/libreoffice-features.ods"),
            ),
            (
                "Budget.xlsx",
                include_bytes!("../../../../worlds/company-2026/samples/Budget.xlsx"),
            ),
        ];
        let stamp = dos_time(2026, 9, 17, 9, 0, 0);
        let mut got = Vec::new();
        for (name, bytes) in files {
            let entries = read(bytes).unwrap();
            let written = write(&entries, stamp);
            assert_eq!(read(&written).unwrap(), entries, "{name}");
            let stored = write_first_stored(&entries, stamp);
            got.push(format!(
                "{name} {} {:08x} {} {:08x}",
                written.len(),
                crc32(&written),
                stored.len(),
                crc32(&stored)
            ));
        }
        let want: [&str; 3] = GOLDEN;
        assert_eq!(got, want, "{got:#?}");
    }
    const GOLDEN: [&str; 3] = [
        "libreoffice-features.xlsx 12311 0c8df712 13023 69ddfe84",
        "libreoffice-features.ods 27775 500d072f 27775 500d072f",
        "Budget.xlsx 7844 d4e3a001 8868 2457ae3e",
    ];
}
