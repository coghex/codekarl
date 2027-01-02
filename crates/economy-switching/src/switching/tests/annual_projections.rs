//! Seasonal maturation and annual production forecasts.

use super::*;

fn assert_november_ordinary_maturity() {
    let (mut rules, place) = fixture(1200, "oats");
    let (year, month) = forecast_start(Date {
        year: 768,
        month: 11,
        day: 14,
        hour: 12,
    })
    .unwrap();
    assert_eq!((year, month), (768, 12));
    let building = &place.buildings[1];
    let oats = crate::tests::good_at(&rules, "oats");
    for (season_month, numerator) in [(11, 1), (10, 12)] {
        let mut season = vec![0; 12];
        season[season_month] = 1000;
        rules.seasons.insert("grain".into(), season);
        let def = definition(&rules, building).unwrap();
        let record = &building.level_records[0];
        let forecast = |full| {
            output(
                &rules,
                &place,
                building,
                def,
                &def.methods[0],
                record.ground.as_deref(),
                1,
                month,
                &crate::FarmlandQuality::uniform(1000),
                full,
                None,
                None,
            )
            .unwrap()[oats]
                .clone()
        };
        let mature = forecast(true);
        let growing = forecast(false);
        assert_ne!(mature, Fraction::integer(0));
        assert_eq!(
            growing.mul(&Fraction::integer(12)),
            mature.mul(&Fraction::integer(numerator)),
            "season month {}",
            season_month + 1
        );
    }
}

#[test]
fn november_look_pairs_december_and_november_shares_with_their_maturity() {
    assert_november_ordinary_maturity();
}

#[test]
fn november_look_forecasts_december_through_the_next_november_once() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 0;
    rules.seasons.insert(
        "november_milk".into(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000, 0],
    );
    let milk = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let def_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    rules.buildings[def_index]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 100;
    let herding = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let method = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let recipes = &mut rules.buildings[def_index].methods[method].recipes;
    recipes.retain(
        |recipe| matches!(&recipe.input, crate::RecipeInput::Milk(species) if species == "cattle"),
    );
    recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
    recipes[0].work_milli = 1000;
    recipes[0].season = Some("november_milk".into());
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records = vec![
        crate::tests::level(0, u32::try_from(herding).unwrap(), Some("pasture"), 13),
        crate::tests::level(1, u32::try_from(method).unwrap(), None, 13),
    ]
    .into();
    building.method_levels.fill(0);
    building.method_levels[herding] = 1;
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 30;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let prices = vec![1; rules.goods.len()];
    let (year, month) = forecast_start(Date {
        year: 768,
        month: 11,
        day: 14,
        hour: 12,
    })
    .unwrap();
    assert_eq!((year, month), (768, 12));
    let projection = joint_projection(
        &rules, building, def, &pools, &staff, 1000, year, month, &prices,
    )
    .unwrap();
    assert_eq!(projection.output[milk], Fraction::integer(30));
    assert_november_ordinary_maturity();
}

#[test]
fn joint_projection_opens_a_stored_input_once_over_the_year() {
    let (mut rules, mut place) = fixture(100, "oats");
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let input = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let product = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let def_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    let mut method = rules.buildings[def_index].methods[0].clone();
    method.id = "fixture_recipe".into();
    method.resource = "none".into();
    method.grows = false;
    method.annual_output.clear();
    method.score_share_pm.clear();
    method.producer = Some("peasant_labour".into());
    method.recipes = vec![crate::Recipe {
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        input: crate::RecipeInput::Good("oats".into()),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("cow_milk".into(), 1000)]),
        season: None,
    }];
    let method_index = rules.buildings[def_index].methods.len();
    rules.buildings[def_index].methods.push(method);
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method_index] = 1;
    building.herds.fill(0);
    building.stock.fill(0);
    building.stock[input] = 1;
    crate::tests::stock_fixture_upkeep(&rules, building);
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut prices = vec![0; rules.goods.len()];
    prices[input] = 90;
    prices[product] = 100;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    assert_eq!(result.output[product], Fraction::integer(1));
    assert_eq!(result.debit, Fraction::integer(90));
    let mut base = wanted_base(
        &rules,
        &place,
        &BTreeMap::new(),
        1,
        &crate::FarmlandQuality::uniform(1000),
        768,
        &prices,
        None,
    )
    .unwrap();
    assert_eq!(base.produced[product], Fraction::integer(1));
    base.goods[product] = Fraction::integer(1);
    let others = wanted_without(
        &rules,
        &base,
        0,
        &vec![Fraction::integer(0); rules.goods.len()],
    );
    let own = wanted_without(&rules, &base, 0, &result.output);
    assert_eq!(others.goods[product], Fraction::integer(0));
    assert_eq!(own.goods[product], Fraction::integer(1));
}

#[test]
fn natural_look_keeps_carries_and_values_roomless_deaths() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 80;
    let animal = rules
        .goods
        .iter()
        .position(|good| good.id == "cattle")
        .unwrap();
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let herding = def
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let building = &mut place.buildings[0];
    building.herds.fill(0);
    building.herds[cattle] = 12;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.level_records[0].method = u32::try_from(herding).unwrap();
    building.level_records[0].paused = true;
    building.method_levels.fill(0);
    building.method_levels[herding] = 1;
    building.employment.fill(crate::Employment::default());
    let (_, grazing) = derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.herd_grazing_sums = grazing;
    let mut prices = vec![0; rules.goods.len()];
    prices[animal] = 20;
    let staying = natural_herd_value(&rules, &place, &place.buildings[0], def, 1, &prices).unwrap();
    assert_eq!(staying.magnitude, Fraction::integer(0));
    let mut roomless = place.buildings[0].clone();
    roomless.level_records.clear();
    roomless.method_levels.fill(0);
    roomless.herd_grazing_sums.fill(0);
    let after = natural_herd_value(&rules, &place, &roomless, def, 1, &prices).unwrap();
    assert!(after.negative);
    assert_eq!(positive_difference(&staying, &after), after.magnitude);
    assert!(after.magnitude.cmp(&Fraction::integer(100)) == Ordering::Greater);
}
