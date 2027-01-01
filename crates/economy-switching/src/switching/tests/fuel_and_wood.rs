//! Demand limits and valuation of fuel and wood forecasts.

use super::*;

fn test_look(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building: usize,
    month: u8,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    let mut place = place.clone();
    for building in &mut place.buildings {
        if let Ok(def) = definition(rules, building) {
            test_offers(def, building);
        }
    }
    look(rules, &place, land, building, month, prices, jobs)
}

#[test]
fn stocked_population_orders_leave_nine_hundred_after_other_levels() {
    let quality = crate::FarmlandQuality::uniform(1000);
    let (mut rules, mut place) = fixture(3100, "oats");
    for building in &mut place.buildings {
        crate::tests::stock_fixture_upkeep(&rules, building);
    }
    crate::fixtures::without_byproducts(&mut rules);
    let oats = crate::tests::good_at(&rules, "oats");
    // Four thousand people require 4,000 of these test units per year at 2,400 kcal/day.
    rules.goods[oats].kcal = 876_000;
    rules
        .diet_profiles
        .insert("peasant".into(), BTreeMap::from([("oats".into(), 1000)]));
    place.pops[0].workers = 4000;
    place.pops[0].stock[oats] = 1_000_000;
    let want = wanted(&rules, &place, &BTreeMap::new(), 0, 0, 3, &quality).unwrap();
    assert_eq!(want.goods[oats], Fraction::integer(900));
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.herds.clear();
    farm.methods.truncate(4);
    farm.methods[0].annual_output = BTreeMap::from([("oats".into(), 900)]);
    rules.invalidate_derived_caches();
    place.buildings[0].method_levels.truncate(4);
    place.buildings[0].production_carries.truncate(4);
    place.buildings[0].method_suitability.truncate(4);
    place.buildings[0].herds.clear();
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
        fertile_cells: 20,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 1,
        ..Default::default()
    };
    // This fixture values only the oats job; other goods have no value in the comparison.
    let mut prices = vec![0; rules.goods.len()];
    prices[oats] = 1;
    let result = test_look(&rules, &place, &land, 0, 3, &prices, &BTreeMap::new()).unwrap();
    let sea = result.moves.iter().find(|m| m.method == 1).unwrap();
    assert_eq!(sea.staying, Fraction::integer(900));
    let mut made = vec![Fraction::integer(0); rules.goods.len()];
    made[oats] = Fraction::integer(900);
    assert_eq!(value(&rules, &made, &want, &prices), Fraction::integer(900));
    assert_eq!(
        crate::daily_market_orders(&rules, &place)
            .unwrap()
            .buy_units[oats],
        0
    );
}

#[test]
fn other_wood_fills_the_job_before_heat_and_unwanted_turf_is_worth_nothing() {
    let quality = crate::FarmlandQuality::uniform(1000);
    let (mut rules, mut place) = fixture(1, "hardwood");
    for building in &mut place.buildings {
        crate::tests::stock_fixture_upkeep(&rules, building);
    }
    crate::fixtures::without_byproducts(&mut rules);
    // The other method's hardwood is plain wood here, a by-product: a method whose annual output makes hardwood, a tools good, is
    // forestry (CK-498) and meets its own tools first, which is the subject of its own witnesses.
    {
        let other = rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "other")
            .unwrap();
        other.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 0)]);
        other.methods[0].score_share_pm = BTreeMap::new();
        other.methods[0].byproducts = BTreeMap::from([("hardwood".to_owned(), 1)]);
    }
    place.pops[0].workers = 200;
    rules
        .pop_types
        .iter_mut()
        .find(|p| p.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1000;
    let jobs = BTreeMap::from([("hardwood".into(), 1)]);
    let want = wanted(&rules, &place, &jobs, 0, 0, 3, &quality).unwrap();
    let wood = crate::tests::good_at(&rules, "hardwood");
    assert_eq!(want.jobs[wood], Fraction::integer(0));
    assert_eq!(want.heat, Fraction::integer(73_000));
    let peat = crate::tests::good_at(&rules, "peat");
    let mut offered = vec![Fraction::integer(0); rules.goods.len()];
    offered[peat] = Fraction::integer(1);
    assert_eq!(
        value(&rules, &offered, &want, &vec![1; rules.goods.len()]),
        Fraction::integer(1)
    );
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "other")
        .unwrap()
        .methods[0]
        .byproducts
        .insert("hardwood".into(), 73_000);
    rules.invalidate_derived_caches();
    let one_heat = wanted(&rules, &place, &jobs, 0, 0, 3, &quality).unwrap();
    assert_eq!(one_heat.heat, Fraction::integer(1));
    assert_eq!(
        value(&rules, &offered, &one_heat, &vec![1; rules.goods.len()]),
        Fraction::integer(1)
    );
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "other")
        .unwrap()
        .methods[0]
        .byproducts
        .insert("hardwood".into(), 67_001);
    rules.invalidate_derived_caches();
    let six_thousand = wanted(&rules, &place, &jobs, 0, 0, 3, &quality).unwrap();
    assert_eq!(six_thousand.heat, Fraction::integer(6000));
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "other")
        .unwrap()
        .methods[0]
        .byproducts
        .insert("hardwood".into(), 73_001);
    rules.invalidate_derived_caches();
    let want = wanted(&rules, &place, &jobs, 0, 0, 3, &quality).unwrap();
    assert_eq!(want.heat, Fraction::integer(0));
    assert_eq!(
        value(&rules, &offered, &want, &vec![999; rules.goods.len()]),
        Fraction::integer(0)
    );
    // With no heat demand and no other wood, the job still values its load.
    place.pops[0].workers = 0;
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "other")
        .unwrap()
        .methods[0]
        .byproducts
        .insert("hardwood".into(), 0);
    rules.invalidate_derived_caches();
    let only_job = wanted(&rules, &place, &jobs, 0, 0, 3, &quality).unwrap();
    assert_eq!(only_job.heat, Fraction::integer(0));
    assert_eq!(only_job.jobs[wood], Fraction::integer(1));
    let mut wood_output = vec![Fraction::integer(0); rules.goods.len()];
    wood_output[wood] = Fraction::integer(1);
    assert_eq!(
        value(&rules, &wood_output, &only_job, &vec![1; rules.goods.len()]),
        Fraction::integer(1)
    );
}

#[test]
fn two_paydays_are_added_before_the_demand_cap() {
    let quality = crate::FarmlandQuality::uniform(1000);
    let (mut rules, place) = fixture(16, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![500, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let building = &place.buildings[1];
    let def = definition(&rules, building).unwrap();
    let record = &building.level_records[0];
    let quantities = output(
        &rules,
        &place,
        building,
        def,
        &def.methods[0],
        record.ground.as_deref(),
        13,
        12,
        &quality,
        true,
        None,
        None,
    )
    .unwrap();
    let oats = crate::tests::good_at(&rules, "oats");
    assert_eq!(quantities[oats], Fraction::integer(16));
    let mut want = Wanted {
        goods: vec![Fraction::integer(0); rules.goods.len()],
        jobs: vec![Fraction::integer(0); rules.goods.len()],
        heat: Fraction::integer(0),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: FreshWants::default(),
    };
    want.goods[oats] = Fraction::integer(10);
    assert_eq!(
        value(&rules, &quantities, &want, &vec![1; rules.goods.len()]),
        Fraction::integer(10)
    );
}

#[test]
fn zero_quantity_value_matches_the_full_calculation_for_fuel_and_goods() {
    fn plain(rules: &Rules, quantities: &[Fraction], want: &Wanted, prices: &[u64]) -> Fraction {
        let mut total = Fraction::integer(0);
        let mut heat = want.heat.clone();
        for (i, good) in rules.goods.iter().enumerate() {
            let fuel = good.category_supplied("fuel", 1);
            let count = if fuel > 0 {
                let job = quantities[i].min(&want.jobs[i]);
                let rest = quantities[i].saturating_sub(&job);
                let supply = Fraction::ratio(fuel, 1000);
                let for_heat = rest.min(&heat.div(&supply));
                heat = heat.saturating_sub(&for_heat.mul(&supply));
                job.add(&for_heat)
            } else {
                quantities[i].min(&want.goods[i])
            };
            total = total.add(&count.mul(&Fraction::integer(u128::from(prices[i]))));
        }
        total
    }
    let mut rules = crate::tests::tiny_rules();
    rules.goods.truncate(1);
    let mut fuel = rules.goods[0].clone();
    fuel.tags = vec!["fuel".into()];
    fuel.supplies = BTreeMap::from([("fuel".into(), 700)]);
    rules.goods.push(fuel.clone());
    fuel.supplies.insert("fuel".into(), 400);
    rules.goods.push(fuel);
    let want = Wanted {
        goods: vec![Fraction::ratio(5, 3); 3],
        jobs: vec![Fraction::ratio(2, 3); 3],
        heat: Fraction::ratio(7, 5),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: FreshWants::default(),
    };
    let choices = [
        Fraction::integer(0),
        Fraction::ratio(1, 2),
        Fraction::integer(3),
    ];
    for a in &choices {
        for b in &choices {
            for c in &choices {
                let quantities = [a.clone(), b.clone(), c.clone()];
                assert_eq!(
                    value(&rules, &quantities, &want, &[3, 5, 7]),
                    plain(&rules, &quantities, &want, &[3, 5, 7])
                );
            }
        }
    }
}

#[test]
fn fuel_fills_its_job_before_the_remaining_heat() {
    let mut rules = crate::tests::tiny_rules();
    rules.goods[0].id = "peat".into();
    rules.goods[0].tags = vec!["fuel".into()];
    rules.goods[0].supplies = BTreeMap::from([("fuel".into(), 700)]);
    let want = Wanted {
        goods: vec![Fraction::integer(0)],
        jobs: vec![Fraction::integer(1)],
        heat: Fraction::ratio(7, 10),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: FreshWants::default(),
    };
    assert_eq!(
        value(&rules, &[Fraction::integer(1)], &want, &[100]),
        Fraction::integer(100)
    );
    assert_eq!(
        value(&rules, &[Fraction::integer(2)], &want, &[100]),
        Fraction::integer(200)
    );
    assert_eq!(
        value(&rules, &[Fraction::integer(3)], &want, &[100]),
        Fraction::integer(200)
    );
    rules.goods[0].supplies.clear();
    let default_heat = Wanted {
        goods: vec![Fraction::integer(0)],
        jobs: vec![Fraction::integer(1)],
        heat: Fraction::integer(1),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: FreshWants::default(),
    };
    assert_eq!(
        value(&rules, &[Fraction::integer(2)], &default_heat, &[100]),
        Fraction::integer(200)
    );
}

#[test]
fn ck729_a_fuel_ordered_as_light_counts_once_beside_the_job_that_needs_it() {
    let quality = crate::FarmlandQuality::uniform(1000);
    let (mut rules, mut place) = fixture(1, "hardwood");
    let shipped = crate::fixtures::shipped();
    rules.comfort_profiles = shipped.comfort_profiles;
    rules.pop_types = shipped.pop_types;
    place.pops[0].kind = "clergy".into();
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    let jobs = BTreeMap::from([("tallow".to_owned(), 7)]);
    let tallow = crate::tests::good_at(&rules, "tallow");
    let base = wanted_base(
        &rules,
        &place,
        &jobs,
        3,
        &quality,
        1,
        &place.prices_milli,
        None,
    )
    .unwrap();
    let mut own = vec![Fraction::integer(0); rules.goods.len()];
    own[tallow] = base.produced[tallow].clone();
    let want = wanted_without(&rules, &base, 0, &own);
    // A hundred monks order 292 pounds for a year's share of light, and the job needs seven.
    assert_eq!(want.jobs[tallow], Fraction::integer(292 + 7));
    assert_eq!(want.goods[tallow], Fraction::integer(0));
}
