//! What must not compile: misuses of the macros, and queries that the types forbid.

#[test]
#[cfg_attr(
    any(
        feature = "cli",
        feature = "chrono",
        feature = "time",
        feature = "uuid",
        feature = "json",
        feature = "deadpool-postgres-0_13"
    ),
    ignore = "the expected compiler messages list trait implementations, which depend on the features: run without features"
)]
fn compile_errors() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
