//! The C API shape: byte slices, a `bool`-returning callback, C return codes.
//!
//! `ini_parse()`, `ini_parse_file()`, `ini_parse_stream()` and
//! `ini_parse_string()` all map to functions here. The differences from the C
//! header are Rust conventions only: slices instead of NUL-terminated pointers,
//! and `bool` instead of `int` for the handler result.
//!
//! There is deliberately no `extern "C"` ABI in this crate: calling a C
//! callback through a function pointer needs `unsafe`, and the crate is
//! `#![forbid(unsafe_code)]`. This module keeps the *shape and semantics* of
//! the C API instead, which is what the differential tests check.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use crate::config::Config;
use crate::engine::{self, Sink};
use crate::reader::{ReaderLineReader, SliceReader};

/// Success.
pub const OK: i32 = 0;
/// File open error (C: `-1`).
pub const ERR_OPEN: i32 = -1;
/// Memory allocation error (C: `-2`). Never returned: the Rust port does not
/// hand out raw buffers, so allocation failure aborts the process instead.
pub const ERR_ALLOC: i32 = -2;
/// File read error (C: `-3`).
pub const ERR_READ: i32 = -3;

/// One `ini_handler` call, borrowing the parser's buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event<'a> {
    /// Current section name, empty before the first section (never `None`).
    pub section: &'a [u8],
    /// Name, or `None` for a "new section" call.
    pub name: Option<&'a [u8]>,
    /// Value, or `None` for a "new section" call and for a name without a value.
    pub value: Option<&'a [u8]>,
    /// Line number, starting at 1.
    pub lineno: u32,
}

struct CallbackSink<F>(F);

impl<F: FnMut(Event<'_>) -> bool> Sink for CallbackSink<F> {
    fn event(
        &mut self,
        section: &[u8],
        name: Option<&[u8]>,
        value: Option<&[u8]>,
        lineno: u32,
    ) -> bool {
        (self.0)(Event {
            section,
            name,
            value,
            lineno,
        })
    }
}

/// Same as C `ini_parse_string()`: parse a whole string.
///
/// Returns 0 on success, or the line number of the first error. Negative codes
/// cannot happen here because there is no file and no allocation.
pub fn parse_str(input: &str, cfg: &Config, handler: impl FnMut(Event<'_>) -> bool) -> i32 {
    parse_bytes(input.as_bytes(), cfg, handler)
}

/// Same as `ini_parse_string()` but for raw bytes, which may not be UTF-8.
pub fn parse_bytes(input: &[u8], cfg: &Config, mut handler: impl FnMut(Event<'_>) -> bool) -> i32 {
    let mut reader = SliceReader::new(input);
    let mut sink = CallbackSink(&mut handler);
    engine::parse(&mut reader, cfg, &mut sink)
}

/// Same as C `ini_parse_file()`: parse from a stream, returning [`ERR_READ`]
/// if the stream reports an error.
pub fn parse_reader(
    input: impl Read,
    cfg: &Config,
    mut handler: impl FnMut(Event<'_>) -> bool,
) -> i32 {
    let mut reader = ReaderLineReader::new(BufReader::new(input));
    let code = {
        let mut sink = CallbackSink(&mut handler);
        engine::parse(&mut reader, cfg, &mut sink)
    };
    if reader.take_error().is_some() {
        ERR_READ
    } else {
        code
    }
}

/// Same as C `ini_parse()`: open the file, then parse it.
///
/// Returns [`ERR_OPEN`] if the file cannot be opened.
pub fn parse_file(
    path: impl AsRef<Path>,
    cfg: &Config,
    handler: impl FnMut(Event<'_>) -> bool,
) -> i32 {
    let path: &Path = path.as_ref();
    match File::open(path) {
        Ok(file) => parse_reader(file, cfg, handler),
        Err(_) => ERR_OPEN,
    }
}
