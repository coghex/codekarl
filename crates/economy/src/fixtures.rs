//! The fixture places and rules of the economy's own tests (CK-391, CK-433), shared with the application's tests of what reads them: a
//! place of up to three pops with the shipped prices and a diet that gives each a target for oats, barley, fish and honey, helpers that
//! set a pop's spare or lack against its real target, and the trade world of a trader and a destination. Hidden from the documentation:
//! it is for tests, the economy's own and the application's.

#![expect(
    missing_docs,
    clippy::must_use_candidate,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use std::{collections::BTreeMap, path::Path};

use super::{
    BuildingState, CounterBuckets, EconomyState, Employment, HerdCapacity, LandCounts, PlaceState,
    PlaceTrade, PopConsumption, PopGenetics, PopState, RecipeState, Rules, TradeCounters, Vehicle,
    WAGE_HISTORY_MONTHS, fuel, live_pop_target_units,
};

#[cfg(any(test, feature = "test-fixtures"))]
pub mod boat_camp;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod dairy;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod death_hours;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod evening_keeping;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod expeditions;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod fee_state;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod food_homes;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod food_lots;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod food_records;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod fuel_homes;
#[cfg(any(test, feature = "test-fixtures"))]
mod ground;
#[cfg(any(test, feature = "test-fixtures"))]
pub use ground::{oats_only, pasture_and_bog, rules_without_farm_upkeep, two_fields};
#[cfg(any(test, feature = "test-fixtures"))]
pub mod fuel_stacks;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod home_fuel;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod home_stores;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod islands;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod last_hand;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod live_day;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod nobles;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod noon_places;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod owner_order;
#[cfg(any(test, feature = "test-fixtures"))]
mod placement;
#[cfg(any(test, feature = "test-fixtures"))]
pub use placement::{
    add_abandoned_camp, ranked_transfer_fixture, released_man, return_to_an_abandoned_camp,
    storehouse_after_a_peasant_farm, two_producers,
};
#[cfg(any(test, feature = "test-fixtures"))]
mod places;
#[cfg(any(test, feature = "test-fixtures"))]
pub use places::{
    account, add_building, building_state, capacity, cattle_farm, head, hire_kinds, leave_nobody,
    own, small, stock, storehouse,
};
#[cfg(any(test, feature = "test-fixtures"))]
pub mod own_shops;
#[cfg(any(test, feature = "test-fixtures"))]
mod production;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod replay;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod security_world;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod swaps;
#[cfg(any(test, feature = "test-fixtures"))]
mod synthetic;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod workers_farm;
#[cfg(any(test, feature = "test-fixtures"))]
pub mod wrights;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::daily_consumption::noon_replay_probe::NoonReplayProbe;
#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::supper_state::{
    clear_pending_supper, has_pending_supper, seed_supper_state, set_supper_last_completed,
    supper_last_completed,
};
#[cfg(any(test, feature = "test-fixtures"))]
pub use production::{
    FLAT, SEPTEMBER_DAY, farm_with, flatten_pasture, homes_keep_none, level, level_rules,
    production_fixture, set_monastery_staffing, shipped_production_fixture, stock_fixture_upkeep,
    sync_all_levels, sync_levels, two_method_staffing_fixture, with_farm_wood, without_horses,
};
#[cfg(any(test, feature = "test-fixtures"))]
pub use synthetic::{
    accounting_rules, accounting_state, add_empty_comfort_profile, add_fixture_maintenance_goods,
    daily_accounting_fixture, direct_diet_fixture, employed_place, fixture_culture, good_at,
    inland_pop, install_fixture_herds, jobs, prepare_test_people, provisional_accounting_state,
    reserve_test_building, reserve_test_place, reserve_test_pop, seed_test_worked_days,
    shipped_rules, stock_daily_fixture_upkeep, tiny_rules, tiny_start_data,
};

pub const PEASANT: usize = 0;
pub const CLERGY: usize = 1;
pub const THIRD: usize = 2;

/// Sum the live date-keyed daily water draws for a short fixture interval.
#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "The fixture keeps the live draw's complete key."
)]
pub fn daily_water_factor_sum(
    seed: u64,
    place: &str,
    building: usize,
    level: u32,
    year: u16,
    month: u8,
    days: u64,
    good: &str,
    sigma: u16,
    good_sigma: u16,
    rough: u16,
) -> u128 {
    (1..=days)
        .map(|day| {
            crate::daily_production::catch_factor(
                seed,
                place,
                building,
                level,
                ck_sim::Date {
                    year,
                    month,
                    day: u8::try_from(day).unwrap(),
                    hour: 0,
                },
                good,
                sigma,
                good_sigma,
                rough,
            )
        })
        .sum()
}

/// Gives a food so much of every nutrient that a home that eats a little of it lacks none, and takes no helping before the keeper.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn enrich(rules: &mut Rules, id: &str) {
    let food = good(rules, id);
    let food = &mut rules.goods[food];
    food.vitamin_c_mg = 100_000;
    food.vitamin_a_ug = 1_000_000;
    food.iron_mg = 100_000;
    food.iodine_ug = 500_000;
    food.calcium_mg = 2_000_000;
}

/// Survival holding and target at the live fuel draw.
pub fn survival_fuel_at_noon(rules: &Rules, place: &PlaceState, pop: &PopState) -> (u128, u128) {
    let holding = fuel::fuel_holding(rules, &pop.stock, pop.consumption.hearth_milli).unwrap();
    (
        holding.saturating_sub(u128::from(pop.consumption.comfort_milli)),
        fuel::fuel_year_target(rules, place, pop).unwrap(),
    )
}

pub fn shipped() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

/// A way the exact clipper or the whole-number clipper makes (CK-494), as the application's tests record it from the real network
/// (`clipped_boundary_ways.txt`, written and replayed by `expedition_route_whole_tests.rs` there; the economy's tests cannot make a way
/// themselves).
pub struct ClippedWay {
    /// The whole number of hours its trip is set at: the exact way and the whole-number way of one cut are either side of it.
    pub target: u64,
    /// The pace in metres an hour per thousand the way is searched and walked at (a party on foot).
    pub pace: u32,
    /// The nodes it runs between.
    pub nodes: (u64, u64),
    /// Its legs, with their keys and tide gates.
    pub legs: Vec<super::trade_data::expedition::Leg>,
}

/// The way `name` as the `clipper` ("exact" or "whole") makes it, from the record.
pub fn clipped_way(name: &str, clipper: &str) -> ClippedWay {
    use super::trade_data::expedition::{Delays, Hours, Leg, Mode, Speed, Term};
    use num_bigint::BigInt;
    use std::str::FromStr;
    let recorded = include_str!("clipped_boundary_ways.txt");
    let fraction = |text: &str| -> Hours {
        let (numer, denom) = text.split_once('/').unwrap();
        Hours::new(
            BigInt::from_str(numer).unwrap(),
            BigInt::from_str(denom).unwrap(),
        )
    };
    let word_after = |words: &[&str], key: &str| -> String {
        let at = words.iter().position(|word| *word == key).unwrap();
        words[at + 1].to_owned()
    };
    let mut lines = recorded.lines().peekable();
    while let Some(line) = lines.next() {
        let words: Vec<&str> = line.split(' ').collect();
        if words[0] != "way" || words[1] != name || words[2] != clipper {
            continue;
        }
        let mut legs = Vec::new();
        while let Some(next) = lines.peek().filter(|next| next.starts_with("leg ")) {
            let words: Vec<&str> = next.split(' ').collect();
            let key: Vec<u64> = word_after(&words, "key")
                .split(',')
                .map(|part| part.parse().unwrap())
                .collect();
            let terms = word_after(&words, "terms");
            legs.push(Leg {
                mode: match word_after(&words, "mode").as_str() {
                    "Land" => Mode::Land,
                    "Water" => Mode::Water,
                    other => panic!("a mode {other}"),
                },
                terms: if terms == "-" {
                    Vec::new()
                } else {
                    terms
                        .split(';')
                        .map(|term| {
                            let (work, speed) = term.split_once('@').unwrap();
                            let speed = match speed.split_once(':').unwrap() {
                                ("plain", value) => Speed::Plain(value.parse().unwrap()),
                                ("road", value) => {
                                    let parts: Vec<&str> = value.split(',').collect();
                                    Speed::Road {
                                        path: parts[0].parse().unwrap(),
                                        road: parts[1].parse().unwrap(),
                                        condition: parts[2].parse().unwrap(),
                                    }
                                }
                                other => panic!("a speed {other:?}"),
                            };
                            Term {
                                work: fraction(work),
                                speed,
                            }
                        })
                        .collect()
                },
                fixed: fraction(&word_after(&words, "fixed")),
                delays: match word_after(&words, "delays").as_str() {
                    "Along" => Delays::Along,
                    "AtStart" => Delays::AtStart,
                    "AtEnd" => Delays::AtEnd,
                    other => panic!("delays {other}"),
                },
                key: [key[0], key[1], key[2], key[3]],
                path: Vec::new(),
                along: Vec::new(),
                tide: match word_after(&words, "tide").as_str() {
                    "-" => None,
                    gate => {
                        let (latitude, longitude) = gate.split_once(',').unwrap();
                        Some([latitude.parse().unwrap(), longitude.parse().unwrap()])
                    }
                },
            });
            lines.next();
        }
        return ClippedWay {
            target: word_after(&words, "target").parse().unwrap(),
            pace: word_after(&words, "pace").parse().unwrap(),
            nodes: (
                word_after(&words, "from").parse().unwrap(),
                word_after(&words, "to").parse().unwrap(),
            ),
            legs,
        };
    }
    panic!("no recorded way {name} by the {clipper} clipper")
}

pub fn noon(year: u16, month: u8, day: u8) -> ck_sim::Date {
    ck_sim::Date {
        year,
        month,
        day,
        hour: 12,
    }
}

pub fn good(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|item| item.id == id).unwrap()
}

/// Compare cultured opening orders and moved member prices with the pre-culture baseline at every place.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn assert_ck462_shipped_opening_parity(rules: &Rules, state: &EconomyState, now: u64) {
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    crate::good_market::advance_markets(rules, state, &mut markets, now).unwrap();
    for (place, market) in state.places.iter().zip(markets) {
        for pop in &place.pops {
            assert!(
                state.culture_goods[&pop.culture]
                    .iter()
                    .all(|entry| entry.known),
                "{}: {} knows every shipped good",
                place.id,
                pop.culture
            );
        }
        let present = market.day_presence(rules.goods.len()).unwrap();
        let taste = crate::TasteSnapshot {
            cultures: &state.culture_goods,
            present: &present,
            latitude_e4: None,
        };
        let baseline = crate::daily_market_orders(rules, place).unwrap();
        let actual = crate::daily_market_orders_with_taste(rules, place, Some(&taste)).unwrap();
        let mut moved = market.clone();
        crate::good_market::step_prices(rules, &mut moved, &actual).unwrap();
        for (&key, entry) in &market.0 {
            let index = usize::try_from(key).unwrap();
            assert_eq!(
                (actual.buy_units[index], actual.sell_units[index]),
                (baseline.buy_units[index], baseline.sell_units[index]),
                "{} / {} orders",
                place.id,
                rules.goods[index].id
            );
            let good = &rules.goods[index];
            let buy = crate::value_at_price(baseline.buy_units[index], entry.price_milli).unwrap();
            let sell =
                crate::value_at_price(baseline.sell_units[index], entry.price_milli).unwrap();
            let target = if buy == 0 && sell == 0 {
                entry.price_milli
            } else {
                crate::target_price(good.base_price, buy, sell, rules.price_k_pm).unwrap()
            };
            let mut carry = entry.drift_carry;
            let expected = crate::drift_value(
                i64::try_from(entry.price_milli).unwrap(),
                i64::try_from(target).unwrap(),
                100,
                1000,
                &mut carry,
                1,
                i64::try_from(good.base_price * 5000).unwrap(),
            )
            .unwrap();
            assert_eq!(
                moved.0[&key].price_milli,
                u64::try_from(expected).unwrap(),
                "{} / {} price",
                place.id,
                good.id
            );
        }
    }
}

/// The shipped rules with every pop kind on one diet and comfort profile, so each pop has a target for oats, barley, fish and honey
/// (food) and for herbs (a comfort good with no hunger value), and with room for the stores unless a case narrows it.
/// The rules of a case written for the two fuels, hardwood and peat: brushwood (CK-495) is made and burnt in its own cases, and supplies
/// no fuel here.
pub fn without_brushwood_fuel(rules: &mut Rules) {
    for good in &mut rules.goods {
        if good.id == "brushwood" {
            good.supplies.insert("fuel".to_owned(), 0);
        }
    }
}

pub fn rules() -> Rules {
    let mut rules = shipped();
    without_brushwood_fuel(&mut rules);
    let diet = BTreeMap::from([
        ("oats".to_owned(), 400),
        ("barley".to_owned(), 200),
        ("white_fish".to_owned(), 200),
        ("honey".to_owned(), 200),
    ]);
    for kind in ["peasant", "clergy", "labourer", "noble"] {
        rules.diet_profiles.insert(kind.to_owned(), diet.clone());
        rules.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                (
                    "niceties".to_owned(),
                    BTreeMap::from([("herbs".to_owned(), 1000)]),
                ),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    for item in &mut rules.pop_types {
        if matches!(
            item.id.as_str(),
            "peasant" | "clergy" | "labourer" | "noble"
        ) {
            item.niceties_expectation_pm = 500;
        }
    }
    for item in &mut rules.goods {
        item.pop_limit_milli = 1_000_000_000;
    }
    rules.validate("fixture").unwrap();
    rules
}

/// A place of `pops` pops (peasants, monks, then labourers) of 1000 people each, with prices as the base prices.
pub fn place(rules: &Rules, pops: usize) -> PlaceState {
    let goods = rules.goods.len();
    let kinds = ["peasant", "clergy", "labourer"];
    PlaceState {
        month_food_reference: crate::contracts::month_food_reference(
            rules,
            &rules
                .goods
                .iter()
                .map(|good| good.base_price * 1000)
                .collect::<Vec<_>>(),
        ),
        market: crate::good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: crate::supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "fixture".to_owned(),
        pops: (0..pops)
            .map(|index| PopState {
                delivery_plan: crate::births::DeliveryPlan::default(),
                leave_carry: 0,
                ageing: crate::population::Ageing::default(),
                employment_allocations: Default::default(),
                condition_states: None,
                cell_weights: crate::weight::CellWeights::default(),
                cold_state: crate::cold::ColdState::default(),
                clothing_state: {
                    let mut clothing = crate::clothing::ClothingState::default();
                    clothing.balance_tenths = crate::clothing::daily_need(
                        &crate::population::Population::opening(600, 400, kinds[index] == "clergy"),
                    )
                    .unwrap()
                        * 365;
                    clothing
                },
                disease_state: crate::disease::DiseaseStates::default(),
                death_plans: crate::deaths::DeathPlans::default(),
                demography: crate::deaths::DemographyCounters::default(),
                cells: crate::population::Population::opening(600, 400, kinds[index] == "clergy"),
                id: 0,
                kind: kinds[index].to_owned(),
                culture: "gaelic".to_owned(),
                religion: "christianity".to_owned(),
                literacy_pm: 0,
                workers: 600,
                dependents: 400,
                employment: Vec::new(),
                stock: vec![0; goods],
                consumption: PopConsumption {
                    food_part_pm: 1000,
                    pantry_kcal: vec![0; goods],
                    ticking_carries: vec![0; goods],
                    ..PopConsumption::default()
                },
                counters: CounterBuckets::default(),
                short_on_rent: false,
                housed_last: false,
                genetics: PopGenetics::default(),
                pending_births: 0,
                pending_deaths: 0,
            })
            .collect(),
        buildings: Vec::new(),
        prices_milli: rules
            .goods
            .iter()
            .map(|item| item.base_price * 1000)
            .collect(),
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0; goods],
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: crate::PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::for_place(goods),
        trade: PlaceTrade::default(),
        security: crate::security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: crate::food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    }
}

pub fn target(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> u64 {
    u64::try_from(live_pop_target_units(rules, place, pop, good(rules, id)).unwrap()).unwrap()
}

/// Sets a pop's store so it holds `spare` above its target of a good.
pub fn spare(rules: &Rules, place: &mut PlaceState, pop: usize, id: &str, units: u64) {
    place.pops[pop].stock[good(rules, id)] = target(rules, place, pop, id) + units;
}

/// Sets a pop's store so it lacks `units` of its target of a good.
pub fn want(rules: &Rules, place: &mut PlaceState, pop: usize, id: &str, units: u64) {
    let goal = target(rules, place, pop, id);
    assert!(
        goal >= units,
        "{id}: target {goal} is below the want {units}"
    );
    place.pops[pop].stock[good(rules, id)] = goal - units;
}

pub fn set_price(rules: &Rules, place: &mut PlaceState, id: &str, price: u64) {
    place.prices_milli[good(rules, id)] = price * 1000;
}

/// Puts every good a case did not set at each pop's target, so it is neither spare nor wanted.
pub fn settle_the_rest(rules: &Rules, place: &mut PlaceState, set: &[&str]) {
    let fuel_is_set = rules
        .goods
        .iter()
        .any(|item| item.category_supplied("fuel", 1) > 0 && set.contains(&item.id.as_str()));
    for pop in 0..place.pops.len() {
        place.pops[pop].clothing_state.balance_tenths =
            crate::clothing::daily_need(&place.pops[pop].cells).unwrap() * 365;
        for item in &rules.goods {
            if !set.contains(&item.id.as_str()) {
                place.pops[pop].stock[good(rules, &item.id)] = target(rules, place, pop, &item.id);
            }
        }
        if !fuel_is_set {
            let heat = fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap();
            let (index, supply) = rules
                .goods
                .iter()
                .enumerate()
                .map(|(i, good)| (i, good.category_supplied("fuel", 1)))
                .max_by_key(|(_, supply)| *supply)
                .unwrap();
            if supply > 0 {
                place.pops[pop].stock[index] = u64::try_from(heat / supply).unwrap();
                place.pops[pop].consumption.hearth_milli = u64::try_from(heat % supply).unwrap();
            }
        }
    }
}

/// The case's rules: the farm keeps only cattle, ten head a level, so a one-level herd's maximum is 10 and its standard level 7 (two
/// thirds would be 6); an animal has no pop store, as shipped (its limit is zero). Oats are a food, herbs a comfort.
pub fn herd_rules() -> Rules {
    let mut rules = rules();
    for item in &mut rules.goods {
        if item.tags.iter().any(|tag| tag == "herd") {
            item.pop_limit_milli = 0;
        }
    }
    for building in &mut rules.buildings {
        building.herds.clear();
    }
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .herds
        .insert("cattle".to_owned(), HerdCapacity { maximum: 10 });
    for building in &mut rules.buildings {
        let herds = &building.herds;
        for method in &mut building.methods {
            method.recipes.retain(|recipe| match &recipe.input {
                super::RecipeInput::Good(_) | super::RecipeInput::Class(_) => true,
                super::RecipeInput::Butcher(species)
                | super::RecipeInput::Milk(species)
                | super::RecipeInput::Shear(species) => herds.contains_key(species),
            });
        }
        building.methods.retain(|method| {
            method
                .herding
                .as_ref()
                .is_none_or(|species| herds.contains_key(species))
                && (!method.annual_output.is_empty()
                    || method.herding.is_some()
                    || !method.recipes.is_empty())
        });
    }
    // Trade cases give this fixture's cattle farm 100 hands and the store room that follows them.
    let cattle = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    cattle.jobs[0].places = 100;
    rules.validate("fixture").unwrap();
    rules
}

/// The rules of the cases: looks on, the vehicles the case names (none are built that it does not name).
pub fn rules_with(vehicles: &[&str]) -> Rules {
    let mut rules = herd_rules();
    rules.expedition.looks = true;
    rules
        .vehicles
        .retain(|vehicle| vehicles.contains(&vehicle.id.as_str()));
    rules
}

/// A home place whose peasant wants `fish` fish and holds `barley` barley spare, nothing else lacking. Its prices are one.
pub fn home_place(rules: &Rules, id: &str, fish: u64, barley: u64) -> PlaceState {
    home_place_for_good(rules, id, "white_fish", fish, barley)
}

/// A trade home using a specified wanted good, with barley to offer.
pub fn home_place_for_good(
    rules: &Rules,
    id: &str,
    good_id: &str,
    wanted: u64,
    barley: u64,
) -> PlaceState {
    let mut home = place(rules, 3);
    // The peasant has a free vehicle of the first kind the case's rules hold (the ox-cart in the common rules).
    if !rules.vehicles.is_empty() {
        home.trade
            .vehicles
            .push(Vehicle::given(rules, (1, 0, PEASANT), |_| true).unwrap());
    }
    id.clone_into(&mut home.id);
    for item in ["oats", "barley"] {
        set_price(rules, &mut home, item, 1);
    }
    // Home is short of fish and dearer for it than the destination, so a trip that brings fish for barley gains.
    set_price(rules, &mut home, good_id, 4);
    settle_the_rest(rules, &mut home, &[]);
    want(rules, &mut home, PEASANT, good_id, wanted);
    spare(rules, &mut home, PEASANT, "barley", barley);
    home
}

/// A destination whose monks have `fish` fish to spare and want `barley` barley.
pub fn dest_place(rules: &Rules, id: &str, fish: u64, barley: u64) -> PlaceState {
    dest_place_for_good(rules, id, "white_fish", fish, barley)
}

/// A trade destination offering a specified good and wanting barley.
pub fn dest_place_for_good(
    rules: &Rules,
    id: &str,
    good_id: &str,
    offered: u64,
    barley: u64,
) -> PlaceState {
    let mut dest = place(rules, 3);
    id.clone_into(&mut dest.id);
    for item in ["oats", "barley", good_id] {
        set_price(rules, &mut dest, item, 1);
    }
    settle_the_rest(rules, &mut dest, &[]);
    spare(rules, &mut dest, CLERGY, good_id, offered);
    want(rules, &mut dest, CLERGY, "barley", barley);
    dest
}

/// What a building knows of ground that has a stone and a stick to pick up (CK-778).
pub const BOTH: crate::LocalTools = crate::LocalTools {
    stone: true,
    wood: true,
};

/// Ground that has a stone and a stick to pick up, and nothing else (CK-778).
pub fn stony_wood() -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 1)]),
        material_pm: BTreeMap::from([("fieldstone".into(), 1000)]),
        ..LandCounts::default()
    }
}

pub fn world(places: Vec<PlaceState>) -> EconomyState {
    let vehicles = places
        .iter()
        .map(|place| place.trade.vehicles.len() as u64)
        .sum();
    let mut state = EconomyState {
        supper: crate::SupperState::default(),
        contracts: crate::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        places,
        trade: TradeCounters {
            vehicles,
            ..TradeCounters::default()
        },
        waters: crate::Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: crate::OpeningPeasantReservations::default(),
    };
    seed_planning_cells(&mut state);
    state
}

/// A place that makes fish, an opening's producer (CK-478): a farm of one level with a level on the sea method, which no pop works.
pub fn fishery(rules: &Rules, place: &mut PlaceState) {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let (goods, methods) = (rules.goods.len(), definition.methods.len());
    let mut method_levels = vec![0; methods];
    for (index, method) in definition.methods.iter().enumerate() {
        if method.id == "sea_fishing" {
            method_levels[index] = 1;
        }
    }
    place.buildings.push(BuildingState {
        form: crate::BuildingForm::WattleClay,
        condition: crate::building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: crate::WorkersPart::default(),
        digging: crate::Digging::default(),
        storage: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: crate::LocalTools::default(),
        heir: None,
        opening_owner: None,
        owner_type: None,
        abandoned: false,
        kind: "farm".to_owned(),
        levels: 1,
        units: 2,
        method_levels,
        level_records: crate::LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![Employment::default(); place.pops.len()],
        stock: vec![0; goods],
        storehouse_accounts: None,
        production_carries: vec![vec![0; goods]; methods],
        method_suitability: vec![vec![0; goods]; methods],
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        fee_pending: vec![0; goods],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        records_version: 0,
        planned_move: None,
        labour_days: BTreeMap::new(),
        earnings: crate::workshop_earnings::WorkshopEarnings::default(),
    });
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
}

pub fn seed_planning_cells(state: &mut EconomyState) {
    // The food planner selects real adult cells, as it does in a started game.
    // Earlier trade fixtures predate disease membership and left it empty.
    for place in &mut state.places {
        for pop in &mut place.pops {
            if pop.disease_state.diseases.is_empty() {
                let mut track = crate::disease::DiseaseTrack {
                    introduction_ppm: 0,
                    cells: std::array::from_fn(|_| crate::disease::DiseaseCell::default()),
                };
                for stage in [
                    crate::population::Stage::Infant,
                    crate::population::Stage::Child,
                    crate::population::Stage::Adult,
                    crate::population::Stage::Disabled,
                    crate::population::Stage::Elder,
                ] {
                    for sex in [crate::population::Sex::Man, crate::population::Sex::Woman] {
                        let index = crate::deaths::DeathPlans::index(sex, stage);
                        let count = pop.cells.cell_count(sex, stage);
                        track.cells[index] = crate::disease::DiseaseCell::new(count, 0, 0);
                        pop.disease_state.plague[index] =
                            crate::disease::PlagueCell::new(count, 0, 0, 0);
                    }
                }
                pop.disease_state.diseases.insert("smallpox".into(), track);
            }
        }
    }
}

/// These hand-built trade fixtures predate sparse markets. Make their explicitly
/// chosen prices members before saving, just as a live market does.
pub fn save_fixture_prices(state: &mut EconomyState) {
    for place in &mut state.places {
        if place.month_opening_prices_milli.len() != place.prices_milli.len() {
            place
                .month_opening_prices_milli
                .clone_from(&place.prices_milli);
        }
        for (index, &price) in place.prices_milli.iter().enumerate() {
            place.market.0.insert(
                u32::try_from(index).unwrap(),
                crate::good_market::Entry {
                    price_milli: price,
                    month_opening_milli: place.month_opening_prices_milli[index],
                    drift_carry: place.price_drift_carries[index],
                    absent_days: 0,
                    present_today: false,
                },
            );
        }
    }
}

/// The shipped rules as they were before grain was ground (CK-877), for the cases that compare the goods of older rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn without_milling(mut rules: Rules) -> Rules {
    // Hay came after them, and no animal eats from the stores without the husks (CK-887).
    const GROUND: [&str; 4] = ["oatmeal", "barley_flour", "husks", "hay"];
    rules.animal_feed = crate::stored_feed::AnimalFeed::default();
    for kind in &mut rules.buildings {
        kind.spoil_pm.goods.remove("hay");
    }
    for kind in &mut rules.buildings {
        kind.methods.retain(|method| method.made_to_order.is_none());
    }
    for culture in rules.culture_goods.values_mut() {
        culture.known.retain(|id| !GROUND.contains(&id.as_str()));
    }
    rules
        .goods
        .retain(|good| !GROUND.contains(&good.id.as_str()));
    rules
}

/// Rules whose methods make their annual output alone: no fixed by-product (CK-495: brushwood) and no good made of the weight of a
/// grain (straw), for the cases that weigh the primary output of a method without them.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn without_byproducts(rules: &mut Rules) {
    for method in rules
        .buildings
        .iter_mut()
        .flat_map(|building| &mut building.methods)
    {
        for good in method.byproducts.keys() {
            method.made_by.remove(good);
        }
        method.byproducts.clear();
        method.weight_byproducts.clear();
    }
}

/// The rules as every forecast takes them, with the work to order set apart (CK-877), for a test that asks for a forecast itself.
pub fn forecast_rules(rules: &Rules) -> &Rules {
    rules.judging()
}

/// A place's annual estimate, in thousandths of a load, of the tools-class good its forestry levels make, at the staffing the place
/// stands with and fully ramped: the twelve months' nominal forestry output added (CK-498). It reads the state only, so the opening's
/// hiring is the staffing; the two trees compared give the same estimate for the same levels and staffing.
///
/// # Errors
/// Returns an error when a building's staffing or levels are inconsistent.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn opening_forestry_estimate_milli(
    rules: &Rules,
    place: &PlaceState,
) -> Result<u128, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    // An estimate takes the rules as forecasts do, with the work to order set apart.
    let rules = rules.judging();
    let mut total = ExactRatio::ZERO;
    for building in &place.buildings {
        let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind) else {
            continue;
        };
        if definition.methods.is_empty() {
            continue;
        }
        let away = vec![0_u64; building.employment.len()];
        let manager = crate::manager_factor(definition, building, &away, 1)?;
        let pools = crate::building_job_pools(definition, building)?;
        let staffed = crate::pool_staffing(&pools, &building.employment, &away, 1)?;
        let exact = staffed
            .iter()
            .map(|amount| ExactRatio::from(*amount))
            .collect::<Vec<_>>();
        let mut annual_only = definition.clone();
        for method in &mut annual_only.methods {
            method.byproducts.clear();
            method.weight_byproducts.clear();
        }
        for month in 1..=12_u8 {
            for record in &building.level_records {
                let method = annual_only
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| {
                        crate::missing_data("fixture.forestry".into(), "unknown method")
                    })?;
                let output = crate::forecast::joint_projection::look_month_output(
                    rules,
                    place,
                    &annual_only,
                    record,
                    &pools,
                    &exact,
                    manager,
                    month,
                    &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
                    13,
                )?;
                for good in crate::tools_goods(rules, method) {
                    total += crate::fractions::as_rational(&output[good]);
                }
            }
        }
    }
    Ok(u128::try_from((total * BigInt::from(1000)).to_integer()).unwrap_or(0))
}

/// The start that the scenario of Ireland in 768 writes.
pub fn shipped_scenario() -> crate::ScenarioEconomy {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    crate::ScenarioEconomy::load(assets.join("scenarios/ireland-768/economy.toml")).unwrap()
}

#[cfg(any(test, feature = "test-fixtures"))]
/// So many grams of a good lying open, with the part of a tick that they have lost.
pub fn lying(rules: &Rules, good: usize, grams: u64, age: u128) -> crate::stored_feed::OpenFeed {
    let ticks = u128::from(grams) * crate::stored_feed::ration::TICKS_PER_G;
    assert!(rules.goods[good].weight_g > 0);
    let mut feed = crate::stored_feed::OpenFeed::default();
    feed.set(u32::try_from(good).unwrap(), ticks.try_into().unwrap(), age);
    feed
}

/// Clear one physical good from a test place, preserving unrelated goods and
/// keeping the matching private spoilage ledgers and storehouse accounts consistent.
pub fn clear_fixture_good(place: &mut PlaceState, good: usize) {
    let key = u32::try_from(good).expect("fixture good index");
    for pop in &mut place.pops {
        clear_fixture_pop_good(pop, good);
    }
    for building in &mut place.buildings {
        building.stock[good] = 0;
        building.recipe_state.stock_spoilage.set(key, 0);
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal[good] = 0;
            for stock in &mut accounts.pops {
                stock[good] = 0;
            }
            building.recipe_state.communal_spoilage.set(key, 0);
            for ages in building.recipe_state.account_spoilage.values_mut() {
                ages.set(key, 0);
            }
            building
                .recipe_state
                .account_spoilage
                .retain(|_, ages| !ages.is_empty());
        }
    }
}

/// Clear one good and its matching age from a test pop.
pub fn clear_fixture_pop_good(pop: &mut PopState, good: usize) {
    pop.stock[good] = 0;
    pop.consumption
        .stock_spoilage
        .set(u32::try_from(good).expect("fixture good index"), 0);
}

/// Clear the stock and its matching spoilage ages in a test pop.
pub fn clear_fixture_pop_stock(pop: &mut PopState) {
    pop.stock.fill(0);
    pop.consumption.stock_spoilage = crate::spoilage::Ages::default();
}

/// A smithy of one level with a full year of everything it wants, owned by this household (CK-802).
#[cfg(any(test, feature = "test-fixtures"))]
pub fn full_smithy(rules: &Rules, place: &mut PlaceState, pop: usize) -> usize {
    let mut smithy =
        crate::craft_workshop(rules, place.pops.len(), "smithy", 1, Some("isles".into())).unwrap();
    smithy.opening_owner = Some(u32::try_from(pop).unwrap());
    place.buildings.push(smithy);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    let shop = place.buildings.len() - 1;
    for _ in 0..8 {
        let wants = building_wants(rules, place, shop).wants;
        for (held, want) in place.buildings[shop].stock.iter_mut().zip(wants) {
            *held += want;
        }
    }
    shop
}

/// What a building's plan keeps and wants at the place's prices.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn building_wants(
    rules: &Rules,
    place: &PlaceState,
    building: usize,
) -> crate::supply::StockPlan {
    let mut view = place.clone();
    crate::budget::building_plan(rules, place, &mut view, building, &place.prices_milli)
        .unwrap()
        .unwrap()
}

/// How many handles a smithy still needs for its year, in thousandths rounded up.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn handles_needed(rules: &Rules, place: &PlaceState, shop: usize) -> u64 {
    let plan = building_wants(rules, place, shop);
    let need = plan
        .choices
        .first()
        .map(|choice| &choice.need * num_bigint::BigInt::from(1000));
    need.map_or(0, |need| u64::try_from(need.ceil().to_integer()).unwrap())
}

/// Leaves a smithy with so little wood and bone that it needs this many handles, or less than one fewer.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn handles_short(rules: &Rules, place: &mut PlaceState, shop: usize, handles: u64) {
    let [wood, bone] = ["hardwood", "bone"].map(|id| good(rules, id));
    place.buildings[shop].stock[wood] = 0;
    place.buildings[shop].stock[bone] = 0;
    while handles_needed(rules, place, shop) > (handles + 20) * 1000 {
        place.buildings[shop].stock[wood] += 1;
    }
    while handles_needed(rules, place, shop) > handles * 1000 {
        place.buildings[shop].stock[bone] += 2;
    }
    let needed = handles_needed(rules, place, shop);
    assert!(needed > (handles - 1) * 1000, "{needed}");
}

/// Every household has its year of heat in turf and no wood.
#[cfg(test)]
pub(crate) fn warm_by_turf(rules: &Rules, place: &mut PlaceState) {
    let [wood, turf] = ["hardwood", "peat"].map(|id| good(rules, id));
    let heat = rules.goods[turf].category_supplied("fuel", 1);
    for pop in 0..place.pops.len() {
        let year = fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap();
        place.pops[pop].stock[wood] = 0;
        place.pops[pop].stock[turf] = u64::try_from(year.div_ceil(heat)).unwrap();
        place.pops[pop].consumption.hearth_milli = 0;
    }
}

/// Has the farm shear its cattle as it shears sheep in the shipped rules, for cases about the wool on an animal.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn shear_cattle(rules: &mut Rules) {
    let shipped = shipped();
    let methods = shipped.buildings.iter().flat_map(|kind| &kind.methods);
    let mut recipes = methods.flat_map(|method| &method.recipes);
    let shears = recipes.find(|recipe| matches!(recipe.input, crate::RecipeInput::Shear(_)));
    let mut recipe = shears.unwrap().clone();
    recipe.input = crate::RecipeInput::Shear("cattle".into());
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    farm.unwrap().methods[0].recipes.push(recipe);
}

/// Animals that a household holds for a job.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn held_job(rules: &Rules, number: u64, pop: u32, cattle: u64) -> crate::trade_data::Job {
    let mut animals = vec![0; rules.herd_species.len()];
    let species = &mut rules.herd_species.iter();
    animals[species
        .position(|species| species.animal == "cattle")
        .unwrap()] = cattle;
    crate::trade_data::Job {
        number,
        pop,
        kind: crate::trade_data::JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: animals.clone(),
        stock: vec![0; rules.goods.len()],
        animals,
        fleece: BTreeMap::default(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    }
}

/// Makes a grain one that must be milled before people can eat it.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn mark_unmilled(good: &mut crate::Good) {
    good.unmilled_kcal = std::mem::take(&mut good.kcal);
}
