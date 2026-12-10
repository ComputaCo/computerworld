//! The files a supplier sends, as real files. Trade documents are PDF: a quotation, a
//! proforma invoice, a catalogue, a specification sheet. A photograph is a PNG.
//!
//! The PDF: One font (Helvetica, which every reader has), text only, pages of
//! 54 lines. The bytes depend on the lines alone, so the same document is the same file on
//! every machine and in every replay.

/// One line of a document: a heading, or plain text.
pub(crate) enum Line {
    Title(String),
    Head(String),
    Text(String),
    Gap,
}
const PAGE_LINES: usize = 54;

/// Latin-1 text as a PDF string literal; a character outside it prints as `?`.
fn literal(text: &str) -> String {
    let mut out = String::from("(");
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

/// The document as a PDF 1.4 file.
pub(crate) fn document(lines: &[Line]) -> Vec<u8> {
    let pages: Vec<&[Line]> = if lines.is_empty() {
        vec![&[]]
    } else {
        lines.chunks(PAGE_LINES).collect()
    };
    // Objects: 1 catalog, 2 pages, 3 regular font, 4 bold font, then a page and its
    // content stream for each page.
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            pages.len(),
            (0..pages.len())
                .map(|i| format!("{} 0 R", 5 + 2 * i))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".into(),
    ];
    for (i, page) in pages.iter().enumerate() {
        let mut content = String::new();
        let mut y = 790i32;
        for line in *page {
            let (font, size, text) = match line {
                Line::Title(t) => ("F2", 16, t.as_str()),
                Line::Head(t) => ("F2", 11, t.as_str()),
                Line::Text(t) => ("F1", 10, t.as_str()),
                Line::Gap => ("F1", 10, ""),
            };
            if !text.is_empty() {
                content.push_str(&format!(
                    "BT /{font} {size} Tf 50 {y} Td {} Tj ET\n",
                    literal(text)
                ));
            }
            y -= 14;
        }
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
            6 + 2 * i
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// Text wrapped to lines of at most `width` characters, at spaces.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for b in bytes {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
/// An RGB picture as a PNG file. The pixel rows are stored, not compressed: the file is
/// larger than an encoder would make it and every reader opens it.
pub(crate) fn png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgb.len() + height as usize);
    for row in rgb.chunks((width * 3) as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    // zlib: a header, stored blocks of at most 65,535 bytes, and the Adler-32 of the rows.
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_document_is_a_pdf_whose_xref_points_at_its_objects() {
        let lines: Vec<Line> = (0..120)
            .map(|i| Line::Text(format!("Line {i} (with) a \\ and \u{4f60}")))
            .collect();
        let bytes = document(&lines);
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.starts_with("%PDF-1.4\n") && text.ends_with("%%EOF\n"));
        assert_eq!(
            text.matches("/Type /Page ").count(),
            3,
            "120 lines are 3 pages"
        );
        let xref: usize = text
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(text[xref..].starts_with("xref\n"));
        for (n, entry) in text[xref..].lines().skip(3).take(10).enumerate() {
            let offset: usize = entry[..10].parse().unwrap();
            assert!(text[offset..].starts_with(&format!("{} 0 obj", n + 1)));
        }
        assert!(text.contains("Line 0 \\(with\\) a \\\\ and ?"));
        assert_eq!(document(&lines), bytes, "the same lines are the same file");
        assert_eq!(wrap("a bb ccc dddd", 6), ["a bb", "ccc", "dddd"]);
    }
    #[test]
    fn a_photograph_is_a_png_a_decoder_reads_back() {
        let rgb: Vec<u8> = (0..300u32 * 250 * 3).map(|i| (i % 251) as u8).collect();
        let file = png(300, 250, &rgb);
        let mut reader = ::png::Decoder::new(file.as_slice()).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (300, 250, ::png::ColorType::Rgb)
        );
        assert_eq!(&pixels[..info.buffer_size()], rgb.as_slice());
    }
}
