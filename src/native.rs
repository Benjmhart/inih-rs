//! The Rust-native API: collect entries, then look them up.
//!
//! inih is SAX-style because C has no cheap way to build a document. In Rust a
//! `Vec<Entry>` is the natural shape for a config file, so this module parses
//! into a [`Document`] and also keeps inih's "first error line" result.
//!
//! Differences from the C API, all intentional and documented in `PORTING.md`:
//!
//! * Values are `String`s, so the caller does not have to copy them out of a
//!   callback.
//! * I/O errors are real [`std::io::Error`]s instead of the codes `-1`/`-3`.
//! * Invalid UTF-8 in section or name names becomes U+FFFD (C would hand out
//!   the raw bytes); use [`crate::c_compat`] if you need the raw bytes.
//! * "New section" calls (inih's `INI_CALL_HANDLER_ON_NEW_SECTION`) are not
//!   part of [`Entry`]; use [`crate::c_compat`] for them.

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

use crate::config::Config;
use crate::engine::{self, Sink};
use crate::reader::{ReaderLineReader, SliceReader};

/// One `name=value` pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Section name; empty before the first section header.
    pub section: String,
    /// Name, with surrounding whitespace and inline comments removed.
    pub name: String,
    /// Value, or `None` when [`Config::allow_no_value`] is on and the line had
    /// no `=` or `:`.
    pub value: Option<String>,
    /// Line number, starting at 1.
    pub lineno: u32,
}

/// A parsed input: every entry, plus inih's "first error line" result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    /// Entries in the order the handler saw them. Repeated names appear again.
    pub entries: Vec<Entry>,
    /// Line number of the first error, if the input had one.
    ///
    /// Like inih, an error does not stop parsing: `entries` holds what could
    /// be read.
    pub first_error_line: Option<u32>,
}

impl Document {
    /// Return the value of the last `name` in `section`.
    ///
    /// inih reports every pair, so for a repeated name this returns the one
    /// that came last, the same as Python's `configparser`.
    pub fn get(&self, section: &str, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.section == section && entry.name == name)
            .and_then(|entry| entry.value.as_deref())
    }

    /// Section names in the order they first appear, without repeats.
    pub fn sections(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for entry in &self.entries {
            if !names.contains(&entry.section.as_str()) {
                names.push(&entry.section);
            }
        }
        names
    }

    /// True if the input had no errors.
    pub fn is_ok(&self) -> bool {
        self.first_error_line.is_none()
    }
}

struct Collect<'a> {
    entries: &'a mut Vec<Entry>,
}

impl Sink for Collect<'_> {
    fn event(
        &mut self,
        section: &[u8],
        name: Option<&[u8]>,
        value: Option<&[u8]>,
        lineno: u32,
    ) -> bool {
        // A "new section" call has no name; the native API does not model it.
        if let Some(name) = name {
            self.entries.push(Entry {
                section: String::from_utf8_lossy(section).into_owned(),
                name: String::from_utf8_lossy(name).into_owned(),
                value: value.map(|v| String::from_utf8_lossy(v).into_owned()),
                lineno,
            });
        }
        true
    }
}

/// Parse a string with the default [`Config`].
pub fn parse_str(input: &str) -> Document {
    parse_str_with(input, &Config::default())
}

/// Parse a string with a given [`Config`].
pub fn parse_str_with(input: &str, cfg: &Config) -> Document {
    let mut entries = Vec::new();
    let mut reader = SliceReader::new(input.as_bytes());
    let code = {
        let mut sink = Collect {
            entries: &mut entries,
        };
        engine::parse(&mut reader, cfg, &mut sink)
    };
    Document {
        entries,
        first_error_line: if code > 0 { Some(code as u32) } else { None },
    }
}

/// Parse from a stream with the default [`Config`].
///
/// The error is the stream's own error, not a code.
pub fn parse_reader(input: impl Read) -> io::Result<Document> {
    parse_reader_with(input, &Config::default())
}

/// Parse from a stream with a given [`Config`].
///
/// The error is the stream's own error, not a code.
pub fn parse_reader_with(input: impl Read, cfg: &Config) -> io::Result<Document> {
    let mut entries = Vec::new();
    let mut reader = ReaderLineReader::new(BufReader::new(input));
    let code = {
        let mut sink = Collect {
            entries: &mut entries,
        };
        engine::parse(&mut reader, cfg, &mut sink)
    };
    if let Some(error) = reader.take_error() {
        return Err(error);
    }
    Ok(Document {
        entries,
        first_error_line: if code > 0 { Some(code as u32) } else { None },
    })
}

/// Parse a file with the default [`Config`].
///
/// A missing file gives the platform's `io::Error`.
pub fn parse_file(path: impl AsRef<Path>) -> io::Result<Document> {
    parse_file_with(path, &Config::default())
}

/// Parse a file with a given [`Config`].
///
/// A missing file gives the platform's `io::Error`.
pub fn parse_file_with(path: impl AsRef<Path>, cfg: &Config) -> io::Result<Document> {
    parse_reader_with(File::open(path)?, cfg)
}
