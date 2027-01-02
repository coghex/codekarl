//! Which markets a clergy or noble trader looks at closely, its rotation, and the reports it reads (CK-653).

use super::*;
use crate::fixtures::{CLERGY, PEASANT, add_building, good, rules_with};
use ck_economy_consumption::fixtures::want;

#[path = "market_rig.rs"]
mod market_rig;
use market_rig::{Roads, clergy_look, markets, rotation, set_look};

fn report(state: &mut EconomyState, place: usize, good: usize, units: u64) {
    state.places[place].trade.market_report.as_mut().unwrap()[good] = units;
}

/// What the trader of the first place wants, from a view with these deficits, its hunger and the goods already coming home.
fn wants(
    rules: &Rules,
    state: &EconomyState,
    deficits: &[(usize, u128)],
    hungry: bool,
    coming: Option<&Vec<u64>>,
) -> Vec<Want> {
    let mut cache = LookCache::new(state.places.len());
    let mut view = cache
        .place_entry(rules, state, 0)
        .unwrap()
        .snapshot
        .trader_view(rules, &state.places[0], CLERGY);
    view.hungry = hungry;
    view.deficit.fill(0);
    for &(good, units) in deficits {
        view.deficit[good] = units;
    }
    Looker {
        rules,
        state,
        now: 0,
        ways: &mut Roads::default(),
        observer: &mut (),
        cache: &mut cache,
        opening: false,
        reason: "",
        chosen: None,
        rotation: None,
    }
    .wants(&view, coming)
}

#[test]
fn the_six_fullest_markets_are_kept_in_economy_order_with_two_of_the_rest() {
    let rules = rules_with(&["ox_cart"]);
    let (oats, wool) = (good(&rules, "oats"), good(&rules, "wool"));
    let mut coming = vec![0; rules.goods.len()];
    coming[oats] = 20;
    let both = [(oats, 20), (wool, 20)];
    // Markets 6 and 7 compete for the sixth place behind five full ones. The rotation goes on after 7, so it takes 8 and 9 and never the
    // loser.
    let sixth = [1, 2, 3, 4, 5, 6, 8, 9];
    let seventh = [1, 2, 3, 4, 5, 7, 8, 9];
    let max = u64::MAX;
    let cases = [
        (
            "several goods add up",
            [(15, 0), (12, 4)],
            false,
            false,
            seventh,
        ),
        (
            "a hungry trader counts food only",
            [(15, 0), (12, 4)],
            true,
            false,
            sixth,
        ),
        (
            "a big stock wins",
            [(1_000_000, 0), (0, 4)],
            false,
            false,
            sixth,
        ),
        (
            "a good already coming is not counted",
            [(1_000_000, 0), (0, 4)],
            false,
            true,
            seventh,
        ),
        (
            "a tie goes to the earlier place",
            [(16, 0), (12, 4)],
            false,
            false,
            sixth,
        ),
        (
            "a sum above 64 bits",
            [(max, 0), (max, 1)],
            false,
            false,
            seventh,
        ),
    ];
    let everywhere: Vec<usize> = (1..=9).collect();
    for (name, rivals, hungry, incoming, expected) in cases {
        let mut state = markets(&rules, 9);
        set_look(&mut state, 0, CLERGY, 0, Some(7));
        for place in 1..=5 {
            report(&mut state, place, oats, max);
            report(&mut state, place, wool, max);
        }
        for (place, (grain, fleece)) in [6, 7].into_iter().zip(rivals) {
            report(&mut state, place, oats, grain);
            report(&mut state, place, wool, fleece);
        }
        let wants = wants(&rules, &state, &both, hungry, incoming.then_some(&coming));
        let choice = choose_markets(&rules, &state, 0, CLERGY, &wants, &everywhere)
            .unwrap()
            .unwrap();
        assert_eq!(choice.destinations, expected, "{name}");
        assert_eq!(choice.rotation, 9, "{name}");
    }
}

#[test]
fn empty_short_and_peasant_lists_and_live_herds_are_chosen_as_the_rule_says() {
    let rules = rules_with(&["ox_cart"]);
    let (oats, cattle) = (good(&rules, "oats"), good(&rules, "cattle"));
    let everywhere: Vec<usize> = (1..=9).collect();
    let mut state = markets(&rules, 9);
    set_look(&mut state, 0, CLERGY, 0, Some(7));
    let oats_wanted = wants(&rules, &state, &[(oats, 20)], false, None);
    let choose = |state: &EconomyState, pop: usize, wants: &[Want], count: usize| {
        choose_markets(&rules, state, 0, pop, wants, &everywhere[..count]).unwrap()
    };
    assert_eq!(
        choose(&state, CLERGY, &oats_wanted, 9)
            .unwrap()
            .destinations,
        [1, 2, 3, 4, 5, 6, 8, 9],
        "six are kept when no market holds anything"
    );
    assert_eq!(choose(&state, CLERGY, &oats_wanted, 8), None, "eight");
    assert_eq!(choose(&state, PEASANT, &oats_wanted, 9), None, "a peasant");
    state.places[0].pops[PEASANT].kind = "noble".into();
    assert!(
        choose(&state, PEASANT, &oats_wanted, 9).is_some(),
        "a noble"
    );

    // Only the ninth market has cattle, in two herds, and its stores are empty. The rotation goes on after 6, so it would not take 9.
    for pop in &mut state.places[9].pops {
        pop.stock.fill(0);
    }
    let species = live_species_index(&rules, cattle);
    for heads in [3, 4] {
        let farm = add_building(&rules, &mut state.places[9], "farm", 1);
        let mut herds = vec![0; rules.herd_species.len()];
        herds[species] = heads;
        state.places[9].buildings[farm].herds = herds;
    }
    trade::open_market_reports(&rules, &mut state.places).unwrap();
    assert_eq!(
        state.places[9].trade.market_report.as_ref().unwrap()[cattle],
        7
    );
    set_look(&mut state, 0, CLERGY, 0, Some(6));
    let cattle_wanted = wants(&rules, &state, &[(cattle, 5)], false, None);
    assert_eq!(
        choose(&state, CLERGY, &cattle_wanted, 9)
            .unwrap()
            .destinations,
        [1, 2, 3, 4, 5, 7, 8, 9]
    );
}

fn live_species_index(rules: &Rules, good: usize) -> usize {
    crate::live_species(rules)[good].unwrap()
}

/// The markets a cache holds a picture of: those whose detailed work began.
fn worked_in(cache: &LookCache) -> Vec<usize> {
    (1..cache.places.len())
        .filter(|&place| cache.places[place].is_some())
        .collect()
}

#[test]
fn a_look_works_only_the_eight_markets_and_its_rotation_goes_on_when_it_succeeds() {
    let mut rules = rules_with(&["ox_cart", "currach"]);
    for vehicle in &mut rules.vehicles {
        vehicle.cultures.clear();
    }
    let fish = good(&rules, "white_fish");
    let mut state = markets(&rules, 11);
    // The trader has what a currach is made of, so it looks where a boat goes as well (CK-731).
    for id in ["hardwood", "hides"] {
        state.places[0].pops[CLERGY].stock[good(&rules, id)] += 4;
    }
    for place in 1..=6 {
        report(&mut state, place, fish, 100);
    }
    // The rest are 7 to 11, and this seed starts the rotation at the fourth of them.
    state.waters.seed = 1;
    // Two parties reach overlapping places, given out of order. No way pays, for there is none.
    let mut ways = Roads::reaching(&[11, 9, 7, 5, 3, 1, 2], &[2, 4, 6, 8, 10, 11, 5]);
    let mut now = 1_000;
    let mut look = |state: &mut EconomyState, ways: &mut Roads| {
        now += 720;
        clergy_look(&rules, state, ways, now)
    };
    for (pair, reached) in [([10, 11], 11), ([7, 8], 8), ([9, 10], 10), ([7, 11], 7)] {
        let (seen, worked) = look(&mut state, &mut ways).unwrap();
        assert_eq!(seen.trades + seen.builds, 0);
        assert_eq!(worked, [&[1, 2, 3, 4, 5, 6][..], &pair].concat());
        assert_eq!(rotation(&state), Some(reached));
    }

    // Market 8 fills up and joins the six, 6 falls among the rest: the next after 7 there is 9.
    report(&mut state, 8, fish, 200);
    let (_, worked) = look(&mut state, &mut ways).unwrap();
    assert_eq!(worked, [1, 2, 3, 4, 5, 8, 9, 10]);
    assert_eq!(rotation(&state), Some(10));

    // Eight markets in reach are all looked at, and the rotation waits.
    let mut short = Roads::reaching(&[1, 2, 3, 4, 5, 6, 7, 8], &[]);
    let (_, worked) = look(&mut state, &mut short).unwrap();
    assert_eq!(worked, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(rotation(&state), Some(10));

    // A look that fails leaves it too, and one that orders a trip moves it.
    ways.broken = true;
    assert!(look(&mut state, &mut ways).is_err());
    assert_eq!(rotation(&state), Some(10));
    ways.broken = false;
    ways.hours = Some(6);
    let mut opening = state.clone();
    let (seen, worked) = look(&mut state, &mut ways).unwrap();
    assert_eq!(seen.trades + seen.builds, 1);
    assert_eq!(worked, [1, 2, 3, 4, 5, 6, 8, 11]);
    assert_eq!(
        rotation(&state),
        Some(6),
        "11, and then the first of the rest"
    );

    // The opening's look and a peasant's keep the whole list.
    let everywhere: Vec<usize> = (1..=11).collect();
    let mut ways = Roads::reaching(&everywhere, &everywhere);
    let mut cache = LookCache::new(opening.places.len());
    run_first_looks_with_cache(
        &rules,
        &mut opening,
        9_000,
        9_001,
        &[(0, CLERGY)],
        &mut ways,
        &mut (),
        &mut cache,
    )
    .unwrap();
    assert_eq!(worked_in(&cache), everywhere);
    assert_eq!(rotation(&opening), None);
    want(&rules, &mut opening.places[0], PEASANT, "white_fish", 40);
    for place in 0..opening.places.len() {
        for pop in 0..opening.places[place].pops.len() {
            set_look(&mut opening, place, pop, 20_000, None);
        }
    }
    opening.places[0]
        .trade
        .looks
        .remove(&trade::convert(PEASANT));
    let mut cache = LookCache::new(opening.places.len());
    run_looks_with_cache(
        &rules,
        &mut opening,
        20_000,
        &[],
        &mut ways,
        &mut (),
        &mut cache,
    )
    .unwrap();
    assert_eq!(worked_in(&cache), everywhere);
}
