//! Staffing forecasts.

use super::*;

/// The transferred and standing crews in the forecasts, kept in one test to stay under the harness table cap.
#[test]
fn ck459_forecasts_count_crews_by_their_own_cells() {
    ck459_a_forecast_counts_transferred_heavy_workers_at_their_strength_and_hires_at_one();
    ck459_each_good_takes_its_producing_jobs_crew_factor();
    ck459_a_standing_strong_smith_raises_the_standing_recipe_forecasts();
    ck657_a_full_store_stops_the_month_but_not_the_year();
}

fn ck459_a_forecast_counts_transferred_heavy_workers_at_their_strength_and_hires_at_one() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].kind = "peasant".into();
    place.pops[0].genetics.mean[0] = 170_000;
    place.pops[0].genetics.mean[1] = 68_000;
    place.pops[0].genetics.mean[2] = 10_000;
    place.pops[0].cell_weights =
        crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
    // The two men who move are at strength 12 on a baseline of 10: a factor of 1.10.
    place.pops[0].cell_weights.strength_units = 12_000 * crate::weight::STRENGTH_UNITS;
    place.pops[0].workers = 4;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = def
        .methods
        .iter()
        .position(|m| m.id == "turf_cutting")
        .unwrap();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let before = place.buildings[farm].clone();
    let mut before = before;
    before.method_levels = vec![0; def.methods.len()];
    crate::tests::sync_levels(&rules, &mut before);
    let mut exact = before.clone();
    exact.method_levels[turf] = 1;
    crate::tests::sync_levels(&rules, &mut exact);
    exact.employment[0] = crate::Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
        sex_jobs: BTreeMap::from([(
            "peasant_labour".into(),
            crate::SexCounts { men: 2, women: 0 },
        )]),
        labour: BTreeMap::new(),
    };
    let (pools, staffed, _) =
        projected_staffing_candidate(&rules, &place, &before, def, &exact).unwrap();
    let heavy = pools
        .iter()
        .position(|pool| pool.job.id == "peasant_labour")
        .unwrap();
    // Two transferred men at 1.10 and two hires at 1: 2 × 11/10 + 2 = 4.2 staffed.
    assert_eq!(staffed[heavy], Fraction::ratio(21, 5));
    // With the men at the baseline strength the forecast is the plain count of four.
    place.pops[0].cell_weights.strength_units = 10_000 * crate::weight::STRENGTH_UNITS;
    let (_, plain, _) = projected_staffing_candidate(&rules, &place, &before, def, &exact).unwrap();
    assert_eq!(plain[heavy], Fraction::integer(4));
}

/// The standing wage offer, pause profit and the look priming, kept in one test to stay under the harness table cap.
#[test]
fn ck459_offers_pauses_and_priming_follow_the_crew() {
    ck459_a_standing_strong_crew_raises_the_standing_forecast_and_the_wage_offer();
    ck459_the_look_primes_raw_inputs_from_its_own_crew_and_active_levels();
}

/// CK-459 review 1 (P1c): a standing strong heavy crew counts at its own cells' factor in the look's standing output and in the
/// standing wage offer, prices, levels and staffing held fixed.
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
fn ck459_a_standing_strong_crew_raises_the_standing_forecast_and_the_wage_offer() {
    let rules = crate::fixtures::shipped();
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = def
        .methods
        .iter()
        .position(|m| m.id == "turf_cutting")
        .unwrap();
    let build = |points: i64| {
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].kind = "peasant".into();
        place.pops[0].genetics.mean[0] = 170_000;
        place.pops[0].genetics.mean[1] = 68_000;
        place.pops[0].genetics.mean[2] = 10_000;
        place.pops[0].cell_weights =
            crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
        place.pops[0].cell_weights.strength_units = (points * 1000) * crate::weight::STRENGTH_UNITS;
        place.pops[0].workers = 2;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        place.buildings[farm].method_levels = vec![0; def.methods.len()];
        place.buildings[farm].method_levels[turf] = 1;
        crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
        for record in &mut place.buildings[farm].level_records {
            record.ground = Some("bog".into());
        }
        place.prices_milli.fill(1000);
        place.buildings[farm].employment[0] = crate::Employment {
            workers: 2,
            jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
            sex_jobs: BTreeMap::from([(
                "peasant_labour".into(),
                crate::SexCounts { men: 2, women: 0 },
            )]),
            labour: BTreeMap::new(),
        };
        (place, farm)
    };
    let (strong, farm) = build(12);
    let (plain, _) = build(10);
    let levels = crate::working_method_levels(&strong.buildings[farm]).unwrap();
    let pools = level_job_pools(def, &levels).unwrap();
    let scales_of = |place: &PlaceState| {
        crate::body::production_factors_for(
            &rules,
            &place.pops,
            &place.buildings[farm],
            &pools,
            None,
        )
        .unwrap()
    };
    let good = def.methods[turf]
        .annual_output
        .keys()
        .next()
        .unwrap()
        .clone();
    let heavy = pools
        .iter()
        .position(|pool| pool.job.id == "peasant_labour")
        .unwrap();
    // The standing forecast: two men at 1.10 are 2.2 staffed, at the baseline 2.
    let staffed = |place: &PlaceState| {
        forecast_staffing_crew(
            def,
            &place.buildings[farm],
            &def.methods[turf],
            &good,
            &scales_of(place),
        )
        .unwrap()
        .0
    };
    assert_eq!(staffed(&strong), Fraction::ratio(11, 5));
    assert_eq!(staffed(&plain), Fraction::integer(2));
    // Over a full pool of ten places the two held men are at 1.10 and the eight open places at one.
    let crew = CrewFactors::of(&rules, &strong.pops, &strong.buildings[farm], def).unwrap();
    assert_eq!(
        crew.good_factor(
            &def.methods[turf],
            &good,
            &crate::tests::level(0, 0, None, 1)
        ),
        Fraction::ratio(102, 100),
        "(2 x 11/10 + 8) / 10 over the pool"
    );
    assert_eq!(scales_of(&strong)[heavy], ExactRatio::from_signed(11, 10));
    // A month the level produces in.
    let month = (1..=12_u8)
        .find(|&month| {
            monthly_level_value(
                &rules,
                def,
                &strong.prices_milli,
                &def.methods[turf],
                Some("bog"),
                month,
                &crate::FarmlandQuality::uniform(1000),
                &strong.waters,
                None,
            )
            .unwrap()
            .numerator
                != Big::default()
        })
        .expect("a month with turf output");
    // The look's standing output: the same level, month and staffing, the strong crew makes a tenth more.
    let peat = rules
        .goods
        .iter()
        .position(|good| good.id == "peat")
        .unwrap();
    let standing = |place: &PlaceState| {
        output(
            &rules,
            place,
            &place.buildings[farm],
            def,
            &def.methods[turf],
            Some("bog"),
            1,
            month,
            &crate::FarmlandQuality::uniform(1000),
            false,
            None,
            None,
        )
        .unwrap()[peat]
            .clone()
    };
    let (strong_output, plain_output) = (standing(&strong), standing(&plain));
    assert_ne!(plain_output, Fraction::integer(0));
    assert_eq!(
        strong_output,
        plain_output.mul(&Fraction::ratio(11, 10)),
        "the standing crew's factor reaches the look's source valuation"
    );
    // The standing wage offer follows the crew's strength.
    let offer = |place: &PlaceState| {
        let mut place = place.clone();
        commit_wage_offers_for_days(
            &rules,
            &mut place,
            None,
            month,
            30,
            &crate::FarmlandQuality::uniform(1000),
        )
        .unwrap();
        place.buildings[farm].wage_offers["peasant_labour"]
    };
    // The pause decision's level profit follows the standing crew too, committed offers held fixed.
    let profit = |place: &PlaceState| {
        let mut place = place.clone();
        commit_wage_offers_for_days(
            &rules,
            &mut place,
            None,
            month,
            30,
            &crate::FarmlandQuality::uniform(1000),
        )
        .unwrap();
        let committed = place.buildings[farm].clone();
        monthly_level_profit(
            &rules,
            &place.pops,
            &place.prices_milli,
            &committed,
            def,
            &committed.level_records[0],
            &[1000],
            month,
            &crate::FarmlandQuality::uniform(1000),
            &place.waters,
        )
        .unwrap()
    };
    // CK-459 review 3 (P1a): the upkeep shortage operates on the same strength-adjusted gross the raw output is valued at.
    // This farm holds no tools, so its level is short of them: the loss is a share of the gross, and a strong crew's gross is a
    // tenth larger, so its recipe value must fall below the neutral crew's (it was equal when the loss used the unscaled gross).
    let shortage = |place: &PlaceState| {
        monthly_forecast_values(
            &rules,
            place,
            farm,
            def,
            month,
            30,
            &crate::FarmlandQuality::uniform(1000),
        )
        .unwrap()[0]
            .clone()
    };
    let (strong_shortage, plain_shortage) = (shortage(&strong), shortage(&plain));
    assert!(strong_shortage < plain_shortage);
    assert!(plain_shortage < ExactRatio::ZERO);
    let (strong_profit, plain_profit) = (profit(&strong), profit(&plain));
    assert_eq!(
        strong_profit.cmp(&plain_profit),
        Ordering::Greater,
        "a stronger standing crew makes the level more profitable"
    );
    let (strong_offer, plain_offer) = (offer(&strong), offer(&plain));
    assert!(
        strong_offer > plain_offer,
        "a stronger standing crew is offered more: {strong_offer} against {plain_offer}"
    );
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
    let pools = level_job_pools(def, &crate::working_method_levels(building).unwrap()).unwrap();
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
            &crate::FarmlandQuality::uniform(1000),
            13,
        )
        .unwrap()
    };
    assert_eq!(evaluate(&full)[oats], Fraction::integer(1000));
    assert_eq!(evaluate(&half)[oats], Fraction::integer(500));
}

/// CK-459 review 3 (P1b): the look primes a projected recipe's raw inputs from its own production pool and its active levels,
/// not from a full pool with every level standing: a monastery with one strong field hand in a crew of five primes barley from
/// 1.1 hands, and from none when the crop level is paused; the monthly wage and pause projection keeps the full pool.
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
fn ck459_the_look_primes_raw_inputs_from_its_own_crew_and_active_levels() {
    let rules = crate::fixtures::shipped();
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let farming = def
        .methods
        .iter()
        .position(|m| m.id == "monastic_farming")
        .unwrap();
    let brewing = def.methods.iter().position(|m| m.id == "brewing").unwrap();
    let barley = crate::tests::good_at(&rules, "barley");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].genetics.mean[0] = 170_000;
    place.pops[0].genetics.mean[1] = 68_000;
    place.pops[0].genetics.mean[2] = 10_000;
    place.pops[0].cell_weights =
        crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
    place.pops[0].cell_weights.strength_units = (12_000) * crate::weight::STRENGTH_UNITS;
    place.prices_milli.fill(1000);
    let shop = crate::swap_tests::add_building(&rules, &mut place, "monastery", 1);
    place.buildings[shop].method_levels = vec![0; def.methods.len()];
    place.buildings[shop].method_levels[farming] = 1;
    place.buildings[shop].method_levels[brewing] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[shop]);
    for record in &mut place.buildings[shop].level_records {
        if record.method as usize == farming {
            record.ground = Some("pasture".into());
        }
    }
    place.buildings[shop].stock[barley] = 0;
    let species = rules.herd_species.len();
    let held = &mut place.buildings[shop];
    held.herds = vec![0; species];
    held.herd_birth_carries = vec![0; species];
    held.herd_death_carries = vec![0; species];
    held.herd_product_carries = vec![0; species];
    held.herd_grazing_sums = vec![0; species];
    place.buildings[shop].employment[0] = crate::Employment {
        workers: 2,
        jobs: BTreeMap::from([("field_hands".into(), 1), ("monks".into(), 1)]),
        sex_jobs: BTreeMap::from([
            ("field_hands".into(), crate::SexCounts { men: 1, women: 0 }),
            ("monks".into(), crate::SexCounts { men: 1, women: 0 }),
        ]),
        labour: BTreeMap::new(),
    };
    let building = place.buildings[shop].clone();
    let pools = level_job_pools(def, &crate::working_method_levels(&building).unwrap()).unwrap();
    let standing = crew_production_staffing(&rules, &place.pops, &building, &pools, false).unwrap();
    let primed = |building: &BuildingState,
                  month: u8,
                  staffing: Option<(&[crate::JobPool], &[ExactRatio], u64)>| {
        let mut source = building.clone();
        prime_forecast_raw(
            &rules,
            &place,
            def,
            &mut source,
            month,
            &crate::FarmlandQuality::uniform(1000),
            staffing,
        )
        .unwrap();
        source.stock[barley]
    };
    let month = (1..=12_u8)
        .find(|&month| primed(&building, month, None) > 0)
        .expect("a month the monastery grows barley");
    let full = primed(&building, month, None);
    // The monastery's prior is its manager: with his place vacant the building's penalty halves what the crew makes, and the
    // look's priming reads that nominal manager factor like its own forecast does; filled, the full factor.
    let vacant = manager_factor(def, &building, &vec![0; place.pops.len()], 1).unwrap();
    let mut with_prior = building.clone();
    with_prior.employment[0].workers = 3;
    with_prior.employment[0].jobs.insert("prior".into(), 1);
    with_prior.employment[0]
        .sex_jobs
        .insert("prior".into(), crate::SexCounts { men: 1, women: 0 });
    let present = manager_factor(def, &with_prior, &vec![0; place.pops.len()], 1).unwrap();
    assert_eq!((vacant, present), (500, 1000));
    let own = primed(&building, month, Some((&pools, &standing, vacant)));
    let manned = primed(&with_prior, month, Some((&pools, &standing, present)));
    assert!(own > 0, "the standing crew makes some barley");
    // What is primed is the whole units of the raw forecast of the same crew, manager and date.
    let record = building
        .level_records
        .iter()
        .find(|record| record.method as usize == farming)
        .unwrap();
    let forecast = look_month_output(
        &rules,
        &place,
        def,
        record,
        &pools,
        &standing,
        vacant,
        month,
        &crate::FarmlandQuality::uniform(1000),
        record.paydays.saturating_add(1).min(13),
    )
    .unwrap()[barley]
        .clone();
    assert_eq!(
        forecast.numerator.divmod(&forecast.denominator).0.to_u128(),
        Some(u128::from(own))
    );
    assert!(
        manned >= 2 * own && manned <= 2 * own + 2,
        "a vacant prior halves the barley the look primes ({own} against {manned})"
    );
    assert!(
        own < full,
        "the look's own crew of 1.1 hands primes less barley ({own}) than a full pool of five ({full})"
    );
    // The brewing recipe is input-limited: the standing projection makes ale only from the barley its own crew made (eight
    // ale a unit of barley), never from the five hands a full pool would have primed.
    let ale = crate::tests::good_at(&rules, "ale");
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let made = current_joint_projection(
        &rules,
        &building,
        def,
        768,
        month,
        &place.prices_milli,
        &context,
    )
    .unwrap()
    .output[ale]
        .clone();
    assert_ne!(
        made,
        Fraction::integer(0),
        "the brewer works the crew's barley"
    );
    assert_ne!(
        made.cmp(&Fraction::integer(8 * u128::from(own))),
        Ordering::Greater,
        "no more ale than the standing crew's barley allows"
    );
    // A paused crop level makes nothing in the standing look, so it primes nothing there; the monthly projection stands it.
    let mut paused = building.clone();
    for record in &mut paused.level_records {
        if record.method as usize == farming {
            record.paused = true;
        }
    }
    assert_eq!(primed(&paused, month, Some((&pools, &standing, vacant))), 0);
    assert_eq!(primed(&paused, month, None), full);
}

/// CK-459 review 2 (P1c): each good is valued at its own producing job's crew factor: oats at the field hands' factor and
/// flax at the nuns' on `nunnery_farming`.
fn ck459_each_good_takes_its_producing_jobs_crew_factor() {
    let rules = crate::fixtures::shipped();
    let def = rules.buildings.iter().find(|b| b.id == "nunnery").unwrap();
    let method = def
        .methods
        .iter()
        .position(|m| m.id == "nunnery_farming")
        .unwrap();
    let hands = def.methods[method]
        .jobs
        .iter()
        .find(|job| job.id == "field_hands")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].kind = "peasant".into();
    place.pops[0].genetics.mean[0] = 170_000;
    place.pops[0].genetics.mean[1] = 68_000;
    place.pops[0].genetics.mean[2] = 10_000;
    place.pops[0].cell_weights =
        crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
    place.pops[0].cell_weights.strength_units = (12_000) * crate::weight::STRENGTH_UNITS;
    let shop = crate::swap_tests::add_building(&rules, &mut place, "nunnery", 1);
    place.buildings[shop].method_levels = vec![0; def.methods.len()];
    place.buildings[shop].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[shop]);
    let places = u64::from(hands.places);
    place.buildings[shop].employment[0] = crate::Employment {
        workers: places,
        jobs: BTreeMap::from([("field_hands".into(), places)]),
        sex_jobs: BTreeMap::from([(
            "field_hands".into(),
            crate::SexCounts {
                men: places,
                women: 0,
            },
        )]),
        labour: BTreeMap::new(),
    };
    let crew = CrewFactors::of(&rules, &place.pops, &place.buildings[shop], def).unwrap();
    // The full strong crew of field hands makes oats at 1.10; the nuns, a light job nobody holds, make flax at one.
    assert_eq!(
        crew.good_factor(
            &def.methods[method],
            "oats",
            &crate::tests::level(0, 0, None, 1)
        ),
        Fraction::ratio(11, 10)
    );
    assert_eq!(
        crew.good_factor(
            &def.methods[method],
            "flax",
            &crate::tests::level(0, 0, None, 1)
        ),
        Fraction::integer(1)
    );
}

/// CK-459 review 2 (P1a): a standing strong smith makes more in the look's standing recipe projection and in the offer's
/// recipe values than a neutral one, stock, prices and level held fixed; hires and open places stay at one.
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
fn ck459_a_standing_strong_smith_raises_the_standing_recipe_forecasts() {
    let mut rules = crate::fixtures::shipped();
    // A year's iron must not fill the smithy's store, or it would make no tools (CK-657).
    let iron = crate::tests::good_at(&rules, "wrought_iron");
    rules.goods[iron].stacked_outside = true;
    let rules = rules;
    let def = rules.buildings.iter().find(|b| b.id == "smithy").unwrap();
    let iron_tools = crate::tests::good_at(&rules, "iron_tools");
    let build = |points: i64, smiths: u64| {
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].kind = "peasant".into();
        place.pops[0].genetics.mean[0] = 170_000;
        place.pops[0].genetics.mean[1] = 68_000;
        place.pops[0].genetics.mean[2] = 10_000;
        place.pops[0].cell_weights =
            crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
        place.pops[0].cell_weights.strength_units = (points * 1000) * crate::weight::STRENGTH_UNITS;
        place.pops[0].workers = 2;
        place.prices_milli.fill(1000);
        place.prices_milli[iron_tools] = 1_000_000;
        let shop = crate::swap_tests::add_building(&rules, &mut place, "smithy", 1);
        place.buildings[shop].method_levels = vec![0; def.methods.len()];
        place.buildings[shop].method_levels[0] = 1;
        crate::tests::sync_levels(&rules, &mut place.buildings[shop]);
        for good in ["wrought_iron", "charcoal", "hardwood"] {
            place.buildings[shop].stock[crate::tests::good_at(&rules, good)] = 1_000_000;
        }
        place.buildings[shop].employment[0] = crate::Employment {
            workers: smiths,
            jobs: BTreeMap::from([("smiths".into(), smiths)]),
            sex_jobs: BTreeMap::from([(
                "smiths".into(),
                crate::SexCounts {
                    men: smiths,
                    women: 0,
                },
            )]),
            labour: BTreeMap::new(),
        };
        (place, shop)
    };
    let reserved = vec![0; rules.goods.len()];
    let standing = |place: &PlaceState, shop: usize| {
        let context = LookUpkeep {
            place,
            quality: &crate::FarmlandQuality::uniform(1000),
            reserved: &reserved,
            spare: &[],
            salting: None,
        };
        current_joint_projection(
            &rules,
            &place.buildings[shop],
            def,
            768,
            4,
            &place.prices_milli,
            &context,
        )
        .unwrap()
        .output[iron_tools]
            .clone()
    };
    let (strong, shop) = build(12, 2);
    let (plain, _) = build(10, 2);
    let (strong_output, plain_output) = (standing(&strong, shop), standing(&plain, shop));
    assert_ne!(
        plain_output,
        Fraction::integer(0),
        "the shop makes iron tools"
    );
    assert_eq!(
        strong_output.cmp(&plain_output),
        Ordering::Greater,
        "the look's standing recipe work follows the smiths' strength"
    );
    // The offer's recipe values (a full pool): two strong smiths against two neutral ones.
    let values = |place: &PlaceState| {
        monthly_forecast_values(
            &rules,
            place,
            shop,
            def,
            4,
            30,
            &crate::FarmlandQuality::uniform(1000),
        )
        .unwrap()[0]
            .clone()
    };
    assert!(
        values(&strong) > values(&plain),
        "the offer's recipe value follows the smiths' strength"
    );
    // The same crew in the look's projection: it produces at its factor, but tool and crew upkeep stay on the nominal days.
    let pools = level_job_pools(
        def,
        &crate::working_method_levels(&strong.buildings[shop]).unwrap(),
    )
    .unwrap();
    let nominal = pools
        .iter()
        .map(|pool| ExactRatio::from(2).min(ExactRatio::from(pool.places)))
        .collect::<Vec<_>>();
    let scaled =
        crew_production_staffing(&rules, &strong.pops, &strong.buildings[shop], &pools, false)
            .unwrap();
    let context = LookUpkeep {
        place: &strong,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let project = |staffed: &[ExactRatio], nominal_staffed: Option<&[ExactRatio]>| {
        joint_projection_with_upkeep(
            &rules,
            &strong.buildings[shop],
            def,
            &pools,
            staffed,
            1000,
            768,
            4,
            &strong.prices_milli,
            Some(&context),
            nominal_staffed,
        )
        .unwrap()
    };
    let neutral = project(&nominal, None);
    let scaled_run = project(&scaled, Some(&nominal));
    let leaked = project(&scaled, None);
    assert_eq!(
        scaled_run.output[iron_tools].cmp(&neutral.output[iron_tools]),
        Ordering::Greater,
        "the strong crew makes more"
    );
    // Production is the same either way; the tool need follows the nominal days (60 worker-days a month), and the scaled
    // days (66) would have raised it.
    assert_eq!(leaked.output[iron_tools], scaled_run.output[iron_tools]);
    assert_eq!(scaled_run.tool_need(), neutral.tool_need());
    assert!(
        leaked.tool_need() > neutral.tool_need(),
        "scaled days given to upkeep would raise the tool need"
    );
    // One smith of two at strength 12 and a place open: the open place counts at one, so the full pool is
    // (11/10 + 1) / 2 = 21/20, not 11/10.
    let (half, shop) = build(12, 1);
    let crew = CrewFactors::of(&rules, &half.pops, &half.buildings[shop], def).unwrap();
    assert_eq!(
        crew.good_factor(
            &def.methods[0],
            "iron_tools",
            &crate::tests::level(0, 0, None, 1)
        ),
        Fraction::ratio(21, 20)
    );
}

/// CK-657: two wrights differ only in the beams they hold. The forecasts of a year value them alike, and the forecast for
/// pay and pausing makes only the beams that the store has room for.
fn ck657_a_full_store_stops_the_month_but_not_the_year() {
    let rules = crate::fixtures::shipped();
    let def = rules.buildings.iter().find(|b| b.id == "wright").unwrap();
    let good = |id| crate::tests::good_at(&rules, id);
    let (beams, wood) = (good("hewn_timber_hard"), good("hardwood"));
    // `room` is `None` for an empty store. Beams set aside for the wright's own repairs still take their room.
    let forecasts = |room: Option<u64>, tools: u64, repairs: u64| {
        let mut place = crate::fixtures::place(&rules, 1);
        let shop = crate::swap_tests::add_building(&rules, &mut place, "wright", 1);
        let building = &mut place.buildings[shop];
        building.method_levels = vec![1];
        crate::tests::sync_levels(&rules, building);
        building.condition.value = 90_000;
        let places = u64::from(def.methods[0].jobs[0].places);
        building.employment[0] = crate::Employment {
            workers: places,
            jobs: BTreeMap::from([(def.methods[0].jobs[0].id.clone(), places)]),
            ..crate::Employment::default()
        };
        let cap = crate::daily_capacity::good_cap(&rules, building, beams).unwrap();
        building.stock.fill(0);
        building.stock[beams] = room.map_or(0, |room| cap - room);
        building.stock[wood] = 20_000;
        building.stock[good("iron_tools")] = tools;
        if repairs > 0 {
            building.condition.repair_reserve = BTreeMap::from([(
                crate::building_condition::RepairSource::Building,
                BTreeMap::from([(
                    u32::try_from(beams).unwrap(),
                    crate::building_condition::RepairReserveLot {
                        pantry_milli: 0,
                        earmarked_units: repairs,
                        reserved_milli: repairs * 1000,
                    },
                )]),
            )]);
        }
        // Only beams have a price in the place, so the month's value counts them.
        place.prices_milli.fill(0);
        place.prices_milli[beams] = 1000;
        let building = &place.buildings[shop];
        let date = Date {
            year: 769,
            month: 4,
            day: 1,
            hour: 12,
        };
        let business = business_value_at(
            &rules,
            &place,
            building,
            shop,
            &crate::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        let reserved = vec![0; rules.goods.len()];
        let context = LookUpkeep {
            place: &place,
            quality: &crate::FarmlandQuality::uniform(1000),
            reserved: &reserved,
            spare: &[],
            salting: None,
        };
        let look =
            current_joint_projection(&rules, building, def, 769, 4, &place.prices_milli, &context)
                .unwrap()
                .output[beams]
                .clone();
        let month = monthly_forecast_values(
            &rules,
            &place,
            shop,
            def,
            4,
            30,
            &crate::FarmlandQuality::uniform(1000),
        )
        .unwrap();
        (business, look, month[0].clone())
    };
    let worth = |beams: u64| ExactRatio::from(beams * 1000);
    for tools in [0, 1000] {
        let (business, look, month) = forecasts(None, tools, 0);
        assert!(business > 0);
        assert!(month > worth(3));
        assert_eq!(
            forecasts(Some(0), tools, 0),
            (business, look.clone(), worth(0))
        );
        assert_eq!(forecasts(Some(3), tools, 0), (business, look, worth(3)));
        assert_eq!(forecasts(Some(3), tools, 5).2, worth(3));
    }
    // Without tools the year is slower too, so the tool rule still holds there.
    assert_eq!(
        forecasts(None, 0, 0).1.cmp(&forecasts(None, 1000, 0).1),
        Ordering::Less
    );
}
