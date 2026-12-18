//! Tests for the Rust-native API and for the documented behaviour
//! differences between it and the C original.
#![forbid(unsafe_code)]

mod support;

use inih_rs::c_compat;
use inih_rs::native;
use inih_rs::Config;

#[test]
fn parses_sections_and_pairs() {
    let doc = native::parse_str("; header\n[user]\nname = Ben Hoyt\nemail = ben@example.com\n");
    assert!(doc.is_ok());
    assert_eq!(doc.sections(), vec!["user"]);
    assert_eq!(doc.get("user", "name"), Some("Ben Hoyt"));
    assert_eq!(doc.get("user", "email"), Some("ben@example.com"));
    assert_eq!(
        doc.entries[0].lineno, 3,
        "comment is line 1, section line 2"
    );
    assert_eq!(doc.entries[1].lineno, 4);
}

#[test]
fn empty_section_before_first_header() {
    let doc = native::parse_str("top = 1\n[user]\nname = Ben\n");
    assert_eq!(doc.get("", "top"), Some("1"));
    assert_eq!(doc.sections(), vec!["", "user"]);
}

#[test]
fn inline_comments_and_whitespace() {
    let doc = native::parse_str("[s]\n  k  =  a b  ; note\nj = c;d\n");
    assert_eq!(doc.get("s", "k"), Some("a b"));
    assert_eq!(doc.get("s", "j"), Some("c;d"), "no space means no comment");
}

#[test]
fn colon_separator_and_multiline_values() {
    let doc = native::parse_str("[s]\nkey: one\n    two\n\tthree\n");
    let values: Vec<Option<&str>> = doc
        .entries
        .iter()
        .filter(|e| e.name == "key")
        .map(|e| e.value.as_deref())
        .collect();
    assert_eq!(values, vec![Some("one"), Some("two"), Some("three")]);
}

#[test]
fn last_value_wins_for_repeated_names() {
    let doc = native::parse_str("[s]\nk = 1\nk = 2\n");
    assert_eq!(doc.get("s", "k"), Some("2"));
    assert_eq!(doc.entries.len(), 2);
}

#[test]
fn error_line_does_not_stop_parsing() {
    let doc = native::parse_str("[s]\na=1\nbad line\nc=3\n");
    assert_eq!(doc.first_error_line, Some(3));
    assert_eq!(doc.get("s", "a"), Some("1"));
    assert_eq!(doc.get("s", "c"), Some("3"));
    assert!(!doc.is_ok());
}

#[test]
fn missing_file_is_an_io_error() {
    let error = native::parse_file("definitely-not-here.ini").unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn parses_upstream_example_file() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("upstream/examples/test.ini");
    let doc = native::parse_file(&path).expect("read test.ini");
    assert!(doc.is_ok());
    assert_eq!(doc.get("protocol", "version"), Some("6"));
    assert_eq!(doc.get("user", "name"), Some("Bob Smith"));
}

#[test]
fn allow_no_value_gives_none() {
    let cfg = Config {
        allow_no_value: true,
        ..Config::default()
    };
    let doc = native::parse_str_with("[s]\nflag\nk = 1\n", &cfg);
    assert_eq!(doc.get("s", "flag"), None);
    assert_eq!(doc.entries[0].name, "flag");
    assert_eq!(doc.entries[0].value, None);
    assert_eq!(doc.get("s", "k"), Some("1"));
}

#[test]
fn parse_reader_with_uses_config() {
    let cfg = Config {
        allow_no_value: true,
        ..Config::default()
    };
    let input = std::io::Cursor::new(b"[s]\nflag\nk = 1\n".to_vec());
    let doc = native::parse_reader_with(input, &cfg).expect("parse stream");
    assert!(doc.is_ok());
    assert_eq!(doc.get("s", "flag"), None);
    assert_eq!(doc.entries[0].name, "flag");
    assert_eq!(doc.entries[0].value, None);
    assert_eq!(doc.get("s", "k"), Some("1"));

    let strict =
        native::parse_reader(std::io::Cursor::new(b"[s]\nflag\n".to_vec())).expect("parse stream");
    assert_eq!(strict.first_error_line, Some(2));
}

#[test]
fn parse_file_with_uses_config() {
    let cfg = Config {
        allow_no_value: true,
        ..Config::default()
    };
    let path = std::env::temp_dir().join(format!(
        "inih-rs-parse-file-with-{}.ini",
        std::process::id()
    ));
    std::fs::write(&path, "[s]\nflag\nk = 1\n").expect("write temp file");
    let doc = native::parse_file_with(&path, &cfg).expect("parse file");
    let _ = std::fs::remove_file(&path);
    assert!(doc.is_ok());
    assert_eq!(doc.get("s", "flag"), None);
    assert_eq!(doc.entries[0].name, "flag");
    assert_eq!(doc.entries[0].value, None);
    assert_eq!(doc.get("s", "k"), Some("1"));
}

// ---------------------------------------------------------------------------
// Documented behaviour differences (see PORTING.md). Each difference gets a
// test that shows what the C original does next to what the Rust API does.
// ---------------------------------------------------------------------------

/// Difference 1: a section name longer than `max_section` is cut at byte 49 in
/// C, which can split a UTF-8 character. The byte-level API matches C exactly;
/// the native API has to turn the broken sequence into U+FFFD because Rust
/// strings are always valid UTF-8.
#[test]
fn difference_truncated_utf8_section() {
    let mut input = b"[".to_vec();
    input.extend(std::iter::repeat(b'a').take(48));
    input.extend_from_slice("éé".as_bytes());
    input.extend_from_slice(b"]\nk=1\n");

    let mut raw = Vec::new();
    c_compat::parse_bytes(&input, &Config::default(), |event| {
        raw = event.section.to_vec();
        true
    });
    assert_eq!(raw.len(), 49);
    assert!(
        std::str::from_utf8(&raw).is_err(),
        "C truncation can split a character"
    );

    let doc = native::parse_str(std::str::from_utf8(&input).unwrap());
    let section = &doc.entries[0].section;
    assert!(section.ends_with('\u{FFFD}'), "section: {section:?}");
    assert_eq!(section.chars().count(), 49, "48 'a' plus one replacement");
}

/// Difference 2: `-2` (allocation failure) cannot happen, because the port has
/// no raw buffers. The constants exist so callers migrating from C compile.
#[test]
fn difference_no_allocation_error() {
    assert_eq!(c_compat::ERR_ALLOC, -2);
    assert_eq!(c_compat::ERR_OPEN, -1);
    assert_eq!(c_compat::ERR_READ, -3);
}

/// Difference 3: the native API reports real `io::Error`s, the C-compatible one
/// keeps the numeric codes. Same input, two ways to say it.
#[test]
fn difference_io_error_shapes() {
    let path = "definitely-not-here.ini";
    assert_eq!(
        c_compat::parse_file(path, &Config::default(), |_| true),
        c_compat::ERR_OPEN
    );
    let error = native::parse_file(path).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

/// Difference 5: an option that would make C read out of bounds panics instead.
/// inih with `INI_MAX_LINE=1` calls `fgets()` with size 1, never returns, and
/// indexes `line[offset-1]` with `offset == 0` (undefined behaviour).
#[test]
#[should_panic(expected = "max_line must be at least 2")]
fn difference_invalid_config_panics() {
    let cfg = Config {
        max_line: 1,
        ..Config::default()
    };
    let _ = native::parse_str_with("[s]\nk=1\n", &cfg);
}

/// Preserved quirk: a line that exactly fills the buffer and ends at EOF with
/// no newline reports no error, because inih only sets the error when the
/// follow-up read returns data. One byte more is an error. C agrees; the two
/// cases are also in the differential tests.
#[test]
fn quirk_long_line_at_eof_has_no_error() {
    let fills_buffer = format!("k={}", "v".repeat(197));
    assert_eq!(
        fills_buffer.len(),
        199,
        "INI_MAX_LINE - 1 bytes, no newline"
    );
    let doc = native::parse_str(&fills_buffer);
    assert_eq!(doc.first_error_line, None, "C reports no error here");
    assert_eq!(doc.get("", "k").map(str::len), Some(197));

    let one_byte_more = format!("k={}", "v".repeat(198));
    let doc = native::parse_str(&one_byte_more);
    assert_eq!(doc.first_error_line, Some(1));
    assert_eq!(doc.get("", "k").map(str::len), Some(197), "tail is dropped");
}

/// Difference 4: a caller that ignores "new section" events cannot see them in
/// the native API, which keeps only name/value pairs.
#[test]
fn difference_new_section_events_are_c_compat_only() {
    let cfg = Config {
        call_handler_on_new_section: true,
        ..Config::default()
    };
    let mut sections_seen = Vec::new();
    c_compat::parse_bytes(b"[a]\nk=1\n[b]\nj=2\n", &cfg, |event| {
        if event.name.is_none() {
            sections_seen.push(String::from_utf8_lossy(event.section).into_owned());
        }
        true
    });
    assert_eq!(sections_seen, vec!["a", "b"]);

    let doc = native::parse_str("[a]\nk=1\n[b]\nj=2\n");
    assert_eq!(doc.sections(), vec!["a", "b"]);
    assert_eq!(doc.entries.len(), 2);
}
