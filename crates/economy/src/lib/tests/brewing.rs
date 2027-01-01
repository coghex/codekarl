//! Tests for brewing.

use super::*;

#[test]
fn shipped_garden_bees_and_brewing_have_separate_methods() {
    let rules = shipped_rules();
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let garden = monastery
        .methods
        .iter()
        .find(|m| m.id == "monastic_garden")
        .unwrap();
    assert_eq!(
        (garden.size_units, garden.resource.as_str(), garden.grows),
        (1, "none", true)
    );
    assert_eq!(
        garden.annual_output,
        BTreeMap::from([("vegetables".into(), 60), ("herbs".into(), 30)])
    );
    assert_eq!(
        (garden.jobs[0].id.as_str(), garden.jobs[0].places),
        ("monks", 1)
    );
    for building in rules
        .buildings
        .iter()
        .filter(|b| ["farm", "monastery", "demesne"].contains(&b.id.as_str()))
    {
        let bees = building
            .methods
            .iter()
            .find(|m| m.id == "beekeeping")
            .unwrap();
        assert!(bees.grows);
        assert_eq!((bees.size_units, bees.resource.as_str()), (1, "none"));
        assert_eq!(
            bees.annual_output,
            BTreeMap::from([("honey".into(), 120), ("beeswax".into(), 30)])
        );
        let brewery = building.methods.iter().find(|m| m.id == "brewing").unwrap();
        assert_eq!(brewery.recipes[0].input, RecipeInput::Good("barley".into()));
        assert_eq!(brewery.recipes[0].outputs_milli["ale"], 8_000);
        assert_eq!(brewery.recipes[0].work_milli, 800);
        assert!(building.methods.iter().any(|m| m.id == "mead_making"));
    }
    for (building, crop) in [
        ("monastery", "monastic_farming"),
        ("demesne", "demesne_farming"),
    ] {
        let crop = rules
            .buildings
            .iter()
            .find(|b| b.id == building)
            .unwrap()
            .methods
            .iter()
            .find(|m| m.id == crop)
            .unwrap();
        for removed in ["honey", "beeswax", "ale", "mead"] {
            assert!(!crop.annual_output.contains_key(removed));
        }
    }
}

#[test]
fn opening_drink_companions_make_ale_and_mead_from_their_inputs() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let method = |id: &str| monastery.methods.iter().position(|m| m.id == id).unwrap();
    let indexes = [
        method("monastic_farming"),
        method("brewing"),
        method("beekeeping"),
        method("mead_making"),
    ];
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[1];
    building.method_levels = vec![0; monastery.methods.len()];
    building.level_records = indexes
        .iter()
        .enumerate()
        .map(|(number, method)| {
            level(
                u32::try_from(number).unwrap(),
                u32::try_from(*method).unwrap(),
                (*method == indexes[0]).then_some("pasture"),
                MATURE_PAYDAYS,
            )
        })
        .collect();
    for index in indexes {
        building.method_levels[index] = 1;
    }
    building.employment.fill(Employment::default());
    building.employment[1].jobs.insert("monks".into(), 3);
    building.employment[1].workers = 3;
    building.stock.fill(0);
    let barley = good_at(&rules, "barley");
    let honey = good_at(&rules, "honey");
    let ale = good_at(&rules, "ale");
    let mead = good_at(&rules, "mead");
    building.stock[barley] = 30;
    building.stock[honey] = 90;
    let pools = level_job_pools(monastery, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 30)
        .unwrap()
        .into_iter()
        .map(ck_sim::exact_ratio::ExactRatio::from)
        .collect::<Vec<_>>();
    let prices = rules.goods.iter().map(|g| g.base_price).collect::<Vec<_>>();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    recipe::settle_all_exact(
        &rules,
        monastery,
        building,
        &pools,
        &staffed,
        30,
        30,
        1000,
        10,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        (opened[barley], opened[honey], output[ale], output[mead]),
        (30, 90, 240, 30)
    );
}
