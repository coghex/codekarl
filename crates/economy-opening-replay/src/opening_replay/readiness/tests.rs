use super::*;
use crate::{
    Employment, PhysicalByproduct, ProductionRatio, RecipeInput,
    fixtures::sync_levels,
    fixtures::{account, add_building, own, storehouse},
    fixtures::{good, place, shipped, world},
    opening_replay::{OPENING_STOCKS_RULE_VERSION, StageAPlace},
};
use ck_sim::Canonical;

fn oat_recipe() -> crate::Recipe {
    crate::Recipe {
        input: RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        work_milli: 1000,
        outputs_milli: std::collections::BTreeMap::from([("barley".into(), 1000)]),
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        season: None,
    }
}

fn handoff(rules: &Rules, state: &EconomyState) -> StageAHandoff {
    StageAHandoff {
        rule_version: OPENING_STOCKS_RULE_VERSION,
        places: state
            .places
            .iter()
            .map(|place| StageAPlace {
                place_id: place.id.clone(),
                gross_produced: vec![0; rules.goods.len()],
                export_surplus: vec![0; rules.goods.len()],
            })
            .collect(),
        staffing: Vec::new(),
        herds: Vec::new(),
    }
}

#[test]
fn handoff_canonical_and_layout_validation() {
    let rules = shipped();
    let mut a = place(&rules, 1);
    a.id = "a".into();
    let mut b = a.clone();
    b.id = "b".into();
    let state = world(vec![a, b]);
    let mut valid = handoff(&rules, &state);
    valid.places[1].gross_produced[good(&rules, "oats")] = 555;
    valid.staffing = vec!["b: monastery/herders 1 of 2 places filled".into()];
    let bytes = valid.to_bytes().unwrap();
    assert_eq!(valid.to_bytes().unwrap(), bytes);
    assert_eq!(StageAHandoff::from_bytes(&bytes).unwrap(), valid);
    assert!(StageAHandoff::from_bytes(&bytes[..bytes.len() - 1]).is_err());
    let mut extra = bytes;
    extra.push(0);
    assert!(StageAHandoff::from_bytes(&extra).is_err());
    valid.validate_for_state(&rules, &state).unwrap();
    let mut bad = valid.clone();
    bad.rule_version += 1;
    assert!(bad.validate_for_state(&rules, &state).is_err());
    let mut bad = valid.clone();
    bad.places.pop();
    assert!(bad.validate_for_state(&rules, &state).is_err());
    let mut bad = valid.clone();
    bad.places.swap(0, 1);
    assert!(bad.validate_for_state(&rules, &state).is_err());
    valid.places[1].export_surplus.pop();
    assert!(valid.validate_for_state(&rules, &state).is_err());
}

fn staffed_building(rules: &Rules, local: &mut PlaceState, kind: &str, method: &str) -> usize {
    let index = add_building(rules, local, kind, 1);
    let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
    let mi = def.methods.iter().position(|m| m.id == method).unwrap();
    let building = &mut local.buildings[index];
    building.method_levels[mi] = 1;
    sync_levels(rules, building);
    let jobs = def.methods[mi]
        .jobs
        .iter()
        .map(|job| (job.id.clone(), u64::from(job.places)))
        .collect::<std::collections::BTreeMap<_, _>>();
    building.employment[0] = Employment {
        workers: jobs.values().sum(),
        jobs,
        ..Employment::default()
    };
    local.pops[0].employment[index] = building.employment[0].clone();
    index
}

#[test]
fn fuel_reports_capability_gross_and_physical_holdings() {
    let rules = shipped();
    let hardwood = good(&rules, "hardwood");
    let base = place(&rules, 1);
    let mut working = base.clone();
    let camp = staffed_building(&rules, &mut working, "lumber_camp", "woodcutting");
    let mut unstaffed = working.clone();
    unstaffed.buildings[camp].employment[0] = Employment::default();
    unstaffed.pops[0].employment[camp] = Employment::default();
    let mut paused = working.clone();
    paused.buildings[camp].level_records[0].paused = true;
    let mut kept = working.clone();
    kept.buildings[camp].stock[hardwood] = 5;
    let mut held = working.clone();
    held.pops[0].stock[hardwood] = 1;
    let mut state = world(vec![
        base,
        unstaffed,
        paused,
        working.clone(),
        kept,
        working,
        held,
    ]);
    for (i, local) in state.places.iter_mut().enumerate() {
        local.id = i.to_string();
    }
    let mut ledger = handoff(&rules, &state);
    ledger.places[4].gross_produced[hardwood] = 5;
    ledger.places[5].gross_produced[hardwood] = 5;
    let before = (state.clone(), ledger.clone());
    let report = readiness_report(&rules, &state, &ledger).unwrap();
    assert_eq!(
        report.fuel.iter().map(|row| row.cause).collect::<Vec<_>>(),
        [
            FuelCause::CannotMake,
            FuelCause::CannotMake,
            FuelCause::CannotMake,
            FuelCause::MadeNone,
            FuelCause::MadeSome,
            FuelCause::MadeSome
        ]
    );
    let outside = |i: usize| {
        report.fuel[i]
            .outside_pops
            .iter()
            .find(|(id, _)| id == "hardwood")
            .unwrap()
            .1
    };
    assert_eq!(outside(4), 5);
    assert_eq!(outside(5), 0);
    let row = report
        .production
        .iter()
        .find(|row| row.good == "hardwood")
        .unwrap();
    assert_eq!((row.able, row.made), (4, 2));
    let absent = report
        .production
        .iter()
        .find(|row| row.good == "wine")
        .unwrap();
    assert_eq!((absent.able, absent.made), (0, 0));
    let alone = world(vec![state.places[3].clone()]);
    let single = readiness_report(&rules, &alone, &handoff(&rules, &alone)).unwrap();
    let making_none = single
        .production
        .iter()
        .find(|row| row.good == "hardwood")
        .unwrap();
    assert_eq!((making_none.able, making_none.made), (1, 0));

    assert_eq!((state, ledger), before);
}

#[test]
fn food_counts_only_the_pops_accessible_stocks() {
    let rules = shipped();
    let oats = good(&rules, "oats");
    let base = place(&rules, 2);
    let mut state = world(vec![base.clone()]);
    let report =
        |state: &EconomyState| readiness_report(&rules, state, &handoff(&rules, state)).unwrap();
    let zero = |state: &EconomyState| {
        report(state)
            .food
            .into_iter()
            .find(|row| row.kind == "peasant")
            .unwrap()
            .zero_food
            .len()
    };
    assert_eq!(zero(&state), 1);
    let farm = staffed_building(&rules, &mut state.places[0], "farm", "mixed_farming");
    own(&mut state.places[0], farm, 0, 10);
    let place = &mut state.places[0];
    place.buildings[farm].stock[oats] = 10_000;
    assert_eq!(zero(&state), 0);
    let mut personal = world(vec![base]);
    let house = storehouse(&rules, &mut personal.places[0]);
    account(&mut personal.places[0], house, 1, oats, 1);
    own(&mut personal.places[0], house, 0, 1);
    assert_eq!(zero(&personal), 1);
    account(&mut personal.places[0], house, 0, oats, 1);
    assert_eq!(zero(&personal), 0);
    assert_eq!(
        report(&personal)
            .food
            .iter()
            .map(|r| r.count)
            .sum::<usize>(),
        2
    );

    // Reserve one oat for the building's own recipe. There is no accessible
    // communal food until the stock exceeds the live supply protection.
    let mut rules = rules;
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0];
    let mut recipe = oat_recipe();
    recipe.outputs_milli = std::collections::BTreeMap::from([("barley".into(), 1000)]);
    method.producer = Some("peasant_labour".into());
    method.recipes.push(recipe);
    state.places[0].buildings[farm].stock[oats] = 1;
    state.places[0].supply_cache = crate::supply::Cache::default();
    let place = &state.places[0];
    let (_, protected) =
        crate::building_supply_protection(&rules, place, &place.prices_milli).unwrap();
    assert_eq!(protected[farm][oats], 1);
    let report = readiness_report(&rules, &state, &handoff(&rules, &state)).unwrap();
    assert_eq!(
        report
            .food
            .iter()
            .find(|row| row.kind == "peasant")
            .unwrap()
            .zero_food
            .len(),
        1
    );
}

#[test]
fn capability_includes_staffed_byproducts_and_culture_allowed_recipes_only() {
    let mut rules = shipped();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let method = farm
        .methods
        .iter_mut()
        .find(|m| m.id == "mixed_farming")
        .unwrap();
    method.producer = Some("peasant_labour".into());
    let mut recipe = oat_recipe();
    recipe.physical_byproducts.push(PhysicalByproduct {
        input_class: "grain".into(),
        output_good: "wine".into(),
        quantity: ProductionRatio {
            numerator: 1,
            denominator: 1,
        },
    });
    method.recipes.push(recipe);
    let mut slaughter = oat_recipe();
    slaughter.input = RecipeInput::Butcher("cattle".into());
    slaughter.outputs_milli = std::collections::BTreeMap::from([("beef".into(), 1000)]);
    method.recipes.push(slaughter);
    let culture = rules
        .peoples
        .cultures
        .iter_mut()
        .find(|c| c.id == "ulaid")
        .unwrap();
    culture.eaten_species = Some(Vec::new());
    let mut local = place(&rules, 1);
    let index = staffed_building(&rules, &mut local, "farm", "mixed_farming");
    let made = staffed_made_goods(&rules, &local).unwrap();
    assert!(made.contains(&good(&rules, "straw")));
    assert!(made.contains(&good(&rules, "wine")));
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    local.buildings[index].herds = vec![0; rules.herd_species.len()];
    local.buildings[index].herds[cattle] = 10;
    local.buildings[index].recipe_state.culture = Some("ulaid".into());
    assert!(
        !staffed_made_goods(&rules, &local)
            .unwrap()
            .contains(&good(&rules, "beef"))
    );
    rules
        .peoples
        .cultures
        .iter_mut()
        .find(|c| c.id == "ulaid")
        .unwrap()
        .eaten_species = Some(vec!["cattle".into()]);
    assert!(
        staffed_made_goods(&rules, &local)
            .unwrap()
            .contains(&good(&rules, "beef"))
    );
    let mut abandoned = local.clone();
    abandoned.buildings[index].abandoned = true;
    assert!(staffed_made_goods(&rules, &abandoned).unwrap().is_empty());
    local.buildings[index].employment[0] = Employment::default();
    assert!(staffed_made_goods(&rules, &local).unwrap().is_empty());
}
