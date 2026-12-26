//! Mistakes must be reported on the user's own line, in words that say what to do.
//!
//! After changing a message, run `TRYBUILD=overwrite cargo test --test compile_fail` and read the diff.

#[test]
fn mistakes_are_explained() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
