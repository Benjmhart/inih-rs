//! A safe, idiomatic Rust port of [inih](https://github.com/benhoyt/inih)
//! (INI Not Invented Here), release r63.
//!
//! inih is a small SAX-style INI parser: it calls a handler for every
//! `name=value` pair and keeps no state of its own. This crate keeps the same
//! parsing behaviour byte for byte, in two APIs:
//!
//! * [`native`] - collects entries into a [`native::Document`] and gives you
//!   `&str` values, line numbers and real [`std::io::Error`]s.
//! * [`c_compat`] - the C API shape: raw byte slices, a `bool`-returning
//!   callback, and the C return codes (`0`, positive error line, `-1`, `-3`).
//!
//! # Example
//!
//! ```
//! use inih_rs::native::parse_str;
//!
//! let doc = parse_str("; config\n[user]\nname = Ben  ; inline comment\ncolour: blue\n");
//! assert_eq!(doc.first_error_line, None);
//! assert_eq!(doc.get("user", "name"), Some("Ben"));
//! assert_eq!(doc.get("user", "colour"), Some("blue"));
//! ```
//!
//! # Safety
//!
//! The crate forbids `unsafe` (see `#![forbid(unsafe_code)]` below), so the
//! compiler rejects any unsafe block in it.
//!
//! # Compatibility notes
//!
//! The compile-time options of inih are [`Config`] fields here, so one build
//! can parse with several option sets. See `PORTING.md` for the behaviour
//! differences that remain (they are all documented and tested).
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(missing_debug_implementations)]

pub mod c_compat;
pub mod config;
pub mod native;

mod engine;
mod reader;

pub use config::Config;
