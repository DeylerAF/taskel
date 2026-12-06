//! Saving files into the person's Downloads folder (SPEC section 4, files; docs/milestones/M7-closing.md, Desktop). The web layer
//! sends the bytes and a name; this module chooses the folder, cleans the name and never overwrites a file. A path never comes
//! from the web layer.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The largest file the shell saves: the CSV export is at most 20 MiB and an attachment at most 10 MiB (SPEC section 3).
pub const MAX_SAVE_BYTES: usize = 25 * 1024 * 1024;

/// The longest name kept, in bytes, extension included.
const MAX_NAME_BYTES: usize = 120;

/// The longest extension kept when a name is cut.
const MAX_EXTENSION_BYTES: usize = 16;

/// The names that Windows reserves for devices, with or without an extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// The name used when nothing of a name is left after cleaning.
const FALLBACK_NAME: &str = "download";

/// Cleans a file name sent by the web layer: no folder part, no control or reserved characters, no leading or trailing dots and
/// spaces, no device name, at most 120 bytes. The result is never empty.
pub fn sanitise_file_name(raw: &str) -> String {
    let last_part = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last_part
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c))
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty() {
        return FALLBACK_NAME.to_owned();
    }

    let (stem, extension) = split_extension(trimmed);
    let mut name = if RESERVED.contains(&stem.to_ascii_uppercase().as_str()) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    };
    if name.len() > MAX_NAME_BYTES {
        name = shorten(&name, extension);
    }
    name
}

/// The name without its extension, and the extension with its dot (empty when there is none).
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(index) if index > 0 && name.len() - index <= MAX_EXTENSION_BYTES + 1 => {
            (&name[..index], &name[index..])
        }
        _ => (name, ""),
    }
}

/// Cuts a name to the byte limit at a character boundary, keeping its extension.
fn shorten(name: &str, extension: &str) -> String {
    let budget = MAX_NAME_BYTES - extension.len();
    let mut cut = budget.min(name.len() - extension.len());
    while cut > 0 && !name.is_char_boundary(cut) {
        cut -= 1;
    }
    let stem = &name[..cut];
    let shortened = format!("{stem}{extension}");
    if shortened.len() > MAX_NAME_BYTES || shortened.is_empty() {
        return FALLBACK_NAME.to_owned();
    }
    shortened
}

/// Writes `bytes` to a new file called `name` in `dir`, or to `name (2).ext`, `name (3).ext`... when that name is taken. The file
/// is created with `create_new`, so an existing file is never replaced, not even by another process at the same moment.
pub fn create_unique_file(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let (stem, extension) = split_extension(name);
    for index in 1..=10_000u32 {
        let candidate = if index == 1 {
            name.to_owned()
        } else {
            format!("{stem} ({}){extension}", index - 1)
        };
        let path = dir.join(&candidate);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let written = file.write_all(bytes).and_then(|()| file.sync_all());
                if let Err(error) = written {
                    let _ = std::fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free file name",
    ))
}

/// Decodes the percent-encoded name that the web layer sends in the `x-file-name` header. Returns None for a malformed escape or
/// for bytes that are not UTF-8.
pub fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let digits = bytes.get(index + 1..index + 3)?;
            let text = std::str::from_utf8(digits).ok()?;
            decoded.push(u8::from_str_radix(text, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/desktop-tests")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the scratch folder is created");
        dir
    }

    #[test]
    fn a_name_keeps_its_letters_and_loses_its_folders_and_reserved_characters() {
        assert_eq!(
            sanitise_file_name("time-report-2026-11-01.csv"),
            "time-report-2026-11-01.csv"
        );
        assert_eq!(sanitise_file_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitise_file_name("a\\b\\c.txt"), "c.txt");
        assert_eq!(sanitise_file_name("bad<>:\"|?*name.pdf"), "badname.pdf");
        assert_eq!(sanitise_file_name("ñandú cambios.pdf"), "ñandú cambios.pdf");
        assert_eq!(sanitise_file_name("line\nbreak\u{7}.log"), "linebreak.log");
    }

    #[test]
    fn a_name_that_would_be_empty_or_dangerous_gets_a_safe_one() {
        assert_eq!(sanitise_file_name(""), FALLBACK_NAME);
        assert_eq!(sanitise_file_name(".."), FALLBACK_NAME);
        assert_eq!(sanitise_file_name("..."), FALLBACK_NAME);
        assert_eq!(sanitise_file_name("  .hidden  "), "hidden");
        assert_eq!(sanitise_file_name("con.txt"), "_con.txt");
        assert_eq!(sanitise_file_name("LPT1"), "_LPT1");
        assert_eq!(sanitise_file_name("trailing dot."), "trailing dot");
    }

    #[test]
    fn a_long_name_is_cut_at_a_character_boundary_and_keeps_its_extension() {
        let long = format!("{}.pdf", "ñ".repeat(100));
        let cut = sanitise_file_name(&long);
        assert!(cut.len() <= MAX_NAME_BYTES, "{} bytes", cut.len());
        assert!(cut.ends_with(".pdf"));
        assert!(cut.starts_with('ñ'));
        assert!(std::str::from_utf8(cut.as_bytes()).is_ok());
    }

    #[test]
    fn a_name_is_never_saved_over_an_existing_file() {
        let dir = scratch("files-unique");
        let first =
            create_unique_file(&dir, "report.csv", b"first").expect("the first file is written");
        let second =
            create_unique_file(&dir, "report.csv", b"second").expect("a second file is written");
        let third =
            create_unique_file(&dir, "report.csv", b"third").expect("a third file is written");

        assert_eq!(first.file_name().unwrap(), "report.csv");
        assert_eq!(second.file_name().unwrap(), "report (1).csv");
        assert_eq!(third.file_name().unwrap(), "report (2).csv");
        assert_eq!(
            fs::read(&first).unwrap(),
            b"first",
            "the first file keeps its bytes"
        );
        assert_eq!(fs::read(&second).unwrap(), b"second");
        assert_eq!(fs::read(&third).unwrap(), b"third");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_without_an_extension_gets_the_suffix_at_its_end() {
        let dir = scratch("files-no-extension");
        create_unique_file(&dir, "notes", b"a").unwrap();
        let second = create_unique_file(&dir, "notes", b"b").unwrap();
        assert_eq!(second.file_name().unwrap(), "notes (1)");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_header_name_is_percent_decoded_and_malformed_escapes_are_refused() {
        assert_eq!(percent_decode("a%20b.txt").as_deref(), Some("a b.txt"));
        assert_eq!(
            percent_decode("%C3%B1andu.pdf").as_deref(),
            Some("ñandu.pdf")
        );
        assert_eq!(percent_decode("plain.csv").as_deref(), Some("plain.csv"));
        assert_eq!(percent_decode("%zz"), None);
        assert_eq!(percent_decode("broken%"), None);
        assert_eq!(
            percent_decode("%FF"),
            None,
            "bytes that are not UTF-8 are refused"
        );
    }
}
