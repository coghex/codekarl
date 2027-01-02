//! Morning herd products, slaughter, births, and post-payday herd counts.

use super::*;
use ck_economy_consumption::internal::testing::{plan_place_morning_at, slaughtered};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness crosses the real closing payday and the following herd allocation."
)]
fn ck519_first_morning_uses_the_herd_after_payday_death() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    rules.seasons.insert(
        "cow_milk".into(),
        vec![0, 0, 0, 1000, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    rules.seasons.insert(
        "herd_births".into(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000],
    );
    rules.herd_standard_pm = 700;
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .min_wage_pm = 0;
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    rules.herd_species[cattle].deaths_pm_year = 1000;
    rules.herd_species[cattle].births_pm_year = 1000;
    rules.herd_species[cattle].head_per_herder = 10;
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    rules.buildings[kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 10;
    let herding = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    let butcher = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let milker = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let milk_recipe = rules.buildings[kind].methods[milker]
        .recipes
        .iter()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Milk(id) if id == "cattle"))
        .unwrap()
        .clone();
    rules.buildings[kind].methods[butcher].recipes.retain(
        |recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(id) if id == "cattle"),
    );
    rules.buildings[kind].methods[butcher]
        .recipes
        .push(milk_recipe);
    rules.buildings[kind].methods[herding].jobs[0].places = 1;
    rules.buildings[kind].methods[herding].jobs[0].id = "herder".into();
    rules.buildings[kind].methods[herding].producer = Some("herder".into());
    rules.buildings[kind].methods[butcher].jobs[0].places = 1;
    let cattle_good = crate::fixtures::good(&rules, "cattle");
    let beef = crate::fixtures::good(&rules, "beef");
    let milk = crate::fixtures::good(&rules, "cow_milk");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    crate::swap_tests::own(&mut place, farm, 0, 2);
    place.prices_milli[cattle_good] = 1;
    place.prices_milli[beef] = 1000;
    let building = &mut place.buildings[farm];
    building.employment[0].jobs =
        BTreeMap::from([("herder".into(), 1), ("peasant_labour".into(), 1)]);
    building.method_levels[herding] = 1;
    building.method_levels[butcher] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 8;
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries[cattle] = 4000;
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    crate::tests::prepare_test_people(&mut place);
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let mut state = crate::fixtures::world(vec![place]);
    let payday = crate::run_closing_payday(&rules, &mut state, date).unwrap();
    assert_eq!(payday.herd_deaths[cattle], 1);
    assert_eq!(state.places[0].buildings[farm].herds[cattle], 7);
    let definition = &rules.buildings[kind];
    let pools =
        crate::level_job_pools(definition, &state.places[0].buildings[farm].method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    assert_eq!(
        crate::herd_rooms(&rules, &state.places[0].buildings[farm]).unwrap()[cattle],
        Some(10)
    );
    assert_eq!(
        daily_production::herd_soft_limits(
            &rules,
            definition,
            &state.places[0].buildings[farm],
            &pools,
            &staffed
        )
        .unwrap()[cattle],
        Some(10)
    );
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let prices = state.places[0].prices_milli.clone();
    let mut plans = plan_place_morning_at(
        &rules,
        &state.places[0],
        &state.contracts,
        &prices,
        date,
        &today,
        &BTreeMap::new(),
    )
    .unwrap();
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let herd = plans[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut state.places[0],
            farm,
            &prices,
            4,
            &[1000, 1000],
            &[
                crate::fractions::Fraction::integer(1),
                crate::fractions::Fraction::integer(1),
            ],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(herd.herd_slaughter[cattle], 0);
    assert_eq!(herd.produced[milk], 28);
    assert_eq!(state.places[0].buildings[farm].herds[cattle], 7);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One witness follows the actual payday and morning across both reads."
)]
fn status_births_between_market_reads_protect_the_new_heads() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    rules.herd_standard_pm = 680;
    rules.seasons.insert(
        "herd_births".into(),
        vec![0, 0, 112, 0, 0, 0, 0, 0, 0, 0, 0, 888],
    );
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    rules.herd_species[cattle].births_pm_year = 1000;
    rules.herd_species[cattle].head_per_herder = 25;
    let kind = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 25;
    let herding = rules.buildings[kind]
        .methods
        .iter()
        .position(|m| m.id == "cattle_herding")
        .unwrap();
    let butcher = rules.buildings[kind]
        .methods
        .iter()
        .position(|m| m.id == "butchering")
        .unwrap();
    rules.buildings[kind].methods[herding].jobs[0].places = 1;
    rules.buildings[kind].methods[herding].jobs[0].id = "herder".into();
    rules.buildings[kind].methods[herding].producer = Some("herder".into());
    rules.buildings[kind].methods[butcher].jobs[0].places = 1;
    rules.buildings[kind].methods[butcher]
        .recipes
        .retain(|r| matches!(&r.input, crate::RecipeInput::Butcher(id) if id == "cattle"));
    let cattle_good = crate::fixtures::good(&rules, "cattle");
    let beef = crate::fixtures::good(&rules, "beef");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    place.pops[0].consumption.status = Some(crate::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "connachta".into(),
        components: Vec::new(),
        targets: [Some(crate::fractions::Fraction::integer(20)), None],
    });
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    crate::swap_tests::own(&mut place, farm, 0, 2);
    place.prices_milli[cattle_good] = 1;
    place.prices_milli[beef] = 1000;
    let building = &mut place.buildings[farm];
    building.employment[0].jobs =
        BTreeMap::from([("herder".into(), 1), ("peasant_labour".into(), 1)]);
    building.method_levels.fill(0);
    building.method_levels[herding] = 1;
    building.method_levels[butcher] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 18;
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_grazing_sums[cattle] = 1000;
    building.recipe_state.culture = Some("connachta".into());
    // Keep this status/commitment case independent of tool shortfalls and wages.
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    for offer in building.wage_offers.values_mut() {
        *offer = 0;
    }
    building.recipe_state.work_in_hand.insert(
        "butchering".into(),
        crate::WorkInHand {
            species: "cattle".into(),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 110_000)]),
            ..Default::default()
        },
    );
    crate::tests::prepare_test_people(&mut place);
    ck_economy_consumption::fixtures::settle_the_rest(&rules, &mut place, &["oats"]);
    ck_economy_consumption::fixtures::spare(&rules, &mut place, 0, "oats", 100_000);
    let locks = crate::contracts::PlaceEstateLocks::default();
    assert_eq!(
        crate::herd_wants_with_status(&rules, &place, &locks).unwrap()[farm][0][cattle],
        2
    );
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let mut state = crate::fixtures::world(vec![place]);
    crate::update_daily_prices(&rules, &mut state).unwrap();
    assert_eq!(
        state.places[0]
            .last_market_orders
            .as_ref()
            .unwrap()
            .buy_units[cattle_good],
        2
    );
    assert!(
        state.places[0].buildings[farm]
            .recipe_state
            .work_in_hand
            .contains_key("butchering")
    );
    let payday = crate::run_closing_payday(&rules, &mut state, date).unwrap();
    assert!(
        state.places[0].buildings[farm]
            .recipe_state
            .work_in_hand
            .contains_key("butchering"),
        "payday preserves the saved carcass"
    );
    assert_eq!(payday.herd_births[cattle], 2);
    assert_eq!(state.places[0].buildings[farm].herds[cattle], 20);
    assert_eq!(
        crate::herd_wants_with_status(&rules, &state.places[0], &locks).unwrap()[farm][0][cattle],
        0
    );
    let settlement_read = crate::daily_market_orders(&rules, &state.places[0]).unwrap();
    assert_eq!(settlement_read.buy_units[cattle_good], 0);
    let definition = &rules.buildings[kind];
    let pools =
        crate::level_job_pools(definition, &state.places[0].buildings[farm].method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let prices = state.places[0].prices_milli.clone();
    let mut plans = plan_place_morning_at(
        &rules,
        &state.places[0],
        &state.contracts,
        &prices,
        date,
        &today,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(slaughtered(&plans[farm])[cattle], 0);
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let ledger = plans[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut state.places[0],
            farm,
            &prices,
            4,
            &[1000, 1000],
            &[
                crate::fractions::Fraction::integer(1),
                crate::fractions::Fraction::integer(1),
            ],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(ledger.produced[beef], 110);
    assert_eq!(state.places[0].buildings[farm].herds[cattle], 20);
    let pop = &mut state.places[0].pops[0];
    pop.stock.fill(0);
    pop.consumption.pantry_kcal.fill(0);
    pop.consumption.pantry_hunger_centi.fill(0);
    pop.consumption.food_part_pm = 0;
    let mut emergency = crate::DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        opened: vec![0; rules.goods.len()],
        ticked: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..Default::default()
    };
    ck_economy_consumption::internal::testing::butcher_emergency(
        &rules,
        &mut state.places[0],
        0,
        1,
        &mut emergency,
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[farm].herds[cattle], 19,
        "starvation may use a reserved head"
    );
}

#[test]
fn ck886_a_herd_that_has_died_out_leaves_no_births_or_deaths_to_the_next() {
    for butcher in [false, true] {
        let rules = crate::fixtures::shipped();
        let at = |id: &str| {
            let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
            let mut methods = kind.unwrap().methods.iter();
            methods.position(|method| method.id == id).unwrap()
        };
        let mut species = rules.herd_species.iter();
        let cattle = species.position(|item| item.animal == "cattle").unwrap();
        let mut place = crate::fixtures::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
        crate::swap_tests::own(&mut place, farm, 0, 2);
        let building = &mut place.buildings[farm];
        building.method_levels[at("cattle_herding")] = 1;
        building.method_levels[at("butchering")] = u32::from(butcher);
        crate::tests::sync_levels(&rules, building);
        for record in &mut building.level_records {
            record.ground =
                (record.method as usize == at("cattle_herding")).then(|| "pasture".into());
        }
        building.herds = vec![0; rules.herd_species.len()];
        building.herd_birth_carries = building.herds.clone();
        building.herd_death_carries = building.herds.clone();
        building.herds[cattle] = 1;
        building.herd_birth_carries[cattle] = 500;
        building.herd_death_carries[cattle] = 11_950;
        crate::tests::prepare_test_people(&mut place);
        let mut state = crate::fixtures::world(vec![place]);
        let carries = |state: &crate::EconomyState| {
            let building = &state.places[0].buildings[farm];
            let carry = [&building.herd_birth_carries, &building.herd_death_carries];
            (building.herds[cattle], carry.map(|carry| carry[cattle]))
        };
        let day = |month| crate::fixtures::noon(768, month, 1);
        let payday = crate::run_closing_payday(&rules, &mut state, day(4)).unwrap();
        assert_eq!(payday.herd_deaths[cattle], 1);
        assert_eq!(carries(&state), (0, [0, 0]));
        // A herd that comes later counts its own months only, as one on a farm that never had another.
        let arriving = crate::herd_condition::HerdTransfer::healthy(5, 0);
        let building = &mut state.places[0].buildings[farm];
        put_heads(&rules, building, cattle, arriving).unwrap();
        crate::run_closing_payday(&rules, &mut state, day(5)).unwrap();
        let (heads, [births, deaths]) = carries(&state);
        assert_eq!(
            (heads, deaths),
            (5, 5 * rules.herd_species[cattle].deaths_pm_year)
        );
        assert!(births > 0);
    }
}
