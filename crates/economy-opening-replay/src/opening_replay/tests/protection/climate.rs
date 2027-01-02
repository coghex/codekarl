//! Climate segments (design §7.1(2)): the degree-hours of every replayed day.

use super::*;

/// A place whose start month's slot holds 3,100 degree-hours over 31 days, 800 of them counted in 8 days so far, and whose other
/// slots hold the days of the calendar months from that October on (October 767 is the oldest slot).
fn climate_place(rules: &Rules) -> PlaceState {
    let mut place = place(rules, 1);
    place.dh_months = vec![0; 12];
    place.dh_month_days = [31, 30, 31, 31, 28, 31, 30, 31, 30, 31, 31, 30].to_vec();
    place.dh_months[0] = 3_100;
    place.dh_month_now = 800;
    place.dh_days_now = 8;
    place
}

/// The degree-hours of every run of the window by `(year, month)`, with its days.
fn runs(start: Date, place: &PlaceState) -> Vec<((u16, u8), Vec<u64>)> {
    let window = calendar::window(start).unwrap();
    let days = climate_degree_hours(place, start, &window).unwrap();
    assert_eq!(days.len(), window.len());
    let mut runs: Vec<((u16, u8), Vec<u64>)> = Vec::new();
    for (day, heat) in window.iter().zip(days) {
        let key = (day.year, day.month);
        match runs.last_mut() {
            Some((last, heats)) if *last == key => heats.push(heat),
            _ => runs.push((key, vec![heat])),
        }
    }
    runs
}

fn run_total(runs: &[((u16, u8), Vec<u64>)], year: u16, month: u8) -> (usize, u64) {
    let (_, heats) = runs.iter().find(|(key, _)| *key == (year, month)).unwrap();
    (heats.len(), heats.iter().sum())
}

#[test]
fn the_shipped_start_splits_the_start_month_into_counted_and_remaining_days() {
    let rules = shipped();
    let place = climate_place(&rules);
    let runs = runs(date(768, 10, 9, 0), &place);
    assert_eq!(run_total(&runs, 768, 10), (8, 800));
    assert_eq!(run_total(&runs, 767, 10), (23, 2_300));
    assert!(
        runs.iter()
            .find(|(key, _)| *key == (767, 10))
            .unwrap()
            .1
            .iter()
            .all(|&day| day == 100)
    );
}

#[test]
fn an_afternoon_start_moves_one_day_into_the_head_run() {
    let rules = shipped();
    let place = climate_place(&rules);
    let runs = runs(date(768, 10, 9, 14), &place);
    assert_eq!(run_total(&runs, 768, 10), (9, 900));
    assert_eq!(run_total(&runs, 767, 10), (22, 2_200));
}

#[test]
fn a_month_replayed_whole_carries_its_slot_when_the_lengths_agree() {
    let rules = shipped();
    let mut place = climate_place(&rules);
    // November's slot is the second, and it holds 30 days, as November 767 has.
    place.dh_months[1] = 4_000;
    let runs = runs(date(768, 10, 9, 0), &place);
    assert_eq!(run_total(&runs, 767, 11), (30, 4_000));
}

#[test]
fn a_month_of_another_length_carries_a_share_of_its_slot() {
    let rules = shipped();
    let mut place = climate_place(&rules);
    // The window replays all 29 days of February 768 against a February slot of 28 days.
    place.dh_months[4] = 2_800;
    let runs = runs(date(768, 10, 9, 0), &place);
    assert_eq!(run_total(&runs, 768, 2), (29, 2_900));
    assert!(
        runs.iter()
            .find(|(key, _)| *key == (768, 2))
            .unwrap()
            .1
            .iter()
            .all(|&day| day == 100)
    );
    // A 28-day February replayed against a slot of 29 days.
    place.dh_month_days[4] = 29;
    place.dh_months[4] = 2_900;
    let runs = self::runs(date(769, 10, 9, 0), &place);
    assert_eq!(run_total(&runs, 769, 2), (28, 2_800));
}

#[test]
fn a_run_spreads_its_total_over_its_days_by_a_floor_rule() {
    let rules = shipped();
    let mut place = climate_place(&rules);
    // Three days of the start month are counted, carrying 10.
    place.dh_month_now = 10;
    place.dh_days_now = 3;
    let runs = runs(date(768, 10, 4, 0), &place);
    let (_, head) = runs.iter().find(|(key, _)| *key == (768, 10)).unwrap();
    assert_eq!(head, &[3, 3, 4]);
    // Every run's days sum to its total, whatever the totals are.
    place.dh_months = vec![1_001, 77, 5, 0, 9_999, 31, 1, 12_345, 2, 60, 7, 8];
    let runs = self::runs(date(768, 6, 17, 0), &place);
    for ((year, month), heats) in &runs {
        let slot = (usize::from(*month) + 12 - 6) % 12;
        let length = u64::try_from(heats.len()).unwrap();
        let slot_days = u64::from(place.dh_month_days[slot]);
        let expected = if length == slot_days {
            place.dh_months[slot]
        } else {
            place.dh_months[slot] * length / slot_days
        };
        if *month != 6 {
            assert_eq!(heats.iter().sum::<u64>(), expected, "{year}-{month}");
        }
    }
}

#[test]
fn a_place_without_climate_burns_no_degree_hours() {
    let rules = shipped();
    let mut place = place(&rules, 1);
    place.dh_months = vec![0; 12];
    place.dh_month_days = vec![0; 12];
    place.dh_month_now = 0;
    place.dh_days_now = 0;
    let runs = runs(date(768, 10, 9, 0), &place);
    assert!(
        runs.iter()
            .all(|(_, heats)| heats.iter().all(|&day| day == 0))
    );
}

#[test]
fn a_place_that_does_not_hold_twelve_months_is_refused() {
    let rules = shipped();
    let mut place = climate_place(&rules);
    place.dh_months.pop();
    let start = date(768, 10, 9, 0);
    let window = calendar::window(start).unwrap();
    assert!(climate_degree_hours(&place, start, &window).is_err());
}
