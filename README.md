# inih-rs

A safe, idiomatic Rust port of [inih](https://github.com/benhoyt/inih) (INI Not
Invented Here) release **r63** (BSD-3-Clause), with the same parsing behaviour.

```rust
use inih_rs::native::parse_str;

let doc = parse_str("[user]\nname = Ben  ; inline comment\ncolour: blue\n");
assert_eq!(doc.get("user", "name"), Some("Ben"));
assert_eq!(doc.get("user", "colour"), Some("blue"));
assert_eq!(doc.first_error_line, None);
```

Two APIs:

* `inih_rs::native` - collects a `Document` of `Entry` values (`&str`, line
  numbers, real `io::Error`s).
* `inih_rs::c_compat` - the C API shape: byte slices, a `bool`-returning
  handler, and the C return codes (`0`, error line, `-1`, `-3`).

Every inih compile-time option is a field of `Config`, so one build can parse
with several option sets.

The crate is `#![forbid(unsafe_code)]`. See [PORTING.md](PORTING.md) for the
approach, the behaviour differences, the unsafe-free proof and the C vs Rust
benchmarks.

## Benchmarks

Same input (200 000 lines, 3.90 MiB), best of 5 runs at nanosecond resolution,
same handler work on each side, `cc -O2`:

* `c_compat::parse_bytes`: 10.1 ms (386 MiB/s), about **1.9x faster than C**
  (C: 18.5 ms, 210 MiB/s).
* `native::parse_str`: 50.2 ms (78 MiB/s), about **2.7x SLOWER than C**.

The native API builds a `String` for every section, name and value, so it is
slower than C. Use `c_compat` when you want the C cost model.

## Build and test

```sh
cargo test                                    # pure Rust, 0 C comparisons
cargo test --features c-oracle                # differential run against C (needs a C compiler)
cargo run --release --features c-oracle --example bench
```

Plain `cargo test` runs 0 comparisons against the C parser: it needs no C
compiler and only runs the pure-Rust tests. `cargo test --features c-oracle` is
the differential run. It compiles the unmodified `upstream/ini.c` once per inih
configuration (11 binaries via `build.rs` and 19 in the audit suite, `-O2`) and compares the two parsers byte for byte.

`upstream/` is the unmodified upstream source at tag r63, kept for reference
and used as the test fixture and as the C side of the differential tests.

## How this port was made

An AI coding agent running a free hosted model wrote this port, and a separate AI review checked it: unsafe-free on
every target, differential tests against the unmodified C original (vendored in `upstream/`), clippy clean, and
benchmarks re-run. See `PORTING.md` for the behaviour differences. Issues and corrections are welcome.
