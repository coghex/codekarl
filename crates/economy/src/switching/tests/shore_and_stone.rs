//! Shore and stone.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The switch, forecast cost and consecutive seasonal payments form one witness."
)]
fn fishing_after_switch_produces_in_its_first_season() {
    let (mut rules, mut place) = fixture(100, "oats");
    let holding = rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "monastery")
        .unwrap();
    holding.methods.truncate(2);
    holding.herds.clear();
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    place.buildings.truncate(1);
    place.pops[0].kind = "labourer".into();
    place.pops[1].kind = "clergy".into();
    for pop in &mut place.pops {
        pop.employment.resize(1, crate::Employment::default());
    }
    let building = &mut place.buildings[0];
    building.kind = "monastery".into();
    building.levels = 1;
    building.method_levels = vec![1, 0];
    building.production_carries = vec![vec![0; rules.goods.len()]; 2];
    building.level_records = vec![crate::tests::level(0, 0, Some("pasture"), 13)].into();
    building.level_records[0].unpaid_work = seasonal_accounts(&rules, def, &def.methods[0]);
    building.herds.clear();
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs.insert("field_hands".into(), 5);
    building.employment[0].workers = 5;
    building.employment[1].jobs = BTreeMap::from([("prior".into(), 1), ("monks".into(), 5)]);
    building.employment[1].workers = 6;
    building.level_records[0]
        .unpaid_work
        .get_mut("oats")
        .unwrap()
        .clone_from(&Big::new(3 * 144_000));
    place.pops[0].workers = 5;
    place.pops[1].workers = 6;
    for (pop, employment) in place.pops.iter_mut().zip(&building.employment) {
        pop.employment[0] = employment.clone();
    }
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        sea: 1,
        ..Default::default()
    };
    let look = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        4,
        Some(768),
        &vec![1; rules.goods.len()],
        &BTreeMap::new(),
    )
    .unwrap();
    let candidate = look.moves.iter().find(|entry| entry.method == 1).unwrap();
    assert_eq!(candidate.unpaid, Fraction::integer(3));
    assert_eq!(candidate.slow_start, Fraction::integer(0));
    let z = Fraction::integer(0);
    let entry = MoveLook {
        level: 0,
        method: 1,
        ground: None,
        plan: None,
        staying: z.clone(),
        switching: z.clone(),
        unpaid: z.clone(),
        slow_start: z.clone(),
        herd_cost: z.clone(),
        surplus: SignedFraction::difference(&z, &z),
        makes_more: true,
        keeps_food: true,
    };
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, &entry, 768, 4, 1000, &mut ledger).unwrap();
    rules.buildings.retain(|b| b.id != "other");
    let mut state = crate::tests::shipped_production_fixture(&rules);
    state.places = vec![place];
    let good = |id: &str| crate::tests::good_at(&rules, id);
    crate::tests::prepare_test_people(&mut state.places[0]);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut replay = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut replay).unwrap();
    let mut made = Vec::new();
    for month in 5..=7 {
        let ledger = crate::run_daily_economy(
            &rules,
            &mut state,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let repeated = crate::run_daily_economy(
            &rules,
            &mut replay,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        assert_eq!(ledger.produced, repeated.produced);
        made.push([
            ledger.produced[good("white_fish")],
            ledger.produced[good("bird_game")],
            ledger.produced[good("herbs")],
            ledger.produced[good("vegetables")],
        ]);
    }
    assert!(
        made.iter()
            .all(|month| month[0] > 0 && month[1..] == [0, 0, 0])
    );
    assert_eq!(state.to_bytes().unwrap(), replay.to_bytes().unwrap());
}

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
