# inih-rs differential fuzz target

Run the C-oracle differential target on the checked-in seed corpus and dictionary:
cargo +nightly fuzz run differential ../../../corpora/inih-rs/seeds -- -dict=../../../corpora/inih-rs/inih-rs.dict

Run it from this `fuzz/` directory. The seed corpus and dictionary are not in this repository: the paths above assume
a `corpora/inih-rs/` checkout three levels up; point them at wherever yours lives, or drop them to start from an empty corpus.

The target builds the C oracles with `cargo build --features c-oracle` and looks for them under the crate's `target/`.
If `CARGO_TARGET_DIR` is set, that lookup fails: set `INIH_ORACLE_DIR` to the built `inih-oracle` directory, or unset
`CARGO_TARGET_DIR`.
