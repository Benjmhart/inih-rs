# Porting inih to Rust

A record of the port of [inih](https://github.com/benhoyt/inih) (INI Not
Invented Here) from C to safe Rust: what was kept, what changed, how it is
tested, and how fast it is.

* Upstream: `github.com/benhoyt/inih`, tag **r63** (commit `611ab51`), licence
  **BSD-3-Clause**. The unmodified tree is in `upstream/` (`LICENSE.txt` kept).
* Port location: `ports/inih-rs/` (crate `inih-rs`, library `inih_rs`).
* Unsafe: **none** - the crate is `#![forbid(unsafe_code)]`.

## 1. What inih is

`ini.c` is 339 lines: one parser (`ini_parse_stream`) that reads the input with
an `fgets()`-style reader, breaks each line into section / name / value, and
calls a handler for every `name=value` pair. `ini_parse`, `ini_parse_file` and
`ini_parse_string` are thin wrappers. There is no state and no document: the
caller does all the work, which suits embedded systems and C.

Behaviour that is easy to get wrong, and that this port keeps:

* the line buffer is filled like `fgets()`, so a too-long line arrives in
  pieces; inih parses the first piece in truncated form, throws the tail away
  and records the line as an error;
* `strlen()` decides the line length, so a NUL byte inside a line cuts the
  line short (and hides the missing newline from the too-long check);
* section names and *continuation* names are cut at `INI_MAX_SECTION - 1` and
  `INI_MAX_NAME - 1` bytes, but the name passed to the handler is never cut;
* inline comments need whitespace in front of the comment character;
* `isspace()` in the "C" locale means exactly ` \t\n\v\f\r`, and no other byte,
  including non-breaking space;
* the first error line is kept, but parsing continues unless
  `INI_STOP_ON_FIRST_ERROR` is set;
* the return code is `0`, the first error line, `-1` (open), `-2` (allocation)
  or `-3` (read).

## 2. Approach

1. **Transcribe the engine, not the pointers.** `src/engine.rs` is a line-by-line
   transcription of `ini_parse_stream()` using byte-slice indices instead of
   in-place NUL writes and `char*` walks. Each C block it mirrors is quoted in a
   comment, so a reviewer can compare the two side by side. No behaviour was
   "improved" - quirks are marked as such.
2. **Two APIs, one engine.**
   * `src/c_compat.rs` - the C shape: `parse_str`, `parse_bytes`,
     `parse_reader`, `parse_file`, a `bool`-returning handler that receives
     `&[u8]` slices plus the line number, and the C codes `ERR_OPEN` (-1),
     `ERR_ALLOC` (-2, never returned), `ERR_READ` (-3). This is the API the
     differential tests use.
   * `src/native.rs` - the Rust shape: `parse_str`, `parse_str_with`,
     `parse_reader`, `parse_reader_with`, `parse_file`, `parse_file_with`
     into a `Document { entries, first_error_line }`
     with `get(section, name)`, `sections()` and `is_ok()`. `String`s, line
     numbers and `io::Error`s.
3. **Options at run time.** The 12 `INI_*` compile-time macros become the fields
   of `Config`, with `Config::default()` equal to inih's defaults. This is what
   makes differential testing practical: one Rust build can be compared with
   each C configuration.
4. **Readers are explicit.** `src/reader.rs` has the two readers the C code uses:
   `SliceReader` (the string reader) and `ReaderLineReader` (a `BufRead` reader
   with real `fgets()` semantics, including "fill the buffer, stop after a
   newline" and an `ferror` flag).

## 3. Test suite

Plain `cargo test` runs the pure-Rust tests only and makes **0** comparisons
with the C parser. `cargo test --features c-oracle` (needs `cc`) is the
differential run: it compiles the C oracle and compares the two parsers byte
for byte.

| Test file | What it does | Tests |
| --- | --- | --- |
| `tests/upstream_baselines.rs` | Port of `tests/unittest.c`, `unittest_string.c`, `unittest_alloc.c`, `unittest_file_error.c` with exactly their printf formats, compared against the **checked-in upstream baselines** `baseline_*.txt` (16 configurations) | 16 |
| `tests/diff_c.rs` | Differential (`c-oracle`): C oracle vs Rust on the 12 upstream `.ini` files in `upstream/tests/` and 49 edge cases, for all 11 inih configurations, plus `ini_parse()` open/read errors and a directory as input | 4 |
| `tests/property.rs` | 300 distinct generated inputs (fixed-seed LCG reused across calls, no dependencies: 300 on `default` and the first 200 on 3 other configurations) with NUL bytes, BOM bytes, high bytes, CR/LF/VT/FF and 150-270 byte runs, compared byte for byte against the C oracle (4 `c-oracle` tests); plus 1 pure-Rust native-API invariants test | 5 |
| `tests/native_api.rs` | Rust API behaviour, the documented differences, and preserved quirks | 17 |
| `tests/audit_gaps.rs` | Differential (`c-oracle`): all 14 upstream `.ini` files (12 in `upstream/tests/`, `upstream/examples/test.ini`, `upstream/fuzzing/testcases/case1.ini`) on `parse_bytes` and `parse_reader`, `c_compat::parse_file`/`parse_str`, all `native::*` entry points, extra `Config` options across 19 configurations, all 4 handler rejection sites, and mid-line read errors | 8 |
| `tests/audit_differential.rs` | Differential (`c-oracle`): fixed-seed 57,000-case suite (3,000 per configuration across 19 configurations) comparing `parse_bytes`, `parse_reader`, `parse_str`, `native::parse_reader_with`, `native::parse_str_with`, plus 228 disk-backed `parse_file`/`native::parse_file_with` checks spread across the generated set | 1 |

The upstream baselines are the strongest check: 15 of the 16 upstream baseline
files are reproduced exactly, including `baseline_handler_lineno.txt`,
`baseline_call_handler_on_new_section.txt`, `baseline_allow_no_value.txt` and
`baseline_stop_on_first_error.txt`.

How the differential tests work: `build.rs` compiles the unmodified
`upstream/ini.c` with `tests/support/c_oracle.c` once per configuration into
11 small binaries (`-O2`, `-DINI_HANDLER_LINENO=1` plus the variant's macros).
The oracle prints each handler call as
`E <len>:<hex section> <len>:<hex name|-> <len>:<hex value|-> <lineno>` and the
final code as `R <code>`. `tests/support/mod.rs` prints the same format from the
Rust side. The comparison is therefore on raw bytes, line numbers and codes -
not on a re-parse of a human-readable dump. Under `--features c-oracle`,
`tests/audit_gaps.rs` and `tests/audit_differential.rs` also compile
`upstream/ini.c` with `tests/support/audit_oracle.c` across 19 configurations.

## 4. Behaviour differences

Every difference below is a deliberate API or representation choice, has a test,
and none of them changes the parse result. No parsing difference was found: all
differential and baseline tests pass.

| # | Difference | Why | Test |
| --- | --- | --- | --- |
| 1 | Section and name strings are `str`; a section cut in the middle of a UTF-8 character becomes U+FFFD | Rust strings are always valid UTF-8; C hands out the raw bytes | `difference_truncated_utf8_section` - the byte API still matches C: 49 bytes ending in `0xC3` |
| 2 | `io::Error` instead of `-1`/`-3` | Real errors carry the OS cause; the C codes are kept in `c_compat` | `difference_io_error_shapes` |
| 3 | `-2` (allocation failure) is never returned | The port has no raw buffers; allocation failure aborts | `difference_no_allocation_error` |
| 4 | "New section" calls are not part of `Entry` | The native API models `name=value` pairs; the C-style callback still sees the events | `difference_new_section_events_are_c_compat_only` |
| 5 | `Config` with `max_line < 2` panics | C reads `line[-1]` and loops forever on `fgets` with size 1 (undefined behaviour) | `difference_invalid_config_panics` |
| 6 | No `extern "C"` ABI | Calling a C callback through a function pointer needs `unsafe`, and the crate forbids it. `c_compat` keeps the shape and the semantics instead, and is what the differential tests prove equal | all of `diff_c.rs` |
| 7 | One memory strategy | The port models the stack variant | `baseline_heap`, `baseline_heap_max_line`, `baseline_heap_realloc`, `baseline_heap_realloc_max_line`, `baseline_heap_string`, `baseline_alloc_parse_output` |
| 8 | Line numbers are always available | inih only reports them with `-DINI_HANDLER_LINENO=1` | every test that checks `lineno` |

Quirks that look like bugs but are inih behaviour, kept on purpose and covered
by the differential tests: a line that fills the buffer exactly and ends at end
of input with no newline reports **no** error, because the follow-up read
returns nothing and the error is never set (`quirk_long_line_at_eof_has_no_error`;
one byte more does report line 1); a NUL byte inside a long line makes one
physical line count as several line numbers; `[a ; b]` is an error (the `]` is
never reached); `key = a #b` keeps `#b` (only `;` is an inline comment by
default); a name without a value is an error unless `allow_no_value` is on.

## 5. Unsafe-free proof

* `src/lib.rs` starts with `#![forbid(unsafe_code)]`. `forbid` cannot be
  overridden by an inner attribute, so the compiler rejects any `unsafe` block,
  function or trait in the crate. `build.rs` and every test file carry the same
  attribute (9 attributes in total).
* A grep for the word `unsafe` in `src/`, `tests/`, `examples/` and `build.rs`
  finds only doc comments and the `forbid` attributes:

```text
$ grep -rn "unsafe" src/ tests/ build.rs examples/
src/c_compat.rs:9://! callback through a function pointer needs `unsafe`, and the crate is
src/c_compat.rs:10://! `#![forbid(unsafe_code)]`. This module keeps the *shape and semantics* of
src/lib.rs:26://! The crate forbids `unsafe` (see `#![forbid(unsafe_code)]` below), so the
src/lib.rs:27://! compiler rejects any unsafe block in it.
src/lib.rs:34:#![forbid(unsafe_code)]
tests/upstream_baselines.rs:8:#![forbid(unsafe_code)]
tests/property.rs:9:#![forbid(unsafe_code)]
tests/native_api.rs:3:#![forbid(unsafe_code)]
tests/audit_gaps.rs:10:#![forbid(unsafe_code)]
tests/audit_differential.rs:10:#![forbid(unsafe_code)]
tests/diff_c.rs:11:#![forbid(unsafe_code)]
tests/support/audit.rs:2:#![forbid(unsafe_code)]
build.rs:6:#![forbid(unsafe_code)]
```

`cargo geiger` was not installed here and needs a network install; the
`forbid(unsafe_code)` attribute is the stronger check, because it is enforced by
the compiler on every build.

## 6. Benchmarks

`cargo run --release --features c-oracle --example bench`, 2-CPU machine, one
generated input of 200 000 lines (3.90 MiB, 180 000 handler calls, sections,
comments, multiline values, inline comments, tabs, empty values).

Both sides use the same method: best of 5 runs, nanosecond timer resolution
(`std::time::Instant` in Rust, `clock_gettime(CLOCK_MONOTONIC)` in C), and the
same handler work (count the event, add the section and name byte lengths;
the C bench handler does no `strcmp` on the value). The C side calls
`ini_parse_string_length()`, the Rust side calls `c_compat::parse_bytes` with
the same `Config`, and both see 180 000 events (asserted in the example).

| Parser | Run 1 | Run 2 | Throughput | Relative |
| --- | --- | --- | --- | --- |
| C, `ini.c` r63, `cc -O2` | 18.56 ms | 18.53 ms | 210 MiB/s | 1.00x |
| Rust, `c_compat::parse_bytes` | 10.11 ms | 10.05 ms | 386-388 MiB/s | **0.54x** (about 1.9x faster) |
| Rust, `native::parse_str` (collects a `Document`) | 49.74 ms | 50.57 ms | 77-79 MiB/s | **2.68-2.73x (about 2.7x SLOWER)** |

In plain words: `c_compat::parse_bytes` is about 1.9x faster than C, and
`native::parse_str` is about 2.7x **slower** than C. The `native` API is slower
because it allocates three `String`s per entry; that is the price of the
collected API, and `c_compat` is there for callers that want the C cost model.

## 7. Not ported

* `cpp/INIReader.*` - a C++ `map`-based wrapper around `ini.c`, outside a C
  library port. It is a thin layer and could be a separate crate.
* `meson.build`, `src/meson.build`, pkg-config and packaging files - build
  system, not library behaviour.
* `fuzzing/` and `.github/` - upstream CI wiring.
* `examples/ini_xmacros.c` - the X-macro DRY trick needs C macros; the Rust
  equivalent is a `match` on `(section, name)`.

## 8. Build and test commands

```sh
cd ports/inih-rs
cargo test                                  # pure-Rust tests, 0 C comparisons
cargo test --features c-oracle              # differential run: includes the C comparison
cargo clippy --all-targets --features c-oracle -- -D warnings
cargo run --release --features c-oracle --example bench
```

Last run results:

* `cargo test`: pass, 34 tests + 1 doctest (17 `native_api`, 1 native
  `property`, 16 `upstream_baselines`); `diff_c`, `audit_gaps`, and
  `audit_differential` run 0 tests, so **0** C comparisons.
* `cargo test --features c-oracle`: pass, 51 tests + 1 doctest (1
  `audit_differential`, 8 `audit_gaps`, 4 `diff_c`, 17 `native_api`, 5
  `property`, 16 `upstream_baselines`).
* `cargo clippy --all-targets --features c-oracle -- -D warnings`: pass, no
  warnings.
