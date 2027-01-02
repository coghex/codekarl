//! Places and rules that the tests of more than one crate share (from `owners.rs`).

pub fn key(good: usize) -> u32 {
    u32::try_from(good).unwrap()
}
