//! Shared fixtures for look days, monthly steps and switching plans.

use super::*;

pub(super) const YEAR: u16 = 768;

pub(super) fn on(month: u8, year: u16) -> Date {
    Date {
        year,
        month,
        day: 1,
        hour: 12,
    }
}

/// The March fixture with people who keep no oats at home, so that its looks weigh the oats against other work by worth alone.
pub(super) fn march() -> (Rules, EconomyState, LandCounts) {
    let (mut rules, state, land) = hungry_march();
    crate::tests::homes_keep_none(&mut rules, &["oats"]);
    (rules, state, land)
}

/// The March fixture's rules and place, with the demand carried by a population that wants 100 oats and all the fuel it can
/// get, since the monthly step has no jobs: a level's oats are worth 100 a year to it, and its wood 600.
pub(super) fn hungry_march() -> (Rules, EconomyState, LandCounts) {
    let mut rules = level_rules();
    // The march weighs the oats and the wood of its levels; their by-products have their own witness.
    crate::fixtures::without_byproducts(&mut rules);
    rules.fertility_reference_pm = 1000;
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
    rules.seasons.insert(
        "hardwood".into(),
        vec![250, 250, 0, 0, 0, 0, 0, 0, 0, 0, 250, 250],
    );
    let oats = good_at(&rules, "oats");
    rules.goods[oats].hunger_centi = 36_500;
    rules
        .diet_profiles
        .insert("peasant".into(), BTreeMap::from([("oats".into(), 1000)]));
    rules
        .pop_types
        .iter_mut()
        .find(|p| p.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1000;
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods.truncate(4);
    // These tests isolate generic capacity switching; retain a fixed-output sea method.
    def.methods[1].id = "test_sea".into();
    def.methods[1].resource = "sea".into();
    def.methods[1].suitability = "sea".into();
    def.methods[1].size_units = 5;
    def.methods[1].jobs[0].places = 10;
    def.methods[1].made_by.clear();
    def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 8000)]);
    def.methods[1].score_share_pm = BTreeMap::from([("white_fish".into(), 1000)]);
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 100)]);
    def.methods[0].made_by.clear();
    def.methods[2].annual_output = BTreeMap::from([("hardwood".into(), 600)]);
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    place.buildings[0].herds.fill(0);
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].workers = 100;
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10), ("forest".into(), 8)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        sea: 0,
        ..Default::default()
    };
    (rules, state, land)
}

pub(super) fn step_at(
    rules: &Rules,
    state: &mut EconomyState,
    land: &LandCounts,
    date: Date,
    prices: u64,
) -> crate::ProductionLedger {
    // Settlement witnesses explicitly stage their candidate; cadence is covered separately.
    let place = &mut state.places[0];
    let price_vector = vec![prices; rules.goods.len()];
    for index in 0..place.buildings.len() {
        if place.buildings[index].planned_move.is_some() {
            continue;
        }
        let look = look_in_year_with_test_offers(
            rules,
            place,
            land,
            index,
            date.month,
            Some(date.year),
            &price_vector,
            &BTreeMap::new(),
        )
        .unwrap();
        if let Some(answer) = look.answer {
            let entry = &look.moves[answer];
            let fallback = MovePlan {
                ore_claims: Vec::new(),
                sources: vec![entry.level],
                grounds: vec![entry.ground.clone()],
                feeders: Vec::new(),
            };
            let selected = entry.plan.as_ref().unwrap_or(&fallback);
            let building = &place.buildings[index];
            let sources = selected
                .sources
                .iter()
                .map(|number| {
                    let record = building
                        .level_records
                        .iter()
                        .find(|record| record.number == *number)
                        .unwrap();
                    crate::PlannedSource {
                        number: record.number,
                        method: record.method,
                        ground: record.ground.clone(),
                    }
                })
                .collect();
            place.buildings[index].planned_move = Some(crate::PlannedMove {
                ore_claims: Vec::new(),
                records_version: building.records_version,
                sources,
                target: u32::try_from(entry.method).unwrap(),
                grounds: selected.grounds.clone(),
                feeders: Vec::new(),
                downsize: None,
            });
        }
    }
    apply_plans(rules, state, land, date, prices)
}

pub(super) fn apply_plans(
    rules: &Rules,
    state: &mut EconomyState,
    land: &LandCounts,
    date: Date,
    prices: u64,
) -> crate::ProductionLedger {
    let place_id = state.places[0].id.clone();
    let building_count = state.places[0].buildings.len();
    for pop in &mut state.places[0].pops {
        pop.employment
            .resize(building_count, crate::Employment::default());
    }
    crate::tests::prepare_test_people(&mut state.places[0]);
    let current_prices: Vec<_> = state.places[0]
        .prices_milli
        .iter()
        .zip(&rules.goods)
        .map(|(&price, good)| price.clamp(1, good.base_price * 5000))
        .collect();
    crate::rehydrate_market_prices(rules, state).unwrap();
    state.places[0].prices_milli = current_prices;
    state.places[0].month_opening_prices_milli.fill(prices);
    crate::fixtures::save_fixture_prices(state);
    crate::run_daily_economy_with_land(
        rules,
        state,
        date,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::from([(place_id, land.clone())]),
    )
    .unwrap()
}

pub(super) fn step(
    rules: &Rules,
    state: &mut EconomyState,
    land: &LandCounts,
    date: Date,
) -> crate::ProductionLedger {
    step_at(rules, state, land, date, 1)
}

pub(super) fn held(state: &EconomyState, good: usize) -> u64 {
    let place = &state.places[0];
    place.pops.iter().map(|p| p.stock[good]).sum::<u64>()
        + place.buildings.iter().map(|b| b.stock[good]).sum::<u64>()
}

pub(super) fn methods(state: &EconomyState, building: usize) -> Vec<u32> {
    state.places[0].buildings[building]
        .level_records
        .iter()
        .map(|record| record.method)
        .collect()
}

/// The march farm on a winter decision day, its offers committed and every price a thousand milli-units.
pub(super) fn winter_march(output: impl Fn(&mut Rules)) -> (Rules, EconomyState, LandCounts) {
    let (mut rules, mut state, land) = march();
    output(&mut rules);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.look = LookCadence::Winter;
    let place = &mut state.places[0];
    place.id = "place19".into();
    place.month_opening_prices_milli = vec![1000; rules.goods.len()];
    for method in &rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
    {
        for job in &method.jobs {
            place.buildings[0]
                .wage_offers
                .entry(job.id.clone())
                .or_insert(0);
        }
    }
    (rules, state, land)
}

pub(super) fn decision_day() -> Date {
    Date {
        year: YEAR,
        month: 11,
        day: 14,
        hour: 12,
    }
}

pub(super) fn good_named(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

/// Let nobody eat the herd's milk and meat. The hungry people of the fixture would be fed by them better than by the fish that
/// one of the herd's levels is to move to (CK-781).
pub(super) fn without_herd_food(rules: &mut Rules) {
    for id in ["cow_milk", "beef", "mutton"] {
        let good = good_at(rules, id);
        rules.goods[good].kcal = 0;
    }
}

/// A farm of ten levels on mixed farming with a herd of cattle that gives three goods, fish wanted so that a level passes
/// for the sea, no births or deaths, and prices that make a posted wage show.
pub(super) fn culling(head: u64) -> (Rules, EconomyState, LandCounts, usize) {
    let mut rules = level_rules();
    // The herd is what these cases are about, and not the fields' oats.
    crate::tests::homes_keep_none(&mut rules, &["oats"]);
    rules.fertility_reference_pm = 1000;
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].yields.push(HerdYield {
        good: "mutton".into(),
        units: 5,
    });
    let fish = good_at(&rules, "white_fish");
    rules.goods[fish].hunger_centi = 36_500;
    rules.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("white_fish".into(), 1000)]),
    );
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.retain(|name, _| name == "cattle");
    def.methods.retain(|method| {
        method
            .herding
            .as_ref()
            .is_none_or(|species| species == "cattle")
    });
    for method in &mut def.methods {
        method.recipes.retain(|recipe| match &recipe.input {
            crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_) => false,
            crate::RecipeInput::Milk(species)
            | crate::RecipeInput::Butcher(species)
            | crate::RecipeInput::Shear(species) => species == "cattle",
        });
    }
    def.methods.retain(|method| {
        method.herding.is_some() || !method.recipes.is_empty() || !method.annual_output.is_empty()
    });
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 100)]);
    def.methods[0].made_by.clear();
    def.methods[1].id = "test_sea".into();
    def.methods[1].resource = "sea".into();
    def.methods[1].suitability = "sea".into();
    def.methods[1].size_units = 5;
    def.methods[1].jobs[0].places = 10;
    def.methods[1].made_by.clear();
    def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 8000)]);
    def.methods[1].score_share_pm = BTreeMap::from([("white_fish".into(), 1000)]);
    let mut state = shipped_production_fixture(&rules);
    farm_with(
        &rules,
        &mut state,
        (0..10).map(|n| level(n, 0, Some("pasture"), 13)).collect(),
    );
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    place.buildings[0].herds.fill(0);
    place.buildings[0].herds[cattle] = head;
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].workers = 20_000;
    place.prices_milli = vec![1000; rules.goods.len()];
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 40)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 40_000)]),
        fertile_cells: 40,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 40)]),
        sea: 1,
        ..Default::default()
    };
    (rules, state, land, cattle)
}
