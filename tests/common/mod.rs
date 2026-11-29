//! Helpers shared by the integration tests.
#![allow(dead_code)] // each test file uses a different subset

/// The downloaded test data lives in `testdata/` at the workspace root.
pub const TEST_DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");

/// Say a test could not run because some data it needs is missing, and let it
/// pass, so the suite works on a machine without the (large, downloaded) test
/// data. On a continuous-integration server set `REQUIRE_TEST_DATA=1`: then a
/// missing file is a failure, so a green result always means the tests ran.
pub fn skipped(reason: impl std::fmt::Display) {
    assert!(
        std::env::var_os("REQUIRE_TEST_DATA").is_none(),
        "test data missing, and REQUIRE_TEST_DATA is set: {reason}"
    );
    eprintln!("SKIPPED: {reason}");
}
