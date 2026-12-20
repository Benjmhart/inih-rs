//! Build the original C parser as a differential-test oracle.
//!
//! Only does work when the `c-oracle` feature is on, so plain `cargo build`
//! and `cargo test` need no C compiler. Every compile-time option of inih is a
//! separate oracle binary, like upstream's `tests/unittest.sh` does.
#![forbid(unsafe_code)]

use std::env;
use std::path::PathBuf;
use std::process::Command;

/// (binary name, extra compiler flags) - one binary per inih configuration.
const VARIANTS: &[(&str, &[&str])] = &[
    ("default", &[]),
    ("multiline0", &["-DINI_ALLOW_MULTILINE=0"]),
    ("inline0", &["-DINI_ALLOW_INLINE_COMMENTS=0"]),
    ("inline_both", &["-DINI_INLINE_COMMENT_PREFIXES=\";#\""]),
    ("stopfirst", &["-DINI_STOP_ON_FIRST_ERROR=1"]),
    ("novalue", &["-DINI_ALLOW_NO_VALUE=1"]),
    ("newsection", &["-DINI_CALL_HANDLER_ON_NEW_SECTION=1"]),
    ("maxline20", &["-DINI_MAX_LINE=20"]),
    ("maxline2", &["-DINI_MAX_LINE=2"]),
    ("trunc8", &["-DINI_MAX_SECTION=8", "-DINI_MAX_NAME=8"]),
    ("bom0", &["-DINI_ALLOW_BOM=0"]),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_C_ORACLE").is_none() {
        return;
    }

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    // Keep the oracles out of the source tree: OUT_DIR by default, with an
    // INIH_ORACLE_DIR override so callers (and the fuzz target) can choose a
    // stable, known location.
    let out_dir = env::var_os("INIH_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("inih-oracle")
        });
    std::fs::create_dir_all(&out_dir).expect("create oracle directory");

    println!("cargo:rerun-if-changed=upstream/ini.c");
    println!("cargo:rerun-if-changed=upstream/ini.h");
    println!("cargo:rerun-if-changed=tests/support/c_oracle.c");
    println!("cargo:rerun-if-env-changed=INIH_ORACLE_DIR");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=CFLAGS");

    let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
    // CFLAGS is appended (whitespace-split) so callers can inject extra flags
    // without editing the crate.
    let cflags: Vec<String> = env::var("CFLAGS")
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();

    let ini_c = manifest.join("upstream/ini.c");
    let oracle_c = manifest.join("tests/support/c_oracle.c");

    for (name, extra) in VARIANTS {
        let exe = out_dir.join(name);
        let mut cmd = Command::new(&cc);
        cmd.arg("-std=c99")
            .arg("-O2")
            .arg("-Wall")
            .arg("-DINI_HANDLER_LINENO=1")
            .args(&cflags);
        for flag in *extra {
            cmd.arg(flag);
        }
        let output = cmd
            .arg(&ini_c)
            .arg(&oracle_c)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap_or_else(|e| panic!("could not run C compiler {cc:?}: {e}"));
        assert!(
            output.status.success(),
            "C oracle {name} failed to build:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    println!("cargo:rustc-env=INIH_ORACLE_DIR={}", out_dir.display());
}
