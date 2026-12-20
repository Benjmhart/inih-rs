# inih-rs differential fuzz target

Run the C-oracle differential target on the checked-in seed corpus and dictionary:
cargo +nightly fuzz run differential ../../../corpora/inih-rs/seeds -- -dict=../../../corpora/inih-rs/inih-rs.dict
