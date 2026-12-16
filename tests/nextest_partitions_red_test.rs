//! Red proof for nextest-partitions (#2277), never merged: one failing test lands in one of the two
//! rust-tests halves, and the `rust` gate must turn red while the other half stays green.

#[test]
fn nextest_partitions_red_proof_fails_on_purpose() {
    panic!("nextest-partitions red proof: this test fails on purpose");
}
