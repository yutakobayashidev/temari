//! Content Reading: a short excerpt of an Item, extracted locally (ADR 0010).
//!
//! Only the excerpt leaves the machine, never the file. Anything that cannot
//! be read, or yields nothing useful, counts as an empty excerpt.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// At most this many characters of an excerpt are sent per Item.
pub const MAX_CHARS: usize = 2000;
/// Files larger than this are not read.
pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// PDF pages read from the start of the document.
const PDF_PAGES: u32 = 3;
/// Decompressed bytes allowed for one PDF page or the body of a `docx`.
const MAX_DECOMPRESSED: usize = 16 * 1024 * 1024;

const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "text", "md", "markdown", "rst", "org", "csv", "tsv", "json", "ndjson", "jsonl", "yaml",
    "yml", "toml", "ini", "xml", "xtx", "html", "htm", "log", "tex", "bib", "patch", "diff", "srt",
    "vtt", "rs", "py", "js", "mjs", "cjs", "ts", "tsx", "jsx", "go", "java", "kt", "swift", "c",
    "h", "cc", "cpp", "hpp", "cs", "rb", "php", "lua", "sh", "bash", "zsh", "fish", "sql", "r",
    "nix", "tf", "css", "scss", "vue", "svelte", "dart", "scala", "hs", "ex", "exs", "el", "vim",
    "pl", "ps1", "bat", "sol", "typ",
];
const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "avif", "webp", "tif", "tiff",
];

/// Extracts an excerpt of the file at `path`, or `None` when nothing usable
/// can be read: an unsupported format, a file over [`MAX_FILE_BYTES`], a read
/// or parse failure, or an image whose metadata holds only its pixel size.
pub fn excerpt(path: &Path, extension: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    excerpt_with(extension, || File::open(path).ok())
}

/// Extracts from a file opened and checked by the caller.
pub(crate) fn excerpt_with(extension: &str, open: impl FnOnce() -> Option<File>) -> Option<String> {
    let ext = extension.to_ascii_lowercase();
    let extract = if TEXT_EXTENSIONS.contains(&ext.as_str()) {
        text
    } else if ext == "pdf" {
        pdf
    } else if ext == "docx" {
        docx
    } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        image
    } else {
        return None;
    };
    let file = open()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let raw = extract(file)?;
    tidy(&raw)
}

/// Trims each line, drops blank lines, and cuts to [`MAX_CHARS`].
fn tidy(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = 0;
    for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if chars > 0 {
            if chars + 1 > MAX_CHARS {
                break;
            }
            out.push('\n');
            chars += 1;
        }
        for c in line.chars() {
            if chars == MAX_CHARS {
                break;
            }
            out.push(c);
            chars += 1;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The beginning of a UTF-8 text file.
fn text(file: File) -> Option<String> {
    let mut buf = Vec::new();
    file.take(MAX_CHARS as u64 * 4).read_to_end(&mut buf).ok()?;
    if buf.contains(&0) {
        return None;
    }
    let s = match std::str::from_utf8(&buf) {
        Ok(s) => s,
        // Cut in the middle of a character at the end of the buffer.
        Err(e) if e.error_len().is_none() => std::str::from_utf8(&buf[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    Some(s.strip_prefix('\u{feff}').unwrap_or(s).to_string())
}

/// Text from the text layer of the first pages. Scanned PDFs yield nothing.
fn pdf(file: File) -> Option<String> {
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    // The parsers are third-party code fed arbitrary files; a panic in them
    // must not end the Run.
    std::panic::catch_unwind(|| {
        let doc = lopdf::Document::load_mem(&bytes).ok()?;
        // Decodes text through each font's encoding and Unicode map.
        let decoder = std::panic::catch_unwind(|| pdf_extract::Document::load_mem(&bytes).ok())
            .ok()
            .flatten();
        let mut out = String::new();
        let pages: Vec<u32> = doc
            .get_pages()
            .keys()
            .copied()
            .take(PDF_PAGES as usize)
            .collect();
        for page in pages {
            // This also keeps a page whose contents decompress past the limit
            // away from the decoder, which has no limit of its own.
            let Ok(plain) = doc.extract_text_with_limit(&[page], MAX_DECOMPRESSED) else {
                continue;
            };
            let decoded = decoder.as_ref().and_then(|d| decode_page(d, page));
            out.push_str(decoded.as_deref().unwrap_or(&plain));
            out.push('\n');
            if out.chars().count() >= MAX_CHARS * 2 {
                break;
            }
        }
        Some(out)
    })
    .ok()
    .flatten()
}

/// The text of one page, with character codes mapped to Unicode by each
/// font's encoding and `ToUnicode` map. `None` if the decoder fails or
/// panics; the caller then keeps the plain reading of the page.
fn decode_page(doc: &pdf_extract::Document, page: u32) -> Option<String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut text = String::new();
        let mut output = pdf_extract::PlainTextOutput::new(&mut text);
        pdf_extract::output_doc_page(doc, &mut output, page).ok()?;
        Some(text)
    }))
    .ok()
    .flatten()
}

/// Text of the document body of a Word document.
fn docx(file: File) -> Option<String> {
    use quick_xml::events::Event;

    let mut zip = zip::ZipArchive::new(BufReader::new(file)).ok()?;
    let body = zip.by_name("word/document.xml").ok()?;
    let mut reader =
        quick_xml::Reader::from_reader(BufReader::new(body.take(MAX_DECOMPRESSED as u64)));
    let mut out = String::new();
    let mut in_text = false;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) if e.local_name().as_ref() == "t" => in_text = true,
            Event::End(e) => match e.local_name().as_ref() {
                "t" => in_text = false,
                "p" => out.push('\n'),
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                "tab" => out.push('\t'),
                "br" | "cr" => out.push('\n'),
                _ => {}
            },
            Event::Text(t) if in_text => out.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if in_text => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    out.push(c);
                } else {
                    out.push_str(match r.as_ref() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => "",
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
        if out.chars().count() >= MAX_CHARS * 2 {
            break;
        }
        buf.clear();
    }
    Some(out)
}

/// Words that mark an image as a screenshot when they appear in its
/// metadata, such as the software that made it or a comment it carries.
const SCREENSHOT_MARKERS: &[&str] = &[
    "screenshot",
    "スクリーンショット",
    "screen shot",
    "screencapture",
    "spectacle",
    "flameshot",
    "snipping tool",
    "sharex",
    "greenshot",
];

/// Camera make and model and screenshot markers, with the pixel size. Pixels
/// are never read; an image with nothing but its pixel size yields nothing.
fn image(file: File) -> Option<String> {
    let mut texts: Vec<String> = Vec::new();
    let mut camera: Vec<String> = Vec::new();
    let mut size: Option<(u32, u32)> = None;

    let mut reader = BufReader::new(file);
    if let Ok(exif) = exif::Reader::new().read_from_container(&mut reader) {
        let get = |tag| {
            exif.get_field(tag, exif::In::PRIMARY)
                .map(|f| f.display_value().to_string())
                .map(|s| {
                    s.trim_matches(|c: char| c == '"' || c.is_whitespace())
                        .to_string()
                })
                .filter(|s| !s.is_empty())
        };
        camera.extend(get(exif::Tag::Make));
        camera.extend(get(exif::Tag::Model));
        texts.extend(get(exif::Tag::Software));
        texts.extend(get(exif::Tag::UserComment));
        texts.extend(get(exif::Tag::ImageDescription));
        let dim = |tag| {
            exif.get_field(tag, exif::In::PRIMARY)
                .and_then(|f| f.value.get_uint(0))
        };
        if let (Some(w), Some(h)) = (
            dim(exif::Tag::PixelXDimension),
            dim(exif::Tag::PixelYDimension),
        ) {
            size = Some((w, h));
        }
    }
    if reader.seek(SeekFrom::Start(0)).is_ok()
        && let Some(png) = png_chunks(&mut reader)
    {
        texts.extend(png.texts);
        size = size.or(png.size);
    }

    let marker = texts.iter().find(|t| {
        let lower = t.to_lowercase();
        SCREENSHOT_MARKERS.iter().any(|m| lower.contains(m))
    });
    if camera.is_empty() && marker.is_none() {
        return None;
    }
    let mut out = String::new();
    if !camera.is_empty() {
        out.push_str(&format!("カメラ: {}\n", camera.join(" ")));
    }
    if let Some(m) = marker {
        // A long text such as an XMP packet is reduced to the marker itself.
        let m = if m.chars().count() <= 80 {
            m.clone()
        } else {
            let lower = m.to_lowercase();
            SCREENSHOT_MARKERS
                .iter()
                .find(|w| lower.contains(*w))
                .map(|w| w.to_string())
                .unwrap_or_default()
        };
        out.push_str(&format!("スクリーンショットの印: {m}\n"));
    }
    if let Some((w, h)) = size {
        out.push_str(&format!("縦横: {w}×{h}\n"));
    }
    Some(out)
}

struct PngMeta {
    size: Option<(u32, u32)>,
    texts: Vec<String>,
}

/// Reads the size and the uncompressed text chunks of a PNG, skipping image data.
fn png_chunks<R: Read + Seek>(r: &mut R) -> Option<PngMeta> {
    const MAX_TEXT_CHUNK: u32 = 1024 * 1024;
    let mut sig = [0u8; 8];
    r.read_exact(&mut sig).ok()?;
    if sig != *b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut meta = PngMeta {
        size: None,
        texts: Vec::new(),
    };
    loop {
        let mut head = [0u8; 8];
        if r.read_exact(&mut head).is_err() {
            break;
        }
        let len = u32::from_be_bytes(head[..4].try_into().ok()?);
        let kind = &head[4..];
        let wanted = matches!(kind, b"IHDR" | b"tEXt" | b"iTXt") && len <= MAX_TEXT_CHUNK;
        if wanted {
            let mut data = vec![0u8; len as usize];
            r.read_exact(&mut data).ok()?;
            match kind {
                b"IHDR" if data.len() >= 8 => {
                    let w = u32::from_be_bytes(data[..4].try_into().ok()?);
                    let h = u32::from_be_bytes(data[4..8].try_into().ok()?);
                    meta.size = Some((w, h));
                }
                b"tEXt" => {
                    // keyword NUL text, both Latin-1.
                    if let Some(i) = data.iter().position(|&b| b == 0) {
                        let latin1 = |b: &[u8]| b.iter().map(|&c| c as char).collect::<String>();
                        meta.texts.push(format!(
                            "{}: {}",
                            latin1(&data[..i]),
                            latin1(&data[i + 1..])
                        ));
                    }
                }
                b"iTXt" => {
                    // keyword NUL flag method language NUL translated NUL text (UTF-8).
                    let mut parts = data.splitn(2, |&b| b == 0);
                    let key = parts.next().unwrap_or_default();
                    let rest = parts.next().unwrap_or_default();
                    if rest.len() >= 2 && rest[0] == 0 {
                        let mut tail = rest[2..].splitn(3, |&b| b == 0);
                        let _language = tail.next();
                        let _translated = tail.next();
                        if let Some(text) = tail.next() {
                            meta.texts.push(format!(
                                "{}: {}",
                                String::from_utf8_lossy(key),
                                String::from_utf8_lossy(text)
                            ));
                        }
                    }
                }
                _ => {}
            }
            r.seek(SeekFrom::Current(4)).ok()?; // CRC
        } else {
            if kind == b"IEND" {
                break;
            }
            r.seek(SeekFrom::Current(i64::from(len) + 4)).ok()?;
        }
    }
    Some(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_drops_blank_lines_and_caps_the_length() {
        assert_eq!(tidy("  a \n\n\n b\n").as_deref(), Some("a\nb"));
        assert_eq!(tidy(" \n\t\n"), None);
        let long = "あ".repeat(MAX_CHARS + 50);
        assert_eq!(tidy(&long).unwrap().chars().count(), MAX_CHARS);
    }
}
