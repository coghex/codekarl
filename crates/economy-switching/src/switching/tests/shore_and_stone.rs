//! Shore and stone.

use super::*;

#[test]
fn stone_gathering_look_counts_stone_and_brushwood_at_full_staffing() {
    let (rules, place) = fixture(300, "oats");
    let building = &place.buildings[0];
    let def = definition(&rules, building).unwrap();
    let method = def
        .methods
        .iter()
        .find(|method| method.id == "stone_gathering")
        .unwrap();
    let quantities = output(
        &rules,
        &place,
        building,
        def,
        method,
        None,
        13,
        1,
        &crate::FarmlandQuality::uniform(1000),
        true,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        quantities[crate::tests::good_at(&rules, "stone")],
        Fraction::integer(36_500)
    );
    assert_eq!(
        quantities[crate::tests::good_at(&rules, "brushwood")],
        Fraction::integer(35)
    );
}

#[test]
fn shore_gathering_forecasts_a_full_year_of_shells_for_each_house() {
    let (rules, place) = fixture(300, "oats");
    for (kind, job) in [
        ("farm", "peasant_labour"),
        ("monastery", "gatherers"),
        ("demesne", "gatherers"),
    ] {
        let def = rules.buildings.iter().find(|item| item.id == kind).unwrap();
        let index = def
            .methods
            .iter()
            .position(|method| method.id == "shore_gathering")
            .unwrap();
        let method = &def.methods[index];
        let mut building = place.buildings[0].clone();
        building.kind = kind.to_owned();
        building.levels = 1;
        building.method_levels = vec![0; def.methods.len()];
        building.method_levels[index] = 1;
        building.level_records = vec![crate::tests::level(
            0,
            u32::try_from(index).unwrap(),
            None,
            13,
        )]
        .into();
        let pool = level_job_pools(def, &building.method_levels)
            .unwrap()
            .into_iter()
            .find(|pool| pool.job.id == job)
            .unwrap();
        for entry in &mut building.employment {
            entry.jobs.clear();
            entry.workers = 0;
        }
        let pop = if kind == "farm" { 0 } else { 2 };
        building.employment[pop]
            .jobs
            .insert(job.to_owned(), pool.places);
        building.employment[pop].workers = pool.places;
        let forecast = output(
            &rules,
            &place,
            &building,
            def,
            method,
            None,
            13,
            1,
            &crate::FarmlandQuality::uniform(1000),
            true,
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            forecast[crate::tests::good_at(&rules, "shells")],
            Fraction::integer(108),
            "{kind}"
        );
        assert_eq!(
            forecast[crate::tests::good_at(&rules, "shellfish")],
            Fraction::integer(2400),
            "{kind}"
        );
        assert_eq!(
            forecast[crate::tests::good_at(&rules, "seaweed")],
            Fraction::integer(3000),
            "{kind}"
        );
    }
}
