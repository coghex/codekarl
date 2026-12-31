//! Tests for callback answers, step markers, hover delivery, `game_select` and call-limit full refusal.

use super::*;

/// The next answer, within a bound.
pub(super) fn answer(link: &mut CodekarlUi) -> UiAnswer {
    let give_up = Instant::now() + crate::testing::VM_WAIT;
    loop {
        if let Some(answer) = link.take_answer() {
            return answer;
        }
        assert!(Instant::now() < give_up, "no answer in time");
        thread::sleep(Duration::from_millis(1));
    }
}

mod callbacks;
mod hover;
mod select_and_limits;
