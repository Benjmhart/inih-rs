//! Property-style differential test over generated inputs.
//!
//! A deterministic pseudo-random generator builds inputs from INI syntax
//! bytes, including whitespace oddities, NUL bytes, BOM bytes, high bytes and
//! runs long enough to cross the line-buffer boundary. Both parsers must
//! produce the same event stream, and the Rust native API must not panic.
//!
//! Run with: `cargo test --features c-oracle`
#![forbid(unsafe_code)]

mod support;

#[cfg(feature = "c-oracle")]
use support::{frame_many, run_oracle, rust_dump};

use inih_rs::native;
#[cfg(feature = "c-oracle")]
use inih_rs::Config;

/// Linear congruential generator: deterministic, no dependencies.
struct Rng(u64);

impl Rng {
    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.next_u32() % limit
    }
}

/// Bytes that the parser treats specially, plus filler.
const ALPHABET: &[u8] = b"abcXYZ019 \t\r\n=:;#[]\x0b\x0c\x00\xef\xbb\xbf\xc3\xa9\x7f\xff";

fn gen_case(rng: &mut Rng) -> Vec<u8> {
    let len = rng.below(400) as usize;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        if rng.below(24) == 0 {
            // A run long enough to overflow the 200-byte line buffer.
            let run = 150 + rng.below(120) as usize;
            let byte = ALPHABET[rng.below(ALPHABET.len() as u32) as usize];
            out.extend(std::iter::repeat(byte).take(run));
        } else {
            out.push(ALPHABET[rng.below(ALPHABET.len() as u32) as usize]);
        }
    }
    out
}

fn cases(count: usize) -> Vec<Vec<u8>> {
    let mut rng = Rng(0x1234_5678_9abc_def0);
    (0..count).map(|_| gen_case(&mut rng)).collect()
}

/// Compare the whole framed event stream against the C oracle.
#[cfg(feature = "c-oracle")]
fn check(case_list: &[Vec<u8>], variant: &str, cfg: &Config) {
    let expected = run_oracle(variant, &["dumpmany"], &frame_many(case_list));
    let mut actual = String::new();
    for (index, case) in case_list.iter().enumerate() {
        actual.push_str(&format!("C {index}\n"));
        actual.push_str(&rust_dump(cfg, case));
    }
    if String::from_utf8_lossy(&expected) != actual {
        let want = String::from_utf8_lossy(&expected);
        let first_bad = want
            .lines()
            .zip(actual.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        let context: Vec<&str> = want.lines().skip(first_bad).take(6).collect();
        let got: Vec<&str> = actual.lines().skip(first_bad).take(6).collect();
        panic!(
            "variant {variant}: generated input differs at output line {first_bad}\nwant:\n{}\ngot:\n{}",
            context.join("\n"),
            got.join("\n")
        );
    }
}

#[cfg(feature = "c-oracle")]
#[test]
fn generated_inputs_match_c_default() {
    let case_list = cases(300);
    check(&case_list, "default", &Config::default());
}

#[cfg(feature = "c-oracle")]
#[test]
fn generated_inputs_match_c_small_line_buffer() {
    let case_list = cases(200);
    check(
        &case_list,
        "maxline20",
        &Config {
            max_line: 20,
            ..Config::default()
        },
    );
}

#[cfg(feature = "c-oracle")]
#[test]
fn generated_inputs_match_c_no_value_and_no_multiline() {
    let case_list = cases(200);
    check(
        &case_list,
        "novalue",
        &Config {
            allow_no_value: true,
            ..Config::default()
        },
    );
    check(
        &case_list,
        "multiline0",
        &Config {
            multiline: false,
            ..Config::default()
        },
    );
}

/// The native API must accept any UTF-8 input without panicking, be
/// deterministic, and report sane line numbers.
///
/// The bound is the number of input bytes, not the number of `\n` lines:
/// inih counts one line per `fgets()` call, so one physical line gives several
/// line numbers when the buffer fills up and the line contains a NUL byte
/// (the NUL hides the missing newline from the long-line check). The C parser
/// does the same, and `diff_c.rs` checks that the two agree.
#[test]
fn native_api_properties() {
    let case_list = cases(300);
    for case in &case_list {
        let text = String::from_utf8_lossy(case);
        let first = native::parse_str(&text);
        let second = native::parse_str(&text);
        assert_eq!(first, second, "parse is not deterministic");

        let max_lineno = u32::try_from(case.len()).unwrap().max(1);
        if let Some(line) = first.first_error_line {
            assert!(line >= 1, "error line must start at 1");
            assert!(line <= max_lineno, "error line {line} > {max_lineno}");
        }
        let mut previous = 0;
        for entry in &first.entries {
            assert!(entry.lineno >= 1 && entry.lineno <= max_lineno);
            assert!(entry.lineno >= previous, "line numbers go backwards");
            previous = entry.lineno;
        }
    }
}

/// A long run of one byte must not make the port quadratic in a way that
/// changes behaviour: the tail is dropped and the error line is the first
/// long line, exactly like C.
#[cfg(feature = "c-oracle")]
#[test]
fn long_line_property_matches_c() {
    for filler in [b'x', b' ', b'=', b';', 0u8] {
        for len in [0usize, 1, 16, 17, 198, 199, 200, 201, 400] {
            let mut case = b"[s]\n".to_vec();
            case.push(b'k');
            case.push(b'=');
            case.extend(std::iter::repeat(filler).take(len));
            case.extend_from_slice(b"\nafter=1\n");
            let expected = run_oracle("default", &["dumpstr"], &case);
            let actual = rust_dump(&Config::default(), &case);
            assert_eq!(
                String::from_utf8_lossy(&expected),
                actual,
                "filler {filler:?}, length {len}"
            );
        }
    }
}
