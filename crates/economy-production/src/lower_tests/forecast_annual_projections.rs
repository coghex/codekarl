//! The joint year of a building's levels.

use crate::fixtures::{
    add_building, good, level, place, shipped, sync_levels, two_producers as fixture,
};
use crate::forecast::joint_projection::{
    JointProjection, LookUpkeep, joint_projection, joint_projection_with_upkeep, look_month_output,
};
use crate::forecast::monthly_forecasts::{monthly_herding_value, monthly_level_profit};
use crate::wage_offers::commit_wage_offers;
use ck_economy::fractions::{Fraction, SignedFraction};
use ck_economy::herd_condition::Conditions;
use ck_economy::internal::herd::{Step, step};
use ck_economy::internal::missing_data;
use ck_economy::internal::testing::set_pantry_age;
use ck_economy::{
    BuildingState, FarmlandQuality, Method, RecipeInput, derive_level_sums, level_job_pools,
    working_method_levels,
};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::cmp::Ordering;
use std::collections::BTreeMap;

fn projection_digest(projection: &JointProjection) -> u64 {
    ck_sim::fnv1a(
        format!(
            "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
            projection.output,
            projection.lost_mature,
            projection.lost_mature_by_level,
            projection.lost_ramped,
            projection.lost_ramped_by_level,
            projection.debit,
            projection.growth,
            projection.tool_need()
        )
        .as_bytes(),
    )
}

#[test]
fn joint_projection_does_not_let_dead_or_butchered_heads_produce_again() {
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
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    let def_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    let method = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    rules.buildings[def_index].methods[method].recipes.retain(
        |recipe| matches!(&recipe.input, RecipeInput::Butcher(species) if species == "cattle"),
    );
    rules.buildings[def_index].methods[method].recipes[0].outputs_milli =
        BTreeMap::from([("beef".into(), 25_000)]);
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.level_records[0].paused = false;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 12;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.herd_grazing_sums.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from_signed(22, 31)];
    assert_eq!(pools.len(), 1);
    let mut prices = vec![0; rules.goods.len()];
    prices[animal] = 20;
    prices[beef] = 1;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    assert_eq!(result.output[beef], Fraction::integer(275));
    assert_eq!(result.debit, Fraction::integer(220));
    assert!(result.growth.negative);
    assert_eq!(result.growth.magnitude, Fraction::integer(20));
}

#[test]
fn joint_projection_milks_only_each_months_survivors() {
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
    let method = rules.buildings[def_index]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let recipes = &mut rules.buildings[def_index].methods[method].recipes;
    recipes.retain(
        |recipe| matches!(&recipe.input, RecipeInput::Milk(species) if species == "cattle"),
    );
    recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
    recipes[0].work_milli = 1000;
    recipes[0].season = None;
    let def = &rules.buildings[def_index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 12;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.herd_grazing_sums.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from(2)];
    let mut prices = vec![0; rules.goods.len()];
    prices[animal] = 20;
    prices[milk] = 1;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    let mut heads = 12;
    let mut carry = 0;
    let mut expected = 0_u128;
    for _ in 0..12 {
        let step = step(&Step {
            heads,
            room: 0,
            soft_limit: 0,
            births_pm_year: 0,
            deaths_pm_year: 80,
            grazing_pm: 0,
            birth_season_pm: 0,
            care: &ExactRatio::ONE,
            condition_pm: 1000,
            birth_carry: 0,
            death_carry: carry,
        })
        .unwrap();
        heads = step.heads;
        carry = step.death_carry;
        expected += u128::from(heads);
    }
    assert_eq!(result.output[milk], Fraction::integer(expected));
    assert!(result.growth.negative);
    assert_eq!(result.debit, Fraction::integer(0));
}

#[test]
fn joint_projection_applies_birth_season_before_that_months_milk() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 1000;
    rules.herd_species[cattle].deaths_pm_year = 0;
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let herd = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .unwrap();
    let milk_method = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.id == "milking")
        .unwrap();
    let recipes = &mut rules.buildings[farm_index].methods[milk_method].recipes;
    recipes.retain(|r| matches!(&r.input, RecipeInput::Milk(s) if s == "cattle"));
    recipes[0].outputs_milli = BTreeMap::from([("cow_milk".into(), 1000)]);
    recipes[0].work_milli = 1000;
    recipes[0].season = None;
    let def = &rules.buildings[farm_index];
    let building = &mut place.buildings[0];
    building.level_records = vec![
        level(0, u32::try_from(herd).unwrap(), Some("pasture"), 13),
        level(1, u32::try_from(milk_method).unwrap(), None, 13),
    ]
    .into();
    building.method_levels.fill(0);
    building.method_levels[herd] = 1;
    building.method_levels[milk_method] = 1;
    let (suitability, grazing) = derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    building.herds.fill(0);
    building.herds[cattle] = 10;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut prices = vec![0; rules.goods.len()];
    let milk = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    prices[milk] = 1;
    let result =
        joint_projection(&rules, building, def, &pools, &staff, 1000, 768, 1, &prices).unwrap();
    assert_eq!(result.output[milk], Fraction::integer(240));
}

#[test]
fn herd_growth_value_is_signed_and_scales_with_room() {
    let mut rules = shipped();
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .find(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let prices = vec![1000; rules.goods.len()];
    let healthy = Conditions::default();
    let value =
        monthly_herding_value(&rules, farm, &prices, method, Some("pasture"), &healthy).unwrap();
    assert!(!value.negative);
    assert_eq!(value.magnitude, Fraction::ratio(1225, 2));
    let cattle = rules
        .herd_species
        .iter_mut()
        .find(|species| species.animal == "cattle")
        .unwrap();
    cattle.births_pm_year = 20;
    cattle.deaths_pm_year = 80;
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .find(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let value =
        monthly_herding_value(&rules, farm, &prices, method, Some("pasture"), &healthy).unwrap();
    assert!(value.negative);
    assert_eq!(value.magnitude, Fraction::ratio(175, 2));
}

#[test]
fn joint_projection_accumulates_mature_loss_when_ramped_output_is_zero() {
    // A newly opened farm level (paydays = 0) has count = 1 on step 0, so count.saturating_sub(1) == 0
    // gives zero ramped output on step 0 while mature output is positive. With zero tools stock,
    // upkeep shortage is nonzero and lost_mature must still record the loss independently of ramped.
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    place.buildings[0].level_records[0].paydays = 0;
    let pools = level_job_pools(def, &working_method_levels(&place.buildings[0]).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let context = LookUpkeep {
        place: &place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare: &[],
        salting: None,
    };
    let projected = joint_projection_with_upkeep(
        &rules,
        &place.buildings[0],
        def,
        &pools,
        &staffed,
        1000,
        768,
        9,
        &place.prices_milli,
        Some(&context),
        None,
    )
    .unwrap();
    // Starting in September (oats harvest at step 0), paydays = 0 -> count = 1 -> ramped == 0
    // on the only harvest month while mature > 0. Under zero tools stock, lost_mature must be
    // nonzero while lost_ramped stays zero.
    assert!(!projected.lost_mature[oats].numerator.is_zero());
    assert!(projected.lost_ramped[oats].numerator.is_zero());
    assert_eq!(
        projected.lost_mature_by_level[0][oats],
        projected.lost_mature[oats]
    );
}

#[test]
fn ck886_a_thin_flock_is_worth_its_own_births_in_growth_profit_and_wages() {
    use ck_economy::herd_condition::{Condition, Conditions};
    let rules = shipped();
    let farm = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let at = |animal: &str| {
        let species = rules.herd_species.iter();
        species.clone().position(|species| species.animal == animal)
    };
    let sheep = at("sheep").unwrap();
    let herds = |method: &Method| method.herding.as_deref() == Some("sheep");
    let index = farm.methods.iter().position(herds).unwrap();
    let conditions = |points| {
        let mut conditions = Conditions::default();
        let condition = Condition {
            points,
            ..Default::default()
        };
        conditions.set(sheep, condition);
        conditions
    };
    // A thousand sheep gain 720, 120 and lose 80 a year. Those at half of full condition are worth three quarters of the price, and those at
    // a quarter five eighths (CK-881).
    let prices = vec![1000; rules.goods.len()];
    let value = |points| {
        let method = &farm.methods[index];
        let conditions = conditions(points);
        monthly_herding_value(&rules, farm, &prices, method, Some("pasture"), &conditions).unwrap()
    };
    let (healthy, thin, starved) = (value(1_000_000), value(500_000), value(250_000));
    assert!(!healthy.negative && !thin.negative && starved.negative);
    let times = |value: &SignedFraction, by| value.magnitude.mul(&Fraction::integer(by));
    assert_eq!(times(&thin, 8), healthy.magnitude);
    assert_eq!(times(&starved, 72), times(&healthy, 5));
    let quality = FarmlandQuality::uniform(rules.fertility_reference_pm);
    let earns = |points| {
        let mut place = place(&rules, 1);
        place.pops[0].kind = "peasant".into();
        place.prices_milli.fill(1000);
        let animal = good(&rules, "sheep");
        place.prices_milli[animal] = 1_000_000;
        let slot = add_building(&rules, &mut place, "farm", 1);
        let building = &mut place.buildings[slot];
        building.method_levels = vec![0; farm.methods.len()];
        building.method_levels[index] = 1;
        sync_levels(&rules, building);
        building.level_records[0].ground = Some("pasture".into());
        building.herds = vec![0; rules.herd_species.len()];
        building.herds[sheep] = 10;
        building.recipe_state.conditions = conditions(points);
        building.wage_offers.insert("peasant_labour".into(), 1000);
        let building = &place.buildings[slot];
        let profit = monthly_level_profit(
            &rules,
            &place.pops,
            &place.prices_milli,
            building,
            farm,
            &building.level_records[0],
            &[0],
            4,
            &quality,
            &place.waters,
        )
        .unwrap();
        commit_wage_offers(&rules, &mut place, None, 4, &quality).unwrap();
        (profit, place.buildings[slot].wage_offers["peasant_labour"])
    };
    let [healthy, thin, starved] = [1_000_000, 500_000, 250_000].map(earns);
    for (more, less) in [(&healthy, &thin), (&thin, &starved)] {
        assert_eq!(more.0.cmp(&less.0), Ordering::Greater);
    }
    assert!(
        healthy.1 > thin.1 && thin.1 >= starved.1,
        "{healthy:?} {thin:?}"
    );
}

#[test]
fn ck625_joint_forecast_late_upkeep_failure_preserves_source_and_retries() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let wood = good(&rules, "hardwood");
    place.buildings[0].stock[wood] = 1;
    set_pantry_age(
        &mut place.buildings[0],
        u32::try_from(wood).unwrap(),
        250_000,
    );
    let clean = place.buildings[0].clone();
    let mut source = clean.clone();
    source.monthly_make.insert(u32::MAX, 1);
    let before = source.clone();
    let pools = level_job_pools(def, &working_method_levels(&source).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|p| ExactRatio::from(p.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let run = |building: &BuildingState| {
        joint_projection_with_upkeep(
            &rules,
            building,
            def,
            &pools,
            &staffed,
            1000,
            768,
            1,
            &place.prices_milli,
            Some(&context),
            None,
        )
    };
    let error = run(&source)
        .err()
        .expect("invalid monthly make must fail inside upkeep");
    assert_eq!(
        error,
        missing_data("upkeep.forecast".into(), "invalid repair hold")
    );
    assert_eq!(source, before);
    source.monthly_make.remove(&u32::MAX).unwrap();
    assert_eq!(source, clean);
    let actual = run(&source).unwrap();
    let control = run(&clean).unwrap();
    assert_eq!(projection_digest(&actual), projection_digest(&control));
    assert_eq!(source, clean);
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-820 adds a good, soap.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(projection_digest(&actual), 17_906_340_682_843_726_412);
}

#[test]
fn look_month_output_follows_exact_projected_staffing() {
    let (mut rules, place) = fixture(100, "oats");
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    farm.methods[0].annual_output = BTreeMap::from([("oats".into(), 1000)]);
    farm.methods[0].resource = "none".into();
    farm.methods[0].suitability = "none".into();
    farm.methods[0].made_by.clear();
    rules
        .seasons
        .insert("grain".into(), vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let def = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let building = &place.buildings[0];
    let pools = level_job_pools(def, &working_method_levels(building).unwrap()).unwrap();
    let full = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let half = full
        .iter()
        .map(|amount| amount / BigInt::from(2))
        .collect::<Vec<_>>();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let evaluate = |staff| {
        look_month_output(
            &rules,
            &place,
            def,
            &building.level_records[0],
            &pools,
            staff,
            1000,
            1,
            &FarmlandQuality::uniform(1000),
            13,
        )
        .unwrap()
    };
    assert_eq!(evaluate(&full)[oats], Fraction::integer(1000));
    assert_eq!(evaluate(&half)[oats], Fraction::integer(500));
}
