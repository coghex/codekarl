//! The year before is replayed twice, the second time on the goods the first left (CK-788).

use std::sync::LazyLock;

use super::super::stage_a::{carry_goods, persist_balances, validate_holdings};
use super::*;
use crate::{expedition::species_of, food_energy::FoodHistory, spoilage::Ages};

/// A shipped place, what one year alone makes of it, and the start.
struct Years {
    rules: Rules,
    /// As the structural build left it.
    structural: PlaceState,
    /// After one year from empty stores, with that year's records written.
    once: PlaceState,
    once_ledger: PlaceLedger,
    /// As the second time begins.
    begun: PlaceState,
    start: PlaceState,
    ledger: PlaceLedger,
    handoff: StageAPlace,
}

static YEARS: LazyLock<Years> = LazyLock::new(|| {
    let mut rules = shipped();
    // Nobody weaves or tans here. The homes wear the flax of the fields, so that a year ends with wear left over (CK-812).
    let flax = good(&rules, "flax");
    rules.goods[flax].clothing_person_days = 120;
    rules.goods[flax].tags.push("clothing".into());
    let (structural, land) = whole_window::shipped_place(&rules);
    let first_day = date(768, 10, 9, 0);
    let mut once = structural.clone();
    let common = common(&rules, &once, &land, first_day);
    let end = replay_place_inner(&rules, &mut once, &land, 530_000, &common, first_day).unwrap();
    let mut begun = structural.clone();
    carry_goods(&rules, &once, &mut begun);
    persist_balances(&rules, &mut once, &end.households).unwrap();
    end.food_pay.write(&mut once, &end.food_made).unwrap();
    let mut state = crate::EconomyState {
        places: vec![structural.clone()],
        ..crate::EconomyState::default()
    };
    let input = StageAInput {
        place_id: &structural.id,
        land: &land,
        latitude_e4: 530_000,
    };
    let (mut handoff, mut ledgers) = replay_world(&rules, &mut state, first_day, &[input]).unwrap();
    Years {
        once,
        once_ledger: end.ledger,
        begun,
        start: state.places.remove(0),
        ledger: ledgers.remove(0),
        handoff: handoff.places.remove(0),
        structural,
        rules,
    }
});

/// Every holding of the place with its ages: the homes, the stores, the common accounts and the homes' accounts.
fn holdings(place: &PlaceState) -> Vec<(&[u64], Ages)> {
    let homes = place.pops.iter();
    let mut all: Vec<_> = homes
        .map(|pop| (&*pop.stock, pop.consumption.stock_spoilage.clone()))
        .collect();
    for building in &place.buildings {
        let ages = &building.recipe_state;
        all.push((&building.stock, ages.stock_spoilage.clone()));
        if let Some(accounts) = &building.storehouse_accounts {
            all.push((&accounts.communal, ages.communal_spoilage.clone()));
            for (key, stock) in (0..).zip(&accounts.pops) {
                let ages = ages.account_spoilage.get(&key).cloned();
                all.push((stock, ages.unwrap_or_default()));
            }
        }
    }
    all
}

#[test]
fn the_second_time_begins_with_what_the_first_left_once() {
    let years = &*YEARS;
    let rules = &years.rules;
    // Good by good and holder by holder, with the ages.
    assert_eq!(holdings(&years.begun), holdings(&years.once));
    let aged = |place: &PlaceState| {
        let all = holdings(place);
        let held = all.iter().filter(|(stock, _)| stock.iter().any(|&u| u > 0));
        let aged = all.iter().filter(|(_, ages)| !ages.is_empty());
        (held.count(), aged.count())
    };
    let (held, old) = aged(&years.begun);
    assert!(held > 8 && old > 4, "{held} {old}");
    // The second ledger began with that, the herds aside, and the first with nothing.
    for g in 0..rules.goods.len() {
        let beast = species_of(rules, g).is_some();
        let left = if beast {
            0
        } else {
            years.once_ledger.end_stock[g]
        };
        assert_eq!(years.ledger.start_stock[g], left, "{}", rules.goods[g].id);
        assert!(beast || years.once_ledger.start_stock[g] == 0);
        // It balances with it.
        let used = years.ledger.household_opened[g]
            + years.ledger.recipe_opened[g]
            + years.ledger.upkeep_opened[g]
            + years.ledger.physical_loss[g]
            + years.ledger.overflow_loss[g];
        let had = years.ledger.start_stock[g] + years.ledger.gross_produced[g];
        assert_eq!(had, used + years.ledger.end_stock[g]);
    }
}

/// The second year makes its own night soil, from nothing eaten before it, and hands the last part of a load to play (CK-875).
#[test]
fn both_years_make_night_soil_and_only_goods_pass_between_them() {
    let years = &*YEARS;
    let soil = good(&years.rules, "night_soil");
    for ledger in [&years.once_ledger, &years.ledger] {
        assert!(ledger.gross_produced[soil] > 0);
        assert_eq!(ledger.gross_recipe[soil], 0);
    }
    let parts = |place: &PlaceState| -> Vec<u64> {
        let pops = place.pops.iter();
        pops.map(|pop| pop.consumption.night_soil_kcal).collect()
    };
    assert!(parts(&years.begun).iter().all(|&kcal| kcal == 0));
    let left = parts(&years.start);
    assert!(left.iter().any(|&kcal| kcal > 0));
    assert!(left.iter().all(|&kcal| kcal < 1_000_000));
}

#[test]
fn a_storehouses_accounts_are_carried_apart_and_counted_once() {
    let rules = shipped();
    let (oats, cattle) = (good(&rules, "oats"), good(&rules, "cattle"));
    assert!(species_of(&rules, cattle).is_some());
    let key = u32::try_from(oats).unwrap();
    let mut structural = place(&rules, 2);
    let house = storehouse(&rules, &mut structural);
    let mut left = structural.clone();
    let building = &mut left.buildings[house];
    building.stock[oats] = 12;
    building.recipe_state.communal_spoilage.set(key, 70);
    let ages = Ages::default();
    let ages = building
        .recipe_state
        .account_spoilage
        .entry(1)
        .or_insert(ages);
    ages.set(key, 30);
    let accounts = building.storehouse_accounts.as_mut().unwrap();
    (accounts.communal[oats], accounts.pops[1][oats]) = (7, 5);
    // The replay moves no beasts, and the opening's stand whatever it left.
    structural.pops[0].stock[cattle] = 3;
    let mut begun = structural.clone();
    carry_goods(&rules, &left, &mut begun);
    let building = &begun.buildings[house];
    let accounts = building.storehouse_accounts.as_ref().unwrap();
    assert_eq!((building.stock[oats], accounts.communal[oats]), (12, 7));
    assert_eq!((accounts.pops[0][oats], accounts.pops[1][oats]), (0, 5));
    let ages = &building.recipe_state;
    assert_eq!(ages.communal_spoilage.get(key), 70);
    assert_eq!(ages.account_spoilage.keys().collect::<Vec<_>>(), [&1]);
    assert_eq!(ages.account_spoilage[&1].get(key), 30);
    assert_eq!(begun.pops[0].stock[cattle], 3);
    validate_holdings(&rules, &begun).unwrap();
    assert_eq!(
        PlaceLedger::new(&rules, &begun).unwrap().start_stock[oats],
        12
    );
}

#[test]
fn nothing_but_goods_is_carried() {
    let years = &*YEARS;
    let (once, ledger) = (&years.once, &years.once_ledger);
    // The first year ends with heat and wear left over, opened units, manure drying, digging and records of pay.
    assert!(once.pops.iter().any(|pop| pop.consumption.hearth_milli > 0));
    assert!(
        once.pops
            .iter()
            .any(|pop| pop.clothing_state.balance_tenths > 0)
    );
    assert!(
        ledger
            .pantry_remaining_milli
            .iter()
            .any(|left| *left != Ratio::ZERO)
    );
    assert!(
        ledger
            .food_pantry_remaining_kcal
            .iter()
            .any(|&left| left > 0)
    );
    let farms = once.buildings.iter();
    assert!(farms.clone().any(|b| !b.recipe_state.drying.is_empty()));
    assert!(
        farms
            .clone()
            .any(|b| b.digging != crate::Digging::default())
    );
    let paid = |pop: &crate::PopState| pop.consumption.food_out_history != FoodHistory::default();
    assert!(once.pops.iter().any(paid));
    // None of the digging or the drying manure is carried. Clearing the goods below would hide it.
    assert_eq!(years.begun.dug_ground, years.structural.dug_ground);
    for (begun, built) in years
        .begun
        .buildings
        .iter()
        .zip(&years.structural.buildings)
    {
        assert_eq!(begun.digging, built.digging);
        assert_eq!(begun.recipe_state.drying, built.recipe_state.drying);
    }
    // Without its goods the place is as the opening built it.
    let mut begun = years.begun.clone();
    whole_window::clear_holdings(&mut begun);
    assert_eq!(begun, years.structural);
}

#[test]
fn the_herds_stand_after_both_years() {
    let years = &*YEARS;
    let herds = |place: &PlaceState| {
        let of = place
            .buildings
            .iter()
            .map(|building| building.herds.clone());
        of.collect::<Vec<_>>()
    };
    let opening = herds(&years.structural);
    assert!(opening.iter().flatten().any(|&beasts| beasts > 0));
    assert_eq!(herds(&years.once), opening);
    assert_eq!(herds(&years.begun), opening);
    assert_eq!(herds(&years.start), opening);
}

#[test]
fn a_place_that_makes_nothing_stays_empty() {
    let rules = shipped();
    let mut empty = place(&rules, 1);
    empty.pops[0].clothing_state.balance_tenths = 0;
    let start = date(768, 10, 9, 0);
    let land = LandCounts::default();
    let mut once = empty.clone();
    let end = replay_place_inner(&rules, &mut once, &land, 530_000, &Vec::new(), start).unwrap();
    end.food_pay.write(&mut once, &end.food_made).unwrap();
    once.now = ck_sim::GameTime::from_date(start).unwrap();
    let mut state = crate::EconomyState {
        places: vec![empty],
        ..crate::EconomyState::default()
    };
    let input = StageAInput {
        place_id: &once.id,
        land: &land,
        latitude_e4: 530_000,
    };
    let (_, ledgers) = replay_world(&rules, &mut state, start, &[input]).unwrap();
    assert_eq!(state.places[0], once);
    assert_eq!(ledgers[0], end.ledger);
}

#[test]
fn only_the_second_year_reaches_play() {
    let years = &*YEARS;
    let (once, start) = (&years.once_ledger, &years.ledger);
    // The two years differ, and what is handed on is the second's alone. The checkpoint test compares all of it.
    assert_ne!(once.gross_produced, start.gross_produced);
    assert_eq!(years.handoff.gross_produced, start.gross_produced);
    let spare = years.handoff.export_surplus.iter();
    assert!(spare.clone().any(|&units| units > 0));
    assert!(
        spare
            .zip(&start.end_stock)
            .all(|(spare, held)| spare <= held)
    );
    let labourers = |place: &PlaceState| {
        let pop = place
            .pops
            .iter()
            .find(|pop| pop.kind == "labourer")
            .unwrap();
        pop.consumption.food_history.forecast_months()
    };
    let (once, start) = (labourers(&years.once), labourers(&years.start));
    assert_ne!(once, start);
    // A year's pay, not two years'.
    let year = |months: [u64; 12]| months.iter().sum::<u64>();
    assert!(year(start) * 2 < year(once) * 3, "{once:?} {start:?}");
}

#[test]
fn a_year_that_began_with_other_goods_is_refused() {
    let rules = shipped();
    let mut local = place(&rules, 1);
    let oats = good(&rules, "oats");
    local.pops[0].stock[oats] = 5;
    let ledger = PlaceLedger::new(&rules, &local).unwrap();
    let mut begun = vec![0; rules.goods.len()];
    let closes = |begun: &[u64]| ledger.clone().finish_checkpoint(&rules, &local, begun);
    assert!(closes(&begun).is_err());
    begun[oats] = 5;
    closes(&begun).unwrap();
}
