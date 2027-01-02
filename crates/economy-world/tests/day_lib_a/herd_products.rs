//! Whole-day herd product tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy_production::internal::opening::starting_method_output;

use super::*;

#[test]
fn sheep_only_farm_makes_dairy_as_an_ordinary_crop() {
    let mut rules = shipped_rules();
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[farm_index]
        .herds
        .retain(|animal, _| animal == "sheep");
    rules.buildings[farm_index].methods.retain(|method| {
        method
            .herding
            .as_ref()
            .is_none_or(|species| species == "sheep")
    });
    for method in &mut rules.buildings[farm_index].methods {
        method.recipes.retain(|recipe| match &recipe.input {
            RecipeInput::Good(_) | RecipeInput::Class(_) => true,
            RecipeInput::Milk(species)
            | RecipeInput::Butcher(species)
            | RecipeInput::Shear(species) => species == "sheep",
        });
    }
    rules.buildings[farm_index].methods[0].annual_output =
        BTreeMap::from([("cow_milk".into(), 860)]);
    rules.buildings[farm_index].methods[0].made_by.clear();
    rules.buildings[farm_index].methods[0].score_share_pm =
        BTreeMap::from([("cow_milk".into(), 1000)]);
    let method = &rules.buildings[farm_index].methods[0];
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[farm_index],
            method,
            "cow_milk",
            860,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        )
        .unwrap(),
        602
    );
    flatten_pasture(&mut rules);
    rules
        .suitability
        .get_mut(FLAT)
        .unwrap()
        .insert("cow_milk".to_owned(), 700);
    let mut state = shipped_production_fixture(&rules);
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    let cow_milk = good_at(&rules, "cow_milk");
    let farm = &mut state.places[0].buildings[0];
    farm.herds = vec![0, 0, 1, 0];
    for record in &mut farm.level_records {
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::new(12 * 144_000);
        }
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let date = Date {
        year: 768,
        month: 1,
        day: 15,
        hour: 12,
    };
    let daily = run_daily_economy(&rules, &mut state, date).unwrap();
    let milk_ticks = u128::from(daily.produced[cow_milk]) * daily_production::TICKS_PER_UNIT
        + state.places[0].buildings[0].production_carries[0][cow_milk];
    assert!(milk_ticks > 0);
    assert_eq!(daily.produced[good_at(&rules, "wool")], 0);
    let cattle = HerdCapacity { maximum: 12 };
    rules.buildings[farm_index]
        .herds
        .insert("cattle".into(), cattle);
    let method = &rules.buildings[farm_index].methods[0];
    assert_eq!(
        starting_method_output(
            &rules,
            &rules.buildings[farm_index],
            method,
            "cow_milk",
            860,
            Some("pasture"),
            &FarmlandQuality::uniform(550)
        )
        .unwrap(),
        602
    );
    flatten_pasture(&mut rules);
    let mut with_cattle = shipped_production_fixture(&rules);
    stock_fixture_upkeep(&rules, &mut with_cattle.places[0].buildings[0]);
    with_cattle.places[0].buildings[0].herds = vec![1, 0, 1, 0];
    for record in &mut with_cattle.places[0].buildings[0].level_records {
        for account in record.unpaid_work.values_mut() {
            *account = bigint::Big::new(12 * 144_000);
        }
    }
    prepare_test_people(&mut with_cattle.places[0]);
    rehydrate_market_prices(&rules, &mut with_cattle).unwrap();
    let january = run_daily_economy(&rules, &mut with_cattle, date).unwrap();
    let cattle_ticks = u128::from(january.produced[cow_milk]) * daily_production::TICKS_PER_UNIT
        + with_cattle.places[0].buildings[0].production_carries[0][cow_milk];
    // `flatten_pasture` restores 1,000‰ suitability after the first run's 700‰.
    assert_eq!(cattle_ticks * 7, milk_ticks * 10);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tracks both daily milking and annual shearing carries across a boundary year."
)]
fn milk_and_shearing_keep_separate_output_carries_across_years() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    rules.seasons.insert(
        "cow_milk".into(),
        vec![0, 0, 0, 0, 0, 1000, 0, 0, 0, 0, 0, 0],
    );
    let milk_method = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|m| m.id == "milking")
        .unwrap();
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[milk_method]
        .recipes[0]
        .outputs_milli
        .insert("cow_milk".into(), 121_000);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let index = |id: &str| {
        u32::try_from(
            def.methods
                .iter()
                .position(|method| method.id == id)
                .unwrap(),
        )
        .unwrap()
    };
    let records = vec![
        level(0, index("cattle_herding"), Some("pasture"), 13),
        level(1, index("sheep_herding"), Some("pasture"), 13),
        level(2, index("milking"), None, 13),
        level(3, index("shearing"), None, 13),
    ];
    let mut state = shipped_production_fixture(&rules);
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    farm_with(&rules, &mut state, records);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 4;
    farm.herds = vec![1, 0, 1, 0];
    farm.recipe_state.culture = Some("connachta".into());
    farm.recipe_state.fleece.insert("sheep".into(), 12_000);
    farm.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        workers: 8,
        jobs: BTreeMap::from([("peasant_labour".into(), 8)]),
        labour: BTreeMap::new(),
    };
    let employment = farm.employment[0].clone();
    state.places[0].pops[0].employment[0] = employment;
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let milk = good_at(&rules, "cow_milk");
    let day = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 6,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert!(day.produced[milk] > 0);
    let milk_carry = state.places[0].buildings[0].production_carries[milk_method][milk];
    assert!(milk_carry > 0);
    let seed_shearing = |state: &mut EconomyState| {
        let month = &mut state.places[0].buildings[0].level_records[3].shear_month;
        month.add_day(1, 1000).unwrap();
        month.add_work(&fractions::Fraction::integer(1)).unwrap();
    };
    seed_shearing(&mut state);
    let date = Date {
        year: 768,
        month: 7,
        day: 1,
        hour: 12,
    };
    let first = run_closing_payday(&rules, &mut state, date).unwrap();
    assert_eq!(first.produced[good_at(&rules, "wool")], 1);
    assert_eq!(
        state.places[0].buildings[0].recipe_state.output_milli["wool"],
        500
    );
    state.places[0].buildings[0]
        .recipe_state
        .fleece
        .insert("sheep".into(), 12_000);
    seed_shearing(&mut state);
    let second = run_closing_payday(&rules, &mut state, Date { year: 769, ..date }).unwrap();
    assert_eq!(second.produced[good_at(&rules, "wool")], 2);
    assert_eq!(
        state.places[0].buildings[0].production_carries[milk_method][milk],
        milk_carry
    );
}
