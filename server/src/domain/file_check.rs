//! What an upload is, decided from its bytes (milestone M3, rules: Attachments). The file name and the Content-Type of a request
//! say nothing about the content, so [`detect`] reads the signature of the binary kinds and checks the whole text of a
//! plain-text file. SVG and HTML are markup, so the text check refuses them. [`clean_file_name`] keeps the last part of the
//! name the client sent, without control characters and never a path.

/// The kinds of file an attachment may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Pdf,
    PlainText,
}

impl FileKind {
    /// The media type stored with the attachment and sent on download.
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Pdf => "application/pdf",
            Self::PlainText => "text/plain; charset=utf-8",
        }
    }

    /// The extension of a file name the server makes up when the client sent none.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Pdf => "pdf",
            Self::PlainText => "txt",
        }
    }
}

/// Longest stored file name in characters (the CHECK of `attachments.file_name`).
pub const MAX_FILE_NAME_CHARS: usize = 255;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG_SIGNATURE: &[u8] = &[0xff, 0xd8, 0xff];
const PDF_SIGNATURE: &[u8] = b"%PDF-";

/// Markup that makes a text file a web document (lowercase). A text that holds one of them anywhere is refused.
const MARKUP_MARKERS: [&str; 11] = [
    "<!doctype",
    "<?xml",
    "<html",
    "<head",
    "<body",
    "<script",
    "<style",
    "<svg",
    "<iframe",
    "<object",
    "<embed",
];

/// The kind of `bytes`, or `None` when no accepted kind matches. The signature of PNG, JPEG, GIF, WebP and PDF decides first;
/// any other content is accepted only as plain text. An empty input is `None`.
pub fn detect(bytes: &[u8]) -> Option<FileKind> {
    if bytes.is_empty() {
        None
    } else if bytes.starts_with(PNG_SIGNATURE) {
        Some(FileKind::Png)
    } else if bytes.starts_with(JPEG_SIGNATURE) {
        Some(FileKind::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(FileKind::Gif)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(&b"WEBP"[..]) {
        Some(FileKind::Webp)
    } else if bytes.starts_with(PDF_SIGNATURE) {
        Some(FileKind::Pdf)
    } else if is_plain_text(bytes) {
        Some(FileKind::PlainText)
    } else {
        None
    }
}

/// Plain text: valid UTF-8 without control characters other than tab, line feed and carriage return, which does not read as
/// markup. A text that opens with a tag or a declaration is markup, and so is one with an HTML or SVG marker. A `<` in
/// ordinary text (`a < b`, `Vec<u8>`) stays allowed.
fn is_plain_text(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return false;
    }
    if starts_with_markup(text.trim_start()) {
        return false;
    }
    let lowered = text.to_ascii_lowercase();
    !MARKUP_MARKERS.iter().any(|marker| lowered.contains(marker))
}

/// True when `text` opens with a tag or a declaration: a `<` followed by a letter, `!` or `?`. Text such as `<3` is not markup.
fn starts_with_markup(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next() == Some('<')
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '!' || c == '?')
}

/// The name an attachment is stored and shown with: the last part of `raw` after `/` or `\`, without control characters and
/// the marks that reverse or hide text, trimmed and cut to [`MAX_FILE_NAME_CHARS`]. A name with nothing left, or made of dots
/// only, becomes `attachment` with the extension of `kind`.
pub fn clean_file_name(raw: &str, kind: FileKind) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let kept: String = base.chars().filter(|&c| !is_invisible(c)).collect();
    let name = kept.trim();
    if name.is_empty() || name.chars().all(|c| c == '.') {
        return format!("attachment.{}", kind.extension());
    }
    name.chars().take(MAX_FILE_NAME_CHARS).collect()
}

/// Control characters, and the bidirectional and zero-width marks that could make a name read differently from what it is.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 1x1 PNG of the seed and of the tests (70 bytes, a valid file).
    const PNG_BYTES: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64,
        0x60, 0xf8, 0x5f, 0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn the_binary_kinds_are_told_by_their_signature() {
        assert_eq!(detect(PNG_BYTES), Some(FileKind::Png));
        assert_eq!(
            detect(&[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10]),
            Some(FileKind::Jpeg)
        );
        assert_eq!(detect(b"GIF89a\x01\x00\x01\x00"), Some(FileKind::Gif));
        assert_eq!(detect(b"GIF87a\x01\x00"), Some(FileKind::Gif));
        assert_eq!(
            detect(b"RIFF\x24\x00\x00\x00WEBPVP8 "),
            Some(FileKind::Webp)
        );
        assert_eq!(detect(b"%PDF-1.7\n%\xe2\xe3\n"), Some(FileKind::Pdf));
    }

    #[test]
    fn a_riff_file_that_is_not_webp_is_not_webp() {
        assert_eq!(detect(b"RIFF\x24\x00\x00\x00WAVEfmt "), None);
    }

    #[test]
    fn html_and_svg_are_refused_whatever_their_name_says() {
        let html = b"<!DOCTYPE html>\n<html><body><script>alert(1)</script></body></html>";
        let svg = b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        let bare_svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><circle r=\"4\"/></svg>";
        let fragment = b"   <div>just a fragment</div>";
        let inline_script = b"Notes first.\nthen <SCRIPT>alert(2)</SCRIPT> the rest";
        for document in [
            &html[..],
            &svg[..],
            &bare_svg[..],
            &fragment[..],
            &inline_script[..],
        ] {
            assert_eq!(
                detect(document),
                None,
                "{:?} is markup",
                String::from_utf8_lossy(document)
            );
        }
    }

    #[test]
    fn plain_text_is_accepted_and_ordinary_angle_brackets_are_allowed() {
        assert_eq!(
            detect(b"Hello, world.\r\nSecond line\twith a tab.\n"),
            Some(FileKind::PlainText)
        );
        assert_eq!(
            detect("Ana: 3 < 4, Vec<u8> and <3 are fine\n".as_bytes()),
            Some(FileKind::PlainText)
        );
        assert_eq!(
            detect("\u{feff}BOM first, then text".as_bytes()),
            Some(FileKind::PlainText)
        );
        assert_eq!(
            detect("Acentos: año, ñandú, €".as_bytes()),
            Some(FileKind::PlainText)
        );
    }

    #[test]
    fn binary_data_and_control_characters_are_not_text() {
        assert_eq!(detect(&[0x00, 0x01, 0x02, 0xff, 0xfe]), None);
        assert_eq!(detect(b"text with a nul\x00 inside"), None);
        assert_eq!(detect(b"bell \x07 character"), None);
        assert_eq!(detect(b"form feed\x0c here"), None);
        assert_eq!(detect(b""), None);
    }

    #[test]
    fn a_name_keeps_only_its_last_part_and_loses_its_control_characters() {
        let kind = FileKind::Png;
        assert_eq!(clean_file_name("shot.png", kind), "shot.png");
        assert_eq!(clean_file_name("../../etc/passwd", kind), "passwd");
        assert_eq!(clean_file_name("..\\..\\boot.ini", kind), "boot.ini");
        assert_eq!(clean_file_name("C:\\Users\\ana\\a.png", kind), "a.png");
        assert_eq!(clean_file_name("a\tb\u{7}c.png", kind), "abc.png");
        assert_eq!(
            clean_file_name("  spaced name.pdf  ", kind),
            "spaced name.pdf"
        );
        assert_eq!(clean_file_name("archive.tar.gz", kind), "archive.tar.gz");
        assert_eq!(clean_file_name(".hidden.txt", kind), ".hidden.txt");
        assert_eq!(clean_file_name("name\u{202e}gpj.exe", kind), "namegpj.exe");
    }

    #[test]
    fn a_name_with_nothing_left_gets_a_generated_one() {
        assert_eq!(clean_file_name("", FileKind::Pdf), "attachment.pdf");
        assert_eq!(clean_file_name("..", FileKind::PlainText), "attachment.txt");
        assert_eq!(clean_file_name("...", FileKind::Jpeg), "attachment.jpg");
        assert_eq!(
            clean_file_name("\u{0}\u{1}", FileKind::Gif),
            "attachment.gif"
        );
        assert_eq!(clean_file_name("dir/", FileKind::Webp), "attachment.webp");
    }

    #[test]
    fn a_long_name_is_cut_to_the_stored_length() {
        let long = "n".repeat(300);
        let cleaned = clean_file_name(&long, FileKind::Png);
        assert_eq!(cleaned.chars().count(), MAX_FILE_NAME_CHARS);
    }
}
