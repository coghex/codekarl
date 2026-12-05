//! Test support for the tide (CK-493): the travel rules at a level of the tide, and an independent count of the worst wait of a
//! scenario's tidal place from the rules' own heights, hour by hour.

use ck_sim::travel::TravelRules;

/// The rules with the level a tidal stretch opens at set (from -1000 to 1000 thousandths of the greatest height).
pub(crate) fn at_level(rules: &TravelRules, level: i64) -> TravelRules {
    let mut changed = rules.clone();
    changed.tide.open_thousandths = level;
    changed
}

/// The worst wait of the scenario's first tidal stretch over the sample from the scenario's start, counted here from the heights (not by
/// `Tide::worst_wait`): `None` when the stretch is shut in every hour of the sample.
pub(crate) fn counted_worst_wait(scenario: &ck_map::Scenario, rules: &TravelRules) -> Option<u64> {
    let network = scenario.network.as_ref().expect("a network");
    let stretch = network
        .stretches
        .iter()
        .find(|stretch| stretch.tidal)
        .expect("a tidal stretch");
    let place = super::travel::tidal_place(scenario, stretch).expect("its place");
    let tide = rules.tide();
    let at = tide.place(place.latitude_e4, place.longitude_e4);
    let start = super::travel::tide_sample_start(scenario).expect("a start");
    let (mut longest, mut run, mut opens) = (0, 0, false);
    for hour in start..start + 8766 {
        let open = i128::from(tide.height(&at, hour)) * 1000
            <= i128::from(rules.tide.open_thousandths) * i128::from(at.greatest());
        if open {
            opens = true;
            run = 0;
        } else {
            run += 1;
            longest = longest.max(run);
        }
    }
    opens.then_some(longest)
}
