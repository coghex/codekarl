//! Lumber camp opening, forest claims, ownership and authored levels.

use super::*;

/// The camp is one universal building with the moved woodcutting method, and no farm cuts wood any more.
#[test]
fn the_lumber_camp_is_the_moved_woodcutting_and_no_farm_offers_it() {
    let rules = shipped();
    let camp = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    assert_eq!(camp.methods.len(), 1);
    let method = &camp.methods[0];
    assert_eq!(
        (
            method.id.as_str(),
            method.size_units,
            method.resource.as_str()
        ),
        ("woodcutting", 5, "forest")
    );
    assert_eq!(method.cells_per_level, Some(4));
    assert_eq!(
        (method.suitability.as_str(), method.serves.as_str()),
        ("hardwood", "fuel")
    );
    assert_eq!(
        method.annual_output,
        BTreeMap::from([("hardwood".to_owned(), 12_000)])
    );
    assert_eq!(
        method.byproducts,
        BTreeMap::from([("brushwood".to_owned(), 3000)])
    );
    assert_eq!(method.jobs.len(), 1);
    let job = &method.jobs[0];
    assert_eq!((job.id.as_str(), job.places), ("fellers", 10));
    assert_eq!(job.pop_types, ["labourer", "clergy"]);
    assert_eq!(job.wage_weight_pm, 1000);
    assert!(!job.manager);
    // CK-456: men only by target, women at most a tenth.
    let shares = |value: &Option<SexShares>| value.as_ref().map(|s| (s.women, s.men));
    assert_eq!(shares(&job.sex_target), Some((0, 1000)));
    assert_eq!(shares(&job.sex_max), Some((100, 1000)));
    // No footprint, housing or herds beyond its land claim.
    assert_eq!(rules.footprint_m2_per_unit["lumber_camp"], 0);
    assert_eq!(rules.housing_milli_per_unit["lumber_camp"], 0);
    assert!(camp.herds.is_empty() && camp.land_per_level == 0);
    // No farm, and no other building, offers a forest method or `wood_focus`.
    for building in rules.buildings.iter().filter(|b| b.id != "lumber_camp") {
        for method in &building.methods {
            assert_ne!(method.id, "wood_focus", "{}", building.id);
            assert!(
                method.resource != "forest" || method.serves != "fuel",
                "{}.{} cuts wood",
                building.id,
                method.id
            );
        }
    }
}

/// A camp level claims four cells of the place's forest from the shared budget, and a level that does not fit refuses the load naming
/// the place and the camp.
#[test]
fn a_camp_level_claims_four_forest_cells_and_a_camp_that_does_not_fit_refuses() {
    let rules = shipped();
    let mut land = forest(8);
    let mut budget = land_claims::LandBudget::new(&land);
    let mut demand = StartDemand::fixture(&rules, 0, 100_000_000);
    let placed = place(&rules, &mut land, 2, &mut demand, Some(&mut budget)).unwrap();
    assert_eq!(placed.method_levels, [2]);
    assert_eq!(placed.level_records.len(), 2);
    assert!(
        placed
            .level_records
            .iter()
            .all(|record| record.ground.as_deref() == Some("forest"))
    );
    // The eight cells are gone: a third level does not fit.
    let refused = place(&rules, &mut land, 1, &mut demand, Some(&mut budget))
        .err()
        .expect("a third level does not fit");
    assert_eq!(refused.entry, "places.fort.lumber_camps.0");
    // A camp of three levels on eight cells refuses at once.
    let mut land = forest(8);
    let mut budget = land_claims::LandBudget::new(&land);
    let refused = place(&rules, &mut land, 3, &mut demand, Some(&mut budget))
        .err()
        .expect("three levels do not fit");
    assert!(refused.problem.contains("forest"), "{refused}");
}

/// A camp level is credited to the fuel need by the function that credits any picked level, so exactly what the farm's woodcutting level
/// was credited before the move: the terrain-adjusted estimate of its annual output, 12,000 loads of hardwood at 1,000, 12,000,000 fuel
/// units. The brushwood it makes is no part of the credit, as no method's by-product ever was.
#[test]
fn a_camp_level_is_credited_exactly_what_a_picked_wood_level_was() {
    let mut rules = shipped();
    tests::with_farm_wood(&mut rules);
    let mut land = forest(4);
    let mut demand = StartDemand::fixture(&rules, 0, 100_000_000);
    place(&rules, &mut land, 1, &mut demand, None).unwrap();
    assert_eq!(demand.provided_need().1, 12_000_000);
    let (wood, brush) = (
        rules.goods.iter().position(|g| g.id == "hardwood").unwrap(),
        rules
            .goods
            .iter()
            .position(|g| g.id == "brushwood")
            .unwrap(),
    );
    assert_eq!(demand.provided_goods()[wood], 12_000);
    assert_eq!(demand.provided_goods()[brush], 0);
    // The farm's old wood method, picked by the opening's candidate function on the same forest, is credited the same.
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let index = farm
        .methods
        .iter()
        .position(|m| m.id == "woodcutting")
        .unwrap();
    let picked = level_candidates(
        &rules,
        farm,
        &forest(4),
        0,
        &FarmlandQuality::uniform(1000),
        &vec![0; farm.methods.len()],
        None,
        5,
        &[],
        None,
        (768, 10),
        None,
    )
    .unwrap()
    .into_iter()
    .find(|candidate| candidate.index == index)
    .unwrap();
    let mut old = StartDemand::fixture(&rules, 0, 100_000_000);
    old.provide(&rules, &picked.output);
    assert_eq!(old.provided_need(), demand.provided_need());
    assert_eq!(old.provided_goods(), demand.provided_goods());
}

/// The camp is counted before any turf pick (CK-498): a place whose fuel need its camp's hardwood meets opens no turf, and the same
/// place without the camp opens turf for the need. The food need is set so that the farm's 26 levels of food picks provide 95% of it:
/// food picks stay available to the last level (the target is never raised) and food is the less covered need until fuel falls below it.
#[test]
fn a_fuel_need_the_camp_meets_opens_no_turf_and_without_the_camp_it_does() {
    let rules = shipped();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = farm
        .methods
        .iter()
        .position(|m| m.id == "turf_cutting")
        .unwrap();
    let land = || LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".to_owned(), 52),
            ("forest".to_owned(), 4),
            ("bog".to_owned(), 8),
        ]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 52_000)]),
        ..LandCounts::default()
    };
    let provided_food = {
        let mut trial = StartDemand::fixture(&rules, 1_000_000_000_000_000, 0);
        assign_building_levels(
            &rules,
            farm,
            26,
            &mut land(),
            &mut 0,
            &mut trial,
            &FarmlandQuality::uniform(550),
        )
        .unwrap();
        trial.provided_need().0
    };
    let food_need = provided_food * 100 / 95;
    let turf_levels = |camp: bool| {
        let mut land = land();
        let mut demand = StartDemand::fixture(&rules, food_need, 12_000_000);
        if camp {
            place(&rules, &mut land, 1, &mut demand, None).unwrap();
        }
        let result = assign_building_levels(
            &rules,
            farm,
            26,
            &mut land,
            &mut 0,
            &mut demand,
            &FarmlandQuality::uniform(550),
        )
        .unwrap();
        result.method_levels[turf]
    };
    assert_eq!(turf_levels(true), 0, "the camp meets the need");
    assert!(
        turf_levels(false) > 0,
        "without it the need is unmet and turf opens"
    );
}

/// The fuel boundary (CK-498 spec r7 section 4): one camp level credits 12,000,000 fuel units. A need of exactly that opens no turf; a
/// need just above it, with a food pick available at the first target (the orders are open, so the accepted raise never happens),
/// opens exactly one turf level at that target and the target is not raised.
#[test]
fn a_fuel_need_just_above_the_camps_credit_opens_exactly_one_turf_level_at_the_first_target() {
    let rules = shipped();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = farm
        .methods
        .iter()
        .position(|m| m.id == "turf_cutting")
        .unwrap();
    let run = |fuel: u128| {
        let mut land = LandCounts {
            land_cells: BTreeMap::from([
                ("pasture".to_owned(), 52),
                ("forest".to_owned(), 4),
                ("bog".to_owned(), 8),
            ]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 52_000)]),
            ..LandCounts::default()
        };
        // No food need: food is never the unmet need, so only fuel can be, and the open orders keep a food pick available.
        let mut demand = StartDemand::fixture_ordering(&rules, 0, fuel, 1_000_000_000_000_000);
        place(&rules, &mut land, 1, &mut demand, None).unwrap();
        assert_eq!(demand.provided_need().1, 12_000_000);
        let result = assign_building_levels(
            &rules,
            farm,
            26,
            &mut land,
            &mut 0,
            &mut demand,
            &FarmlandQuality::uniform(550),
        )
        .unwrap();
        (result.method_levels[turf], demand.target_need().1)
    };
    assert_eq!(run(12_000_000), (0, 12_000_000), "met exactly: no turf");
    assert_eq!(
        run(12_000_001),
        (1, 12_000_001),
        "just above: one turf level, and the target was not raised"
    );
}

/// A camp is placed before the place's farm and its forest is its own: the opening refuses a camp the owned forest cannot hold, naming
/// it, and with the room the camp stands beside the farm with the owner type it was placed with.
#[test]
fn the_opening_places_the_camp_first_and_refuses_one_that_does_not_fit() {
    let rules = shipped();
    let mut land = pasture(40, 500);
    land.land_cells.insert("forest".to_owned(), 4);
    let mut data = start_data(None, 0, 0, 6);
    data.places.get_mut("fort").unwrap().lumber_camps = vec![camp_row(1, "peasant")];
    let (state, _) = start(&rules, &data, land.clone()).unwrap();
    let place = &state.places[0];
    let camp = place
        .buildings
        .iter()
        .find(|building| building.kind == "lumber_camp")
        .expect("the camp stands");
    assert_eq!((camp.levels, camp.units), (1, 5));
    assert_eq!(camp.owner_type.as_deref(), Some("peasant"));
    assert_eq!(camp.method_levels, [1]);
    // The farm keeps its own levels beside it.
    assert!(
        place
            .buildings
            .iter()
            .any(|building| building.kind == "farm")
    );
    // Two levels on four cells do not fit: the load is refused, naming the place and the camp.
    data.places.get_mut("fort").unwrap().lumber_camps = vec![camp_row(2, "peasant")];
    let refused = start(&rules, &data, land).unwrap_err();
    assert_eq!(refused.entry, "places.fort.lumber_camps.0");
}

/// With no herding or recipe method in the rules the place still has one forest budget: two camps of different owner types cannot
/// occupy the same four cells, and the refusal names the second camp.
#[test]
fn two_camps_never_share_forest_cells_even_when_no_method_herds() {
    let mut rules = shipped();
    // A building whose methods all herd or follow a recipe takes a plain copy of the lumber camp's woodcutting in their place: the
    // rules still validate, and no method herds or follows a recipe.
    let plain = rules
        .buildings
        .iter()
        .find(|building| building.id == "lumber_camp")
        .unwrap()
        .methods[0]
        .clone();
    for building in &mut rules.buildings {
        let had_methods = !building.methods.is_empty();
        building
            .methods
            .retain(|method| method.herding.is_none() && method.recipes.is_empty());
        if had_methods && building.methods.is_empty() {
            building.methods = vec![plain.clone()];
            rules.housing_per_level.remove(&building.id);
            rules.footprint_m2.remove(&building.id);
            rules.housing_milli_per_unit.insert(building.id.clone(), 0);
            rules.footprint_m2_per_unit.insert(building.id.clone(), 1);
        }
    }
    assert!(
        !rules
            .buildings
            .iter()
            .flat_map(|building| &building.methods)
            .any(|method| method.herding.is_some() || !method.recipes.is_empty())
    );
    let mut land = pasture(40, 500);
    land.land_cells.insert("forest".to_owned(), 4);
    let mut data = start_data(None, 0, 0, 6);
    data.places.get_mut("fort").unwrap().lumber_camps = vec![camp_row(1, "peasant")];
    let (state, _) = start(&rules, &data, land.clone()).unwrap();
    assert_eq!(
        state.places[0]
            .buildings
            .iter()
            .filter(|building| building.kind == "lumber_camp")
            .count(),
        1
    );
    // A second camp of another owner type finds the four cells claimed.
    data.places.get_mut("fort").unwrap().lumber_camps =
        vec![camp_row(1, "peasant"), camp_row(1, "religious")];
    let refused = start(&rules, &data, land.clone()).unwrap_err();
    assert_eq!(refused.entry, "places.fort.lumber_camps.1");
    // With eight cells both stand.
    land.land_cells.insert("forest".to_owned(), 8);
    let (state, _) = start(&rules, &data, land).unwrap();
    assert_eq!(
        state.places[0]
            .buildings
            .iter()
            .filter(|building| building.kind == "lumber_camp")
            .count(),
        2
    );
}

/// A camp's owners are the place's pops of its owner type; with none left its fellers' pop inherits it, and with none employed either
/// it is abandoned and keeps hiring.
#[test]
fn a_camps_owners_are_its_owner_types_pops_and_it_passes_to_its_fellers_or_is_abandoned() {
    let rules = shipped();
    let mut state = tests::shipped_production_fixture(&rules);
    let mut land = forest(4);
    let assignment = place(
        &rules,
        &mut land,
        1,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        None,
    )
    .unwrap();
    // The fixture's pops: 0 peasant, 1 clergy, 2 labourer.
    assert_eq!(
        state.places[0]
            .pops
            .iter()
            .map(|pop| pop.kind.as_str())
            .collect::<Vec<_>>(),
        ["peasant", "clergy", "labourer"]
    );
    let camp = camp_building(&rules, 3, assignment, "religious").unwrap();
    state.places[0].buildings.push(camp);
    for pop in &mut state.places[0].pops {
        pop.employment.push(Employment::default());
    }
    let index = state.places[0].buildings.len() - 1;
    // A religious camp is its clergy pop's, though its fellers are hired from the labourers.
    let place = &mut state.places[0];
    assign_job(place, index, 2, "fellers", 8).unwrap();
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [0, 1000, 0]);
    // The fellers' wages are paid by the owners (the monks) in full: no feller is an owner.
    let definition = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    let job = &definition.methods[0].jobs[0];
    assert_eq!(
        wage_offers::paid_share(&place.pops, &place.buildings[index], job, &[0, 1000, 0]),
        switching_fraction(1, 1)
    );
    // The clergy pop is gone: the pop with the most fellers employed there inherits.
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [0, 0, 1000]);
    assert_eq!(place.buildings[index].heir, Some(2));
    // Nobody employed either: the camp is abandoned and keeps its stock; its first hire clears it.
    let place = &mut state.places[0];
    place.buildings[index].heir = None;
    place.buildings[index].employment[2] = Employment::default();
    place.pops[2].employment[index] = Employment::default();
    place.pops[2].workers = place.pops[2].workers.min(5);
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [0, 0, 0]);
    assert!(place.buildings[index].abandoned);
    // The first hire is of a peasant: with no live owner-type pop the hired pop is the heir.
    assign_job(place, index, 0, "fellers", 3).unwrap();
    assert!(!place.buildings[index].abandoned);
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [1000, 0, 0]);
    assert_eq!(place.buildings[index].heir, Some(0));
}

fn switching_fraction(numerator: u128, denominator: u128) -> fractions::Fraction {
    fractions::Fraction::ratio(numerator, denominator)
}

/// A peasant camp's own fellers cost its owners no wages: the owners' pop works it.
#[test]
fn a_peasant_camps_own_fellers_cost_its_owners_no_wages() {
    let rules = shipped();
    let mut state = tests::shipped_production_fixture(&rules);
    let mut land = forest(4);
    let assignment = place(
        &rules,
        &mut land,
        1,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        None,
    )
    .unwrap();
    let camp = camp_building(&rules, 3, assignment, "peasant").unwrap();
    state.places[0].buildings.push(camp);
    for pop in &mut state.places[0].pops {
        pop.employment.push(Employment::default());
    }
    let index = state.places[0].buildings.len() - 1;
    let place = &mut state.places[0];
    assign_job(place, index, 0, "fellers", 10).unwrap();
    let owners = resolve_owner_shares(place, index).unwrap();
    assert_eq!(owners, [1000, 0, 0]);
    let definition = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    let job = &definition.methods[0].jobs[0];
    assert_eq!(
        wage_offers::paid_share(&place.pops, &place.buildings[index], job, &owners),
        switching_fraction(0, 1)
    );
}

/// The fellers' work risk and activity (CK-457, CK-458): the shipped rules carry a `woodcutting`/`fellers` row of 2 and 4 per thousand
/// for men and 1 and 2 for women, no `wood_focus` row, and the job has activity 4.
#[test]
fn the_fellers_have_the_wood_work_risk_row_and_heavy_activity() {
    let rules = shipped();
    let camp = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    assert_eq!(camp.methods[0].jobs[0].activity, 4);
    assert!(
        rules
            .causes
            .work_risk
            .iter()
            .all(|row| row.method != "wood_focus")
    );
    let row = rules
        .causes
        .work_risk
        .iter()
        .find(|row| row.method == "woodcutting" && row.job == "fellers")
        .expect("the fellers' row");
    assert_eq!(row.death_ppm_year, [2000, 1000]);
    assert_eq!(row.injury_ppm_year, [4000, 2000]);
    for (sex, death, injury) in [
        (population::Sex::Man, 2000, 4000),
        (population::Sex::Woman, 1000, 2000),
    ] {
        assert_eq!(
            rules.causes.work_rate(camp, &[1], "fellers", sex).unwrap(),
            (
                ck_sim::exact_ratio::ExactRatio::from(death),
                ck_sim::exact_ratio::ExactRatio::from(injury)
            )
        );
    }
}

/// The farm is written in units (CK-498 section 3.3): a place whose baseline farm placed one wood level and two sea fishing levels, nine
/// units, is written `farm_units = 4`: the new opening's farm occupies at most four units on ground that would take a crop, so no
/// five-unit level; a place without `farm_units` reads its farm levels times five as before.
#[test]
fn a_farm_written_in_units_holds_a_remainder_below_a_level_exactly() {
    let rules = shipped();
    let mut land = pasture(40, 800);
    land.sea = 4;
    let mut data = start_data(None, 0, 0, 6);
    let farm_units = |data: &ScenarioEconomy, land: &LandCounts| {
        let (state, _) = start(&rules, data, land.clone()).unwrap();
        state.places[0]
            .buildings
            .iter()
            .filter(|building| building.kind == "farm")
            .map(|building| (building.units, building.method_levels.clone()))
            .next()
            .unwrap_or((0, Vec::new()))
    };
    // Without `farm_units` the six levels are thirty units.
    let (levels_units, _) = farm_units(&data, &land);
    assert!(levels_units > 4, "{levels_units}");
    // With four units: no level of five, and at most the four units.
    data.places.get_mut("fort").unwrap().farm_units = Some(4);
    let (units, methods) = farm_units(&data, &land);
    assert!(units <= 4, "{units}");
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    for (method, levels) in farm.methods.iter().zip(&methods) {
        assert!(
            method.size_units < 5 || *levels == 0,
            "{} placed",
            method.id
        );
    }
    // Zero units place no farm at all.
    data.places.get_mut("fort").unwrap().farm_units = Some(0);
    assert_eq!(farm_units(&data, &land).0, 0);
}

/// A place with no `farm_units` reads its farm levels times five with the accepted checked conversion (CK-498 spec r7 section 3.3): a
/// level count whose units overflow is refused, not clamped to the largest count; an explicit `farm_units` is read directly.
#[test]
fn a_levels_count_whose_units_overflow_is_refused_and_farm_units_is_read_directly() {
    let rules = shipped();
    let land = pasture(40, 800);
    let data = start_data(None, 0, 0, 858_993_460);
    let refused = start(&rules, &data, land.clone()).unwrap_err();
    assert_eq!(
        (refused.entry.as_str(), refused.problem.as_str()),
        ("projection", "capacity overflow")
    );
    // The same levels with the units written place the farm in those units.
    let mut written = start_data(None, 0, 0, 858_993_460);
    written.places.get_mut("fort").unwrap().farm_units = Some(4);
    start(&rules, &written, land).unwrap();
}
