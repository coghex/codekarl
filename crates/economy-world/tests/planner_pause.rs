//! The planner's monthly pause of a wright's workshop, and its owners through a reload (CK-495).

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

use std::{collections::BTreeMap, path::Path};

use ck_economy_switching::internal as switching;
use ck_economy_world::fixtures::{flatten_pasture, good_at, wrights::workshop_place};
use ck_economy_world::{
    EconomyState, FarmlandQuality, Rules, rehydrate_market_prices, validate_level_records,
};
use ck_sim::{Canonical as _, Reader};

fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

/// With hardwood priced above what its timber and chips fetch (2.5 loads cost more than a beam and its 2.5 faggots) the level's profit is
/// below nothing and it pauses; the owners saved at the pause stay its owners through a reload and when it resumes. A shop that merely
/// has no hardwood makes nothing and keeps working, at no profit.
#[test]
fn a_loss_pauses_the_workshop_and_keeps_its_owners_while_no_hardwood_does_not_pause_it() {
    let rules = shipped();
    let hardwood = good_at(&rules, "hardwood");
    // No hardwood: the level is not paused.
    let (mut state, workshop) = workshop_place(&rules, 0);
    switching::monthly_pause(
        &rules,
        &mut state.places[0],
        5,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!state.places[0].buildings[workshop].level_records[0].paused);
    assert!(state.places[0].buildings[workshop].paused_owners.is_empty());
    // Hardwood at a price above the output's value: paused, and the shares kept.
    let (mut state, workshop) = workshop_place(&rules, 750);
    state.places[0].prices_milli[hardwood] = 100_000;
    switching::monthly_pause(
        &rules,
        &mut state.places[0],
        5,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(
        building.level_records[0].paused,
        "the level pauses at a loss"
    );
    assert_eq!(building.paused_owners, BTreeMap::from([(0, 750), (2, 250)]));
    assert_eq!(
        building
            .employment
            .iter()
            .map(|entry| entry.workers)
            .sum::<u64>(),
        0
    );
    // A reload keeps them.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[workshop].paused_owners,
        BTreeMap::from([(0, 750), (2, 250)])
    );
    validate_level_records(&rules, &loaded).unwrap();
    // The price falls and the level resumes, with its owners kept until a new hire.
    let place = &mut state.places[0];
    place.prices_milli[hardwood] = 10_000;
    switching::monthly_pause(&rules, place, 5, &FarmlandQuality::uniform(1000)).unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(
        !building.level_records[0].paused,
        "the level resumes when it pays"
    );
    assert_eq!(building.paused_owners, BTreeMap::from([(0, 750), (2, 250)]));
}
