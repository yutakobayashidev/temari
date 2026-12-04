//! Local extraction for Content Reading (ADR 0010), on small generated files.

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use temari_core::content::{MAX_CHARS, MAX_FILE_BYTES, excerpt};

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    p
}

/// A one-page PDF whose text layer shows `text` in Helvetica.
fn pdf(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
    pdf_with(
        &stream,
        &["<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string()],
    )
}

/// A one-page PDF that shows the bytes 0x41, 0x42, and 0x43 in a font with
/// its own encoding, whose `ToUnicode` map says they are 請, 求, and 書.
/// Presentation and office software embeds Japanese text this way; read
/// without the map, the bytes come out as "ABC".
fn pdf_in_a_custom_encoding() -> Vec<u8> {
    let cmap = "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
                /CMapName /Custom-UCS def\n/CMapType 2 def\n\
                1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
                3 beginbfchar\n<41> <8ACB>\n<42> <6C42>\n<43> <66F8>\nendbfchar\n\
                endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend";
    pdf_with(
        "BT /F1 12 Tf 72 720 Td <414243> Tj ET",
        &[
            "<< /Type /Font /Subtype /Type1 /BaseFont /Custom /FirstChar 65 /LastChar 67 \
             /Widths [1000 1000 1000] /ToUnicode 6 0 R \
             /Encoding << /Type /Encoding /Differences [65 /g1 /g2 /g3] >> >>"
                .to_string(),
            format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len()),
        ],
    )
}

/// A one-page PDF with the given content stream. Its font `F1` is object 5,
/// the first of `font_objects`; the rest follow as objects 6, 7, and so on.
fn pdf_with(stream: &str, font_objects: &[String]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
    ];
    objects.extend_from_slice(font_objects);
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A Word document whose body has the given paragraphs.
fn docx(paragraphs: &[&str]) -> Vec<u8> {
    let body: String = paragraphs
        .iter()
        .map(|p| format!("<w:p><w:r><w:t xml:space=\"preserve\">{p}</w:t></w:r></w:p>"))
        .collect();
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body>{body}</w:body></w:document>"
    );
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("[Content_Types].xml", opts).unwrap();
    zip.write_all(b"<Types/>").unwrap();
    zip.start_file("word/document.xml", opts).unwrap();
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut c = (data.len() as u32).to_be_bytes().to_vec();
    c.extend_from_slice(kind);
    c.extend_from_slice(data);
    c.extend_from_slice(&[0, 0, 0, 0]); // CRC, not checked by the reader
    c
}

/// A PNG header with the given size and text chunks, and no pixels.
fn png(w: u32, h: u32, texts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    out.extend(png_chunk(b"IHDR", &ihdr));
    for (k, v) in texts {
        out.extend(png_chunk(b"tEXt", format!("{k}\0{v}").as_bytes()));
    }
    out.extend(png_chunk(b"IDAT", &[0; 16]));
    out.extend(png_chunk(b"IEND", &[]));
    out
}

/// A TIFF holding only Exif fields, as a camera might write them.
fn tiff_with_camera(make: &str, model: &str) -> Vec<u8> {
    use exif::{Field, In, Tag, Value};
    let make = Field {
        tag: Tag::Make,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![make.as_bytes().to_vec()]),
    };
    let model = Field {
        tag: Tag::Model,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![model.as_bytes().to_vec()]),
    };
    let mut w = exif::experimental::Writer::new();
    w.push_field(&make);
    w.push_field(&model);
    let mut buf = Cursor::new(Vec::new());
    w.write(&mut buf, false).unwrap();
    buf.into_inner()
}

#[test]
fn text_files_yield_their_beginning() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(
        tmp.path(),
        "memo.md",
        "# 見積書\n\n\n株式会社サンプル 御中\n".as_bytes(),
    );
    assert_eq!(
        excerpt(&p, "md").as_deref(),
        Some("# 見積書\n株式会社サンプル 御中")
    );
}

#[test]
fn long_text_is_cut_to_the_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "long.txt", "請求".repeat(MAX_CHARS).as_bytes());
    assert_eq!(excerpt(&p, "txt").unwrap().chars().count(), MAX_CHARS);
}

#[test]
fn binary_or_non_utf8_text_counts_as_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let nul = write(tmp.path(), "data.txt", b"abc\0def");
    assert_eq!(excerpt(&nul, "txt"), None);
    let latin = write(tmp.path(), "old.txt", b"caf\xe9 au lait");
    assert_eq!(excerpt(&latin, "txt"), None);
    let blank = write(tmp.path(), "blank.txt", b" \n\n\t\n");
    assert_eq!(excerpt(&blank, "txt"), None);
}

#[test]
fn pdf_text_layer_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "scan.pdf", &pdf("Invoice No. 2026-11"));
    assert_eq!(excerpt(&p, "pdf").as_deref(), Some("Invoice No. 2026-11"));
}

#[test]
fn pdf_text_in_a_custom_encoding_is_decoded_through_its_unicode_map() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "seikyu.pdf", &pdf_in_a_custom_encoding());
    assert_eq!(excerpt(&p, "pdf").as_deref(), Some("請求書"));
}

#[test]
fn e_tax_xml_is_read_as_text() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(
        tmp.path(),
        "shinkoku.xtx",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><DATA>所得税の確定申告</DATA>".as_bytes(),
    );
    assert!(excerpt(&p, "xtx").unwrap().contains("所得税の確定申告"));
}

#[test]
fn broken_pdfs_count_as_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "broken.pdf", b"%PDF-1.4\nnot really a pdf");
    assert_eq!(excerpt(&p, "pdf"), None);
}

#[test]
fn docx_body_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(
        tmp.path(),
        "letter.docx",
        &docx(&["雇用契約書", "甲 &amp; 乙は以下のとおり契約する。"]),
    );
    assert_eq!(
        excerpt(&p, "docx").as_deref(),
        Some("雇用契約書\n甲 & 乙は以下のとおり契約する。")
    );
}

#[test]
fn a_docx_that_is_not_a_zip_counts_as_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "fake.docx", b"plain text pretending");
    assert_eq!(excerpt(&p, "docx"), None);
}

#[test]
fn images_with_only_their_size_count_as_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "image (1).png", &png(800, 600, &[]));
    assert_eq!(excerpt(&p, "png"), None);
    let other = write(
        tmp.path(),
        "image (2).png",
        &png(800, 600, &[("Software", "Adobe ImageReady")]),
    );
    assert_eq!(excerpt(&other, "png"), None);
}

#[test]
fn screenshot_markers_are_read_with_the_size() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(
        tmp.path(),
        "image.png",
        &png(1920, 1080, &[("Software", "gnome-screenshot")]),
    );
    assert_eq!(
        excerpt(&p, "png").as_deref(),
        Some("スクリーンショットの印: Software: gnome-screenshot\n縦横: 1920×1080")
    );
}

#[test]
fn camera_make_and_model_are_read() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "IMG.tif", &tiff_with_camera("Canon", "EOS R6"));
    assert_eq!(excerpt(&p, "tif").as_deref(), Some("カメラ: Canon EOS R6"));
}

#[test]
fn files_over_the_size_limit_are_not_read() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "huge.txt", "請求書".as_bytes());
    fs::OpenOptions::new()
        .write(true)
        .open(&p)
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    assert_eq!(excerpt(&p, "txt"), None);
}

#[test]
fn unsupported_formats_are_not_read() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write(tmp.path(), "archive.zip", b"PK\x03\x04 whatever");
    assert_eq!(excerpt(&p, "zip"), None);
}
