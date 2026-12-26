//! Which markets a clergy or noble trader looks at closely, its rotation, and the reports it reads (CK-653).

use super::*;
use crate::expedition::{Delays, ratio};
use crate::expedition_tests::{at, hours};
use crate::fixtures::{dest_place, home_place, rules_with, world};
use crate::swap_tests::{CLERGY, PEASANT, account, add_building, good, storehouse, want};
use ck_sim::{Canonical, CanonicalError, Reader};

/// A network whose places are `hours` apart, or have no way when that is none.
#[derive(Default)]
struct Roads {
    /// The places the first party reaches, and those any other does.
    reach: [Vec<String>; 2],
    parties: Vec<Party>,
    hours: Option<u64>,
    broken: bool,
}

impl Roads {
    /// Both parties reach the places numbered in the two lists.
    fn reaching(first: &[usize], other: &[usize]) -> Self {
        let ids = |list: &[usize]| list.iter().map(|index| format!("m{index}")).collect();
        Self {
            reach: [ids(first), ids(other)],
            ..Self::default()
        }
    }
}

impl Ways for Roads {
    fn neighbours(&self, _: &str, _: &str) -> bool {
        false
    }
    fn destinations(&mut self, _: &str, party: &Party) -> Result<Vec<String>, String> {
        if !self.parties.contains(party) {
            self.parties.push(party.clone());
        }
        let first = self.parties[0] == *party;
        Ok(self.reach[usize::from(!first)].clone())
    }
    fn journey(
        &mut self,
        _: &str,
        _: &str,
        _: &Party,
        _: Modes,
        _: Way,
    ) -> Result<Option<Journey>, String> {
        if self.broken {
            return Err("a broken road".to_owned());
        }
        Ok(self.hours.map(|hours| Journey {
            legs: vec![Leg {
                tide: None,
                mode: Mode::Land,
                terms: Vec::new(),
                fixed: ratio(u128::from(hours), 1),
                delays: Delays::Along,
                key: [0; 4],
                along: Vec::new(),
                path: Vec::new(),
            }],
            arrival: [0, 0],
        }))
    }
    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.journey(home, other, party, modes, way)
    }
}

/// A home whose clergy alone wants fish, and `markets` places after it named by their index, all reported to hold nothing.
fn markets(rules: &Rules, markets: usize) -> EconomyState {
    let mut home = home_place(rules, "home", 0, 0);
    want(rules, &mut home, CLERGY, "white_fish", 40);
    crate::swap_tests::spare(rules, &mut home, CLERGY, "barley", 40);
    let market = dest_place(rules, "market", 50, 40);
    let mut places = vec![home];
    for index in 1..=markets {
        let mut place = market.clone();
        place.id = format!("m{index}");
        places.push(place);
    }
    let mut state = world(places);
    for place in &mut state.places {
        place.trade.market_report = Some(vec![0; rules.goods.len()]);
    }
    state
}

fn report(state: &mut EconomyState, place: usize, good: usize, units: u64) {
    state.places[place].trade.market_report.as_mut().unwrap()[good] = units;
}

fn rotation(state: &EconomyState) -> Option<u32> {
    state.places[0]
        .trade
        .looks
        .get(&trade::convert(CLERGY))
        .and_then(|look| look.rotation)
}

fn set_look(state: &mut EconomyState, place: usize, pop: usize, last: u64, rotation: Option<u32>) {
    state.places[place].trade.looks.insert(
        trade::convert(pop),
        Look {
            last,
            rest: None,
            rotation,
        },
    );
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

/// One hour's looks in which only the clergy of the first place is due: the report, and the markets worked in detail.
fn clergy_look(
    rules: &Rules,
    state: &mut EconomyState,
    ways: &mut Roads,
    now: u64,
) -> Result<(LookReport, Vec<usize>), DataError> {
    for place in 0..state.places.len() {
        for pop in 0..state.places[place].pops.len() {
            if (place, pop) != (0, CLERGY) {
                set_look(state, place, pop, now, None);
            }
        }
    }
    let mut report = LookReport::default();
    let mut cache = LookCache::new(state.places.len());
    run_looks_with_cache(rules, state, now, &[], ways, &mut report, &mut cache)?;
    assert_eq!(report.looks, 1);
    let worked = worked_in(&cache);
    assert_eq!(report.destinations, worked.len() as u64);
    Ok((report, worked))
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

fn stored(rules: &Rules, state: &EconomyState) -> Vec<Vec<u64>> {
    let totals = |place| crate::total_stored_goods(rules, place).unwrap();
    state.places.iter().map(totals).collect()
}

fn reports(state: &EconomyState) -> Vec<Vec<u64>> {
    let report = |place: &PlaceState| place.trade.market_report.clone().unwrap();
    state.places.iter().map(report).collect()
}

fn reload(rules: &Rules, state: &EconomyState, now: u64) -> EconomyState {
    let bytes = state.to_bytes().unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    crate::rehydrate_market_prices(rules, &mut loaded).unwrap();
    crate::validate_trade_state_at(rules, &loaded, now).unwrap();
    loaded
}

#[test]
fn reports_and_rotation_survive_supper_and_a_save_until_the_next_noon() {
    let rules = rules_with(&["ox_cart"]);
    let oats = good(&rules, "oats");
    let mut state = markets(&rules, 10);
    let house = storehouse(&rules, &mut state.places[3]);
    account(&mut state.places[3], house, PEASANT, oats, 11);
    for place in &mut state.places {
        place.trade.market_report = None;
    }
    crate::fixtures::save_fixture_prices(&mut state);
    let start = hours(at(10, 9));
    crate::validate_trade_state_at(&rules, &state, start).unwrap();
    crate::initialize_supper(&rules, &mut state, start).unwrap();
    assert_eq!(reports(&state), stored(&rules, &state));
    let held: u64 = state.places[3].pops.iter().map(|pop| pop.stock[oats]).sum();
    assert_eq!(reports(&state)[3][oats], held + 11, "the account once");

    let everywhere: Vec<usize> = (1..=10).collect();
    let mut ways = Roads::reaching(&everywhere, &everywhere);
    clergy_look(&rules, &mut state, &mut ways, start).unwrap();
    crate::run_noon_economy(&rules, &mut state, at(10, 12)).unwrap();
    let noon = reports(&state);
    assert_eq!(noon, stored(&rules, &state));
    crate::run_supper(&rules, &mut state, at(10, 18), &BTreeMap::new()).unwrap();
    state.places[1].pops[PEASANT].stock[oats] += 5;
    assert_eq!(reports(&state), noon);
    assert_ne!(noon, stored(&rules, &state), "the meal and the arrival");

    let evening = hours(at(10, 19));
    crate::fixtures::save_fixture_prices(&mut state);
    let mut loaded = reload(&rules, &state, evening);
    assert_eq!(loaded.to_bytes().unwrap(), state.to_bytes().unwrap());
    let mut seen = Vec::new();
    for game in [&mut state, &mut loaded] {
        set_look(game, 0, CLERGY, evening - 720, rotation(game));
        seen.push(clergy_look(&rules, game, &mut ways, evening).unwrap().1);
        crate::run_noon_economy(&rules, game, at(11, 12)).unwrap();
        assert_eq!(reports(game), stored(&rules, game));
    }
    assert_eq!((seen[0].len(), &seen[0]), (8, &seen[1]));
    assert_eq!(loaded.to_bytes().unwrap(), state.to_bytes().unwrap());

    let now = hours(at(11, 12));
    let refused = |change: &dyn Fn(&mut EconomyState)| {
        let mut bad = state.clone();
        change(&mut bad);
        let loaded = EconomyState::from_bytes(&bad.to_bytes().unwrap()).unwrap();
        crate::validate_trade_state_at(&rules, &loaded, now).is_err()
    };
    assert!(!refused(&|_| {}));
    assert!(refused(&|bad| {
        bad.places[2].trade.market_report.as_mut().unwrap().pop();
    }));
    assert!(refused(&|bad| bad.places[2].trade.market_report = None));
    assert!(refused(&|bad| {
        for place in &mut bad.places {
            place.trade.market_report = None;
        }
    }));
    for reached in [0, 11] {
        assert!(refused(&|bad| set_look(bad, 0, CLERGY, now, Some(reached))));
    }
    // The option's tag ends a place's trade state when the report is absent.
    let mut bytes = crate::PlaceTrade::default().to_bytes().unwrap();
    *bytes.last_mut().unwrap() = 2;
    assert!(matches!(
        crate::PlaceTrade::from_bytes(&bytes),
        Err(CanonicalError::BadTag { .. })
    ));
}
