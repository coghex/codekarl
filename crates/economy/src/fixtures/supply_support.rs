//! Places and rules that the tests of more than one crate share (from `support.rs`).

use crate::Rules;
use std::path::Path;

#[expect(
    clippy::unwrap_used,
    reason = "test-fixture helper shared via test-fixtures"
)]
pub fn rules() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}
