//! Fixed-seed differential fuzz test suite comparing `inih-rs` directly
//! against the unmodified `upstream/ini.c` oracle across all 19 configurations
//! and all public entry points.
//!
//! Run with: `cargo test --features c-oracle`. Without that feature this test
//! crate is empty, so a plain `cargo test` needs no C compiler. When
//! `c-oracle` is enabled, it fails loudly if the C compiler is unavailable or
//! any oracle invocation fails.
#![cfg(feature = "c-oracle")]
#![forbid(unsafe_code)]

#[path = "support/audit.rs"]
mod audit;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use audit::{
    all_upstream_ini_files, all_variants, assert_native_matches_c, frame_many, hex_encode,
    run_oracle, rust_dump_bytes, rust_dump_file, rust_dump_reader, rust_dump_str, split_many_dumps,
};
use inih_rs::native;
use inih_rs::Config;

const SEED: u64 = 0x517c_c1b7_2722_0a95;
const CASES_PER_VARIANT: usize = 3_000;
const MIN_TOTAL_CASES: usize = 50_000;
const MAX_SINGLE_INPUT: Duration = Duration::from_secs(1);
const FILE_CHECK_STRIDE: usize = 250;
const FILE_CHECK_OFFSET: usize = 25;
const FILE_CHECKS_PER_VARIANT: usize = CASES_PER_VARIANT / FILE_CHECK_STRIDE; // 12

/// Deterministic SplitMix64 PRNG (no external dependencies).
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next_u64() as usize) % limit
    }

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) != 0
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const INTERESTING_BYTES: &[u8] = &[
    b'a', b'b', b'z', b'0', b'9', b' ', b'\t', b'\r', b'\n', 0x0b, 0x0c, b'=', b':', b';', b'#',
    b'!', b'[', b']', 0x00, 0xef, 0xbb, 0xbf, 0xc2, 0xa0, 0xc3, 0xa9, 0xe2, 0x82, 0xac, 0xf0, 0x9f,
    0x98, 0x80, 0x7f, 0x80, 0xfe, 0xff,
];

const WHITESPACE_BYTES: &[u8] = &[b' ', b'\t', 0x0b, 0x0c, b'\r'];

fn append_bom_maybe(rng: &mut Rng, out: &mut Vec<u8>) {
    match rng.below(10) {
        0 => out.extend_from_slice(b"\xef\xbb\xbf"),
        1 => out.extend_from_slice(b"\xef\xbb"),
        2 => out.extend_from_slice(b"\xef"),
        3 => out.extend_from_slice(b"\xff\xfe"),
        4 => out.extend_from_slice(b"\xfe\xff"),
        _ => {}
    }
}

fn append_eol(rng: &mut Rng, out: &mut Vec<u8>) {
    match rng.below(6) {
        0 => out.push(b'\n'),
        1 => out.extend_from_slice(b"\r\n"),
        2 => out.push(b'\r'),
        3 => out.extend_from_slice(b"\n\n"),
        4 => out.extend_from_slice(b"\x00\n"),
        _ => {}
    }
}

fn gen_token(rng: &mut Rng, max_len: usize) -> Vec<u8> {
    let special: &[&[u8]] = &[b"REJECT", b"REJECT_NAME", b"REJECT_SEC", b"", b"a", b"key"];
    if rng.below(12) == 0 {
        return (*rng.pick(special)).to_vec();
    }
    let len = rng.below(max_len + 1);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(*rng.pick(INTERESTING_BYTES));
    }
    out
}

fn gen_structured(rng: &mut Rng) -> Vec<u8> {
    let mut out = Vec::new();
    append_bom_maybe(rng, &mut out);
    let lines = 1 + rng.below(12);
    for _ in 0..lines {
        if rng.below(16) == 0 {
            out.extend_from_slice(b"\xef\xbb\xbf");
        }
        match rng.below(12) {
            0 => {
                // Section header (valid, empty, nested, or unclosed).
                if rng.next_bool() {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                }
                out.push(b'[');
                out.extend_from_slice(&gen_token(rng, 16));
                if rng.below(4) != 0 {
                    out.push(b']');
                }
                if rng.below(5) == 0 {
                    out.extend_from_slice(b" trailing");
                }
            }
            1..=4 => {
                // Name/value pair.
                if rng.below(3) == 0 {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                }
                out.extend_from_slice(&gen_token(rng, 14));
                if rng.below(3) == 0 {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                }
                out.push(if rng.next_bool() { b'=' } else { b':' });
                if rng.below(3) == 0 {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                }
                out.extend_from_slice(&gen_token(rng, 20));
                if rng.below(4) == 0 {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                    out.push(*rng.pick(b";#!"));
                    out.extend_from_slice(&gen_token(rng, 10));
                }
            }
            5..=6 => {
                // Multiline continuation.
                let indent = 1 + rng.below(4);
                for _ in 0..indent {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                }
                out.extend_from_slice(&gen_token(rng, 18));
                if rng.below(4) == 0 {
                    out.push(b' ');
                    out.push(*rng.pick(b";#!"));
                    out.extend_from_slice(b" c");
                }
            }
            7 => {
                // Comment line.
                if rng.below(3) == 0 {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                }
                out.push(*rng.pick(b";#!"));
                out.extend_from_slice(&gen_token(rng, 16));
            }
            8 => {
                // Bare name (no separator).
                out.extend_from_slice(&gen_token(rng, 14));
            }
            9 => {
                // Embedded NUL inside a line.
                out.extend_from_slice(&gen_token(rng, 8));
                out.push(0);
                out.extend_from_slice(&gen_token(rng, 8));
            }
            10 => {
                // Blank or whitespace-only line.
                let n = rng.below(4);
                for _ in 0..n {
                    out.push(*rng.pick(WHITESPACE_BYTES));
                }
            }
            _ => {
                // Mixed separator / comment / bracket chaos.
                out.extend_from_slice(&gen_token(rng, 16));
            }
        }
        append_eol(rng, &mut out);
    }
    out
}

fn mutate(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut out = base.to_vec();
    let ops = 1 + rng.below(5);
    for _ in 0..ops {
        match rng.below(8) {
            0 if !out.is_empty() => {
                // Truncation.
                let cut = rng.below(out.len());
                out.truncate(cut);
            }
            1 if !out.is_empty() => {
                // Single bit flip.
                let i = rng.below(out.len());
                out[i] ^= 1u8 << rng.below(8);
            }
            2 if !out.is_empty() => {
                // Replace with interesting or arbitrary byte.
                let i = rng.below(out.len());
                out[i] = if rng.next_bool() {
                    *rng.pick(INTERESTING_BYTES)
                } else {
                    rng.below(256) as u8
                };
            }
            3 => {
                // Insert byte (often NUL or delimiter).
                let i = rng.below(out.len() + 1);
                let b = if rng.below(3) == 0 {
                    0
                } else {
                    *rng.pick(INTERESTING_BYTES)
                };
                out.insert(i, b);
            }
            4 if !out.is_empty() => {
                // Delete byte.
                let i = rng.below(out.len());
                out.remove(i);
            }
            5 if !out.is_empty() => {
                // Swap whitespace bytes.
                if let Some(pos) = out.iter().position(|b| WHITESPACE_BYTES.contains(b)) {
                    out[pos] = *rng.pick(WHITESPACE_BYTES);
                }
            }
            6 if !out.is_empty() => {
                // Duplicate a short slice.
                let start = rng.below(out.len());
                let len = (1 + rng.below(8)).min(out.len() - start);
                let chunk = out[start..start + len].to_vec();
                let at = rng.below(out.len() + 1);
                out.splice(at..at, chunk);
            }
            _ => {
                // Inject NUL near a buffer/abyss boundary.
                let at = rng.below(out.len() + 1);
                out.insert(at, 0);
            }
        }
    }
    out
}

fn gen_boundary(rng: &mut Rng, cfg: &Config) -> Vec<u8> {
    let max_line = cfg.max_line;
    let offsets = [
        max_line.saturating_sub(2),
        max_line.saturating_sub(1),
        max_line,
        max_line + 1,
        max_line + 14,
        max_line + 15,
        max_line + 16,
        max_line + 17,
        max_line * 2,
    ];
    let target = *rng.pick(&offsets);
    let mut out = Vec::with_capacity(target + 16);

    match rng.below(6) {
        0 => {
            // Exact length filler line (with optional trailing newline and next line).
            let fill = *rng.pick(&[b'x', b' ', b'=', b':', b';', b'[', b']', 0x00]);
            out.extend_from_slice(b"k=");
            while out.len() < target {
                out.push(fill);
            }
            out.truncate(target);
        }
        1 => {
            // Line reaching max_line boundary with NUL injected in line or abyss.
            out.extend(std::iter::repeat(b'a').take(target));
            if !out.is_empty() {
                let nul_pos = if rng.next_bool() {
                    rng.below(max_line.min(out.len()))
                } else {
                    rng.below(out.len())
                };
                out[nul_pos] = 0;
            }
        }
        2 => {
            // Multi-byte UTF-8 straddling max_section / max_name / max_line.
            let boundary = *rng.pick(&[
                cfg.max_section.saturating_sub(1),
                cfg.max_name.saturating_sub(1),
                max_line.saturating_sub(1),
            ]);
            let prefix_len = boundary.saturating_sub(rng.below(3));
            out.push(b'[');
            out.extend(std::iter::repeat(b'a').take(prefix_len));
            out.extend_from_slice(rng.pick(&["éé".as_bytes(), "€€".as_bytes(), "😀😀".as_bytes()]));
            out.extend_from_slice(b"]\n");
            out.extend(std::iter::repeat(b'n').take(prefix_len));
            out.extend_from_slice("é=1\n  cont\n".as_bytes());
            return out;
        }
        3 => {
            // Repeated delimiters (deep brackets / equals / colons / semicolons).
            let ch = *rng.pick(b"[]=:;# ");
            out.extend(std::iter::repeat(ch).take(target.max(64)));
        }
        4 => {
            // Full 0x00..=0xFF byte spectrum in a random window.
            let start = rng.below(256);
            for i in 0..target.max(32) {
                out.push(((start + i) & 0xff) as u8);
            }
        }
        _ => {
            // Huge line / many lines (up to 4-8 KiB) with occasional newlines.
            let big = 2048 + rng.below(6144);
            let ch = *rng.pick(&[b'v', b' ', b'=', b';', b'[', b'\n', 0x00]);
            if rng.below(3) == 0 {
                out.extend_from_slice(b"[s]\nk=");
            }
            out.extend(std::iter::repeat(ch).take(big));
            if rng.next_bool() {
                out.extend_from_slice(b"\nafter=1\n");
            }
            return out;
        }
    }

    if rng.next_bool() {
        out.push(b'\n');
    }
    if rng.below(3) == 0 {
        out.extend_from_slice(b"after=1\n");
    }
    out
}

fn generate_cases(rng: &mut Rng, cfg: &Config, corpus: &[Vec<u8>], count: usize) -> Vec<Vec<u8>> {
    let mut cases = Vec::with_capacity(count);

    // Deterministic zero and tiny edge cases first.
    let fixed: &[&[u8]] = &[
        b"",
        b"\x00",
        b"\n",
        b"\r",
        b"\r\n",
        b"=",
        b":",
        b"[",
        b"]",
        b";",
        b"#",
        b"!",
        b"\xef",
        b"\xef\xbb",
        b"\xef\xbb\xbf",
        b"\xef\xbb\xbf\n",
        b"\xff\xfe",
        b"\xfe\xff",
        b"[s]\na=1\n",
        b"a=1\n  b\n",
    ];
    for item in fixed {
        cases.push(item.to_vec());
    }

    // Include one copy of each upstream corpus file.
    for doc in corpus {
        cases.push(doc.clone());
    }

    while cases.len() < count {
        let case = match rng.below(10) {
            0..=3 => gen_structured(rng),
            4..=5 => {
                let base = rng.pick(corpus);
                mutate(rng, base)
            }
            6..=7 => {
                let base = gen_structured(rng);
                mutate(rng, &base)
            }
            8 => gen_boundary(rng, cfg),
            _ => {
                // Random raw bytes (full 0..=255 range).
                let len = rng.below(64);
                (0..len).map(|_| rng.below(256) as u8).collect()
            }
        };
        cases.push(case);
    }
    cases.truncate(count);
    cases
}

fn assert_within_timeout(start: Instant, variant: &str, idx: usize, entry: &str, input: &[u8]) {
    let elapsed = start.elapsed();
    assert!(
        elapsed <= MAX_SINGLE_INPUT,
        "seed={SEED:#x} variant={variant} case={idx} entry={entry} exceeded 1s ({elapsed:?}) hex={}",
        hex_encode(input)
    );
}

#[test]
fn differential_fuzz_all_variants_and_entry_points() {
    let handle = std::thread::Builder::new()
        .name("audit-diff-fuzz".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            let started = Instant::now();
            let mut rng = Rng(SEED);
            let corpus: Vec<Vec<u8>> = all_upstream_ini_files()
                .into_iter()
                .map(|(_, bytes)| bytes)
                .collect();
            let variants = all_variants();

            let mut total_cases = 0usize;
            let mut total_str_checks = 0usize;
            let mut total_native_checks = 0usize;
            let mut total_file_checks = 0usize;
            let mut total_file_check_events = 0usize;
            let mut non_utf8_lossy_rechecked = 0usize;

            let tmp_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("audit-fuzz-files-{}", std::process::id()));
            std::fs::create_dir_all(&tmp_dir).expect("create fuzz temp dir");

            for variant in &variants {
                let cases = generate_cases(&mut rng, &variant.cfg, &corpus, CASES_PER_VARIANT);
                assert_eq!(cases.len(), CASES_PER_VARIANT);
                let framed = frame_many(&cases);

                // 1. c_compat::parse_bytes vs ini_parse_string_length (rejecting).
                let c_bytes_out = run_oracle(variant.name, &["dumpmany"], &framed);
                let c_bytes = split_many_dumps(&c_bytes_out, cases.len());

                // 2. c_compat::parse_reader vs ini_parse_file/fmemopen (rejecting).
                let c_file_out = run_oracle(variant.name, &["dumpmanyfile"], &framed);
                let c_file = split_many_dumps(&c_file_out, cases.len());

                // 3. native::parse_reader_with vs ini_parse_file/fmemopen (accepting).
                let c_ok_out = run_oracle(variant.name, &["dumpmanyfile_ok"], &framed);
                let c_ok = split_many_dumps(&c_ok_out, cases.len());

                let mut lossy_batch: Vec<(usize, String)> = Vec::new();

                for (idx, input) in cases.iter().enumerate() {
                    let t0 = Instant::now();
                    let r_bytes = rust_dump_bytes(&variant.cfg, input, true);
                    assert_within_timeout(t0, variant.name, idx, "c_compat::parse_bytes", input);
                    assert_eq!(
                        r_bytes,
                        c_bytes[idx],
                        "seed={SEED:#x} variant={} case={idx} entry=c_compat::parse_bytes hex={}",
                        variant.name,
                        hex_encode(input)
                    );

                    let t1 = Instant::now();
                    let r_reader = rust_dump_reader(&variant.cfg, input, true);
                    assert_within_timeout(t1, variant.name, idx, "c_compat::parse_reader", input);
                    assert_eq!(
                        r_reader,
                        c_file[idx],
                        "seed={SEED:#x} variant={} case={idx} entry=c_compat::parse_reader hex={}",
                        variant.name,
                        hex_encode(input)
                    );

                    let t2 = Instant::now();
                    let doc = native::parse_reader_with(
                        std::io::Cursor::new(input.as_slice()),
                        &variant.cfg,
                    )
                    .expect("in-memory read cannot fail");
                    assert_within_timeout(t2, variant.name, idx, "native::parse_reader_with", input);
                    assert_native_matches_c(
                        &doc,
                        c_ok[idx],
                        &format!(
                            "seed={SEED:#x} variant={} case={idx} entry=native::parse_reader_with hex={}",
                            variant.name,
                            hex_encode(input)
                        ),
                    );
                    total_native_checks += 1;

                    // c_compat::parse_str and native::parse_str_with: run directly
                    // for valid UTF-8, or via UTF-8 lossy conversion so zero cases
                    // are silently dropped.
                    match std::str::from_utf8(input) {
                        Ok(text) => {
                            let t3 = Instant::now();
                            let r_str = rust_dump_str(&variant.cfg, text, true);
                            assert_within_timeout(
                                t3,
                                variant.name,
                                idx,
                                "c_compat::parse_str",
                                input,
                            );
                            assert_eq!(
                                r_str,
                                c_bytes[idx],
                                "seed={SEED:#x} variant={} case={idx} entry=c_compat::parse_str hex={}",
                                variant.name,
                                hex_encode(input)
                            );
                            let t4 = Instant::now();
                            let doc_str = native::parse_str_with(text, &variant.cfg);
                            assert_within_timeout(
                                t4,
                                variant.name,
                                idx,
                                "native::parse_str_with",
                                input,
                            );
                            assert_native_matches_c(
                                &doc_str,
                                c_ok[idx],
                                &format!(
                                    "seed={SEED:#x} variant={} case={idx} entry=native::parse_str_with hex={}",
                                    variant.name,
                                    hex_encode(input)
                                ),
                            );
                            total_str_checks += 1;
                        }
                        Err(_) => {
                            non_utf8_lossy_rechecked += 1;
                            lossy_batch.push((idx, String::from_utf8_lossy(input).into_owned()));
                        }
                    }

                    // Spot-check file-backed entry points (parse_file & native::parse_file_with)
                    // against C ini_parse() across a deterministic spread of indices per variant.
                    if idx % FILE_CHECK_STRIDE == FILE_CHECK_OFFSET {
                        let path = tmp_dir.join(format!("{}_{idx}.ini", variant.name));
                        std::fs::write(&path, input).expect("write fuzz temp file");
                        let path_str = path.to_str().expect("utf8 temp path");
                        let c_disk = run_oracle(variant.name, &["file", path_str], b"");
                        let r_disk = rust_dump_file(&variant.cfg, &path, true);
                        assert_eq!(
                            r_disk,
                            c_disk,
                            "seed={SEED:#x} variant={} case={idx} entry=c_compat::parse_file hex={}",
                            variant.name,
                            hex_encode(input)
                        );
                        let c_disk_ok = run_oracle(variant.name, &["file_ok", path_str], b"");
                        let doc_disk =
                            native::parse_file_with(&path, &variant.cfg).expect("read temp file");
                        assert_native_matches_c(
                            &doc_disk,
                            &c_disk_ok,
                            &format!(
                                "seed={SEED:#x} variant={} case={idx} entry=native::parse_file_with hex={}",
                                variant.name,
                                hex_encode(input)
                            ),
                        );
                        total_file_check_events += c_disk
                            .lines()
                            .filter(|line| line.starts_with("E "))
                            .count();
                        total_file_checks += 1;
                    }

                    total_cases += 1;
                }

                // Compare every non-UTF-8 case after lossy conversion via parse_str
                // and native::parse_str_with against C on the exact same UTF-8 bytes.
                if !lossy_batch.is_empty() {
                    let lossy_inputs: Vec<Vec<u8>> =
                        lossy_batch.iter().map(|(_, s)| s.as_bytes().to_vec()).collect();
                    let lossy_framed = frame_many(&lossy_inputs);
                    let c_lossy_out = run_oracle(variant.name, &["dumpmany"], &lossy_framed);
                    let c_lossy = split_many_dumps(&c_lossy_out, lossy_inputs.len());
                    let c_lossy_ok_out = run_oracle(variant.name, &["dumpmany_ok"], &lossy_framed);
                    let c_lossy_ok = split_many_dumps(&c_lossy_ok_out, lossy_inputs.len());

                    for (pos, (orig_idx, text)) in lossy_batch.iter().enumerate() {
                        let r_str = rust_dump_str(&variant.cfg, text, true);
                        assert_eq!(
                            r_str,
                            c_lossy[pos],
                            "seed={SEED:#x} variant={} case={orig_idx} entry=c_compat::parse_str(lossy) hex={}",
                            variant.name,
                            hex_encode(text.as_bytes())
                        );
                        let doc_str = native::parse_str_with(text, &variant.cfg);
                        assert_native_matches_c(
                            &doc_str,
                            c_lossy_ok[pos],
                            &format!(
                                "seed={SEED:#x} variant={} case={orig_idx} entry=native::parse_str_with(lossy) hex={}",
                                variant.name,
                                hex_encode(text.as_bytes())
                            ),
                        );
                        total_str_checks += 1;
                    }
                }
            }

            let elapsed = started.elapsed();
            println!(
                "audit_differential: seed={SEED:#x} variants={} total_cases={total_cases} \
                 str_checks={total_str_checks} native_checks={total_native_checks} \
                 file_checks={total_file_checks} file_check_events={total_file_check_events} \
                 non_utf8_lossy_rechecked={non_utf8_lossy_rechecked} elapsed={elapsed:.2?}",
                variants.len()
            );

            assert!(
                total_cases >= MIN_TOTAL_CASES,
                "expected at least {MIN_TOTAL_CASES} cases, ran {total_cases}"
            );
            assert_eq!(
                total_str_checks, total_cases,
                "every case must be checked via parse_str (direct or lossy UTF-8)"
            );
            assert_eq!(total_native_checks, total_cases);
            assert_eq!(
                total_file_checks,
                variants.len() * FILE_CHECKS_PER_VARIANT,
                "unexpected file check count"
            );
            assert!(
                total_file_check_events > 0,
                "file checks must compare real event streams"
            );
            // Note: remove temp dir best-effort after assertions succeed.
            let _ = std::fs::remove_dir_all(&tmp_dir);
        })
        .expect("spawn 8 MiB stack thread for audit_differential");

    handle.join().expect("audit_differential thread panicked");
}
