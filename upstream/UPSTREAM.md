# Upstream snapshot

Source: https://github.com/benhoyt/inih
Tag:    r63 (release commit 611ab51, "Bump meson.build version to 63 for release (#224)")
License: BSD-3-Clause, see LICENSE.txt (kept unmodified)

This directory is the unmodified upstream source tree without its `.git`
folder. `ini.c` and `ini.h` are the reference implementation; the tests use
`tests/*.ini`, `tests/baseline_*.txt` and `examples/test.ini` from here, and
`build.rs` compiles `ini.c` as a differential-test oracle.
