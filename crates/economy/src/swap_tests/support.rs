//! Shared swap rules, ownership, stock, storehouse and herd fixtures.

use std::collections::BTreeMap;

use super::*;

/// The profiles of the hunger cases: every pop eats fish alone, and wants herbs and beeswax for comfort, so a pop's days of food are
/// its pounds of fish over ten (six people need 600 centi a day, a pound of fish gives 60).
pub(super) fn hunger_rules() -> Rules {
    let mut rules = rules();
    rules.food_energy.basal_pm = 1000;
    rules.food_energy.basal[1][0] = [0, 999];
    rules.food_energy.nonjob_activity_half_met[1] = 2;
    let fish = good(&rules, "white_fish");
    rules.goods[fish].kcal = 600;
    // Hunger-threshold cases use fish as a stable unit of food; separate
    // CK-518 witnesses exercise fresh fish and its spoilage.
    rules.goods[fish].spoil_ppm = 0;
    for kind in ["peasant", "clergy", "labourer", "noble"] {
        rules.diet_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([("white_fish".to_owned(), 1000)]),
        );
        rules.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                (
                    "niceties".to_owned(),
                    BTreeMap::from([("herbs".to_owned(), 500), ("beeswax".to_owned(), 500)]),
                ),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    rules.validate("fixture").unwrap();
    rules
}

pub(super) fn position(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> (u128, u128) {
    let found = pop_position(rules, place, pop, good(rules, id)).unwrap();
    (found.spare, found.want)
}

pub(crate) fn exchange(rules: &Rules, place: &mut PlaceState) {
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place.clone()],
        trade: TradeCounters::default(),
    };
    swap::run_daily_swaps(rules, &mut state).unwrap();
    *place = state.places.remove(0);
}

/// Every pop's store and account of every good, and the building stocks: the whole of what an exchange could change.
pub(super) fn goods_everywhere(place: &PlaceState) -> Vec<Vec<u64>> {
    let mut all = place
        .pops
        .iter()
        .map(|pop| pop.stock.clone())
        .collect::<Vec<_>>();
    for building in &place.buildings {
        all.push(building.stock.clone());
        if let Some(accounts) = &building.storehouse_accounts {
            all.extend(accounts.pops.iter().cloned());
            all.push(accounts.communal.clone());
        }
    }
    all
}

/// The place's physical total of each good: the pops' stores plus the storehouse's stock.
pub(super) fn total(rules: &Rules, place: &PlaceState) -> Vec<u64> {
    let mut sum = vec![0_u64; rules.goods.len()];
    for pop in &place.pops {
        for (index, units) in pop.stock.iter().enumerate() {
            sum[index] += units;
        }
    }
    for building in &place.buildings {
        for (index, units) in building.stock.iter().enumerate() {
            sum[index] += units;
        }
    }
    sum
}

/// The case of the design's example A, one turn by the named starter: oats 101, fish 30; the peasants have 20 bushels spare and want
/// 40 lb of fish, the monks 25 lb spare and want 6 bushels. Only `starter` has capacity (a day's, `ml`).
pub(super) fn example_a(starter: usize, ml: u64) -> (Rules, PlaceState) {
    let mut rules = rules();
    // Example A uses the old keeping fish as a fixed-price trade commodity.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut place = place(&rules, 2);
    set_price(&rules, &mut place, "oats", 101);
    set_price(&rules, &mut place, "white_fish", 30);
    spare(&rules, &mut place, PEASANT, "oats", 20);
    want(&rules, &mut place, PEASANT, "white_fish", 40);
    spare(&rules, &mut place, CLERGY, "white_fish", 25);
    want(&rules, &mut place, CLERGY, "oats", 6);
    // The other goods sit at their targets, so nothing else is offered or wanted.
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, starter, ml);
    (rules, place)
}

/// Fills the storehouse's grain kind with the communal account's filler so that exactly `free_ml` of its volume is free.
pub(super) fn fill_grain_room_to(
    rules: &mut Rules,
    place: &mut PlaceState,
    house: usize,
    free_ml: u128,
) {
    let peas = good(rules, "peas_beans");
    rules.goods[peas].volume_ml = 1;
    let capacity = 36_000_000_u128;
    let used: u128 = rules
        .goods
        .iter()
        .zip(&place.buildings[house].stock)
        .filter(|(item, _)| storehouse_group(&item.id) == Some(0))
        .map(|(item, units)| u128::from(item.volume_ml) * u128::from(*units))
        .sum();
    let filler = u64::try_from(capacity - free_ml - used).unwrap();
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[peas] = filler;
    place.buildings[house].stock[peas] = filler;
}

/// A pop's store takes no more of a good than it holds.
pub(super) fn at_its_limit(rules: &mut Rules, place: &PlaceState, pop: usize, id: &str) {
    let index = good(rules, id);
    let people = place.pops[pop].workers + place.pops[pop].dependents;
    rules.goods[index].pop_limit_milli = place.pops[pop].stock[index] * 1000 / people;
    // The limit's room is none: at most what the pop holds (the division may round the limit down a unit or two).
    assert!(
        u128::from(rules.goods[index].pop_limit_milli) * u128::from(people) / 1000
            <= u128::from(place.pops[pop].stock[index]),
        "{id}: the pop's store has no room for more"
    );
}

// CK-430 (trade part A): live animals in the swap and the herds' standard level (r163).
