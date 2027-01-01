//! Split capacity.

use super::*;
use crate::tests::good_at;

/// The five-unit farm of the splitting cases: one 5-unit level that makes almost nothing, a one-unit `processor` target, and
/// `workers` hands to staff the processors, with the prices all 1,000.
fn five_unit_farm(workers: u64) -> (Rules, PlaceState, LandCounts, Vec<u64>) {
    let (mut rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.herds.clear();
    def.methods.truncate(2);
    let job = crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "maker".into(),
        places: 1,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    };
    def.methods[0].jobs = vec![job.clone()];
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 1)]);
    def.methods[0].made_by = BTreeMap::from([("oats".into(), "maker".into())]);
    def.methods[1] = def.methods[0].clone();
    def.methods[1].id = "processor".into();
    def.methods[1].resource = "none".into();
    def.methods[1].size_units = 1;
    def.methods[1].annual_output.insert("oats".into(), 10_000);
    def.methods[1].grows = false;
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 0;
        pop.employment = vec![crate::Employment::default(); 2];
    }
    place.pops[0].workers = workers;
    let mut entry = crate::Employment {
        sex_jobs: BTreeMap::new(),
        workers,
        ..crate::Employment::default()
    };
    entry.jobs.insert("maker".into(), workers);
    place.pops[0].employment[0] = entry.clone();
    let building = &mut place.buildings[0];
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    building.employment[0] = entry;
    building.method_levels = vec![1, 0];
    building.production_carries.truncate(2);
    building.method_suitability.truncate(2);
    building.level_records[0].unpaid_work = seasonal_accounts(
        &rules,
        rules.buildings.iter().find(|b| b.id == "farm").unwrap(),
        &rules
            .buildings
            .iter()
            .find(|b| b.id == "farm")
            .unwrap()
            .methods[0],
    );
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        sea: 0,
        ..Default::default()
    };
    let prices = vec![1000; rules.goods.len()];
    (rules, place, land, prices)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One fixture follows split, capped demand, merge and opening through settlement."
)]
fn a_five_unit_level_splits_into_five_resource_free_levels() {
    let (mut rules, mut place, land, prices) = five_unit_farm(1);
    // Demand is capped once for all created levels: 50 oats against 15 wanted loses to 20 fish against 20 wanted.
    let mut demand_rules = rules.clone();
    crate::tests::homes_keep_none(&mut demand_rules, &["oats", "white_fish"]);
    // The jobs supply oats and fish; household food demand uses barley.
    for profile in demand_rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("barley".into(), 1000)]);
    }
    for good in &mut demand_rules.goods {
        // Fish is counted by the year, as oats are.
        good.spoil_ppm = 0;
        good.hunger_centi = 0;
        good.niceties_centi = 0;
        good.luxuries_centi = 0;
    }
    for kind in &mut demand_rules.pop_types {
        kind.fuel_need_milli_day = 0;
    }
    let def = demand_rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[0].jobs[0].places = 5;
    def.methods[0].annual_output.insert("oats".into(), 0);
    def.methods[1].annual_output.insert("oats".into(), 10);
    let mut third = def.methods[1].clone();
    third.id = "fish_processor".into();
    third.size_units = 5;
    third.jobs[0].places = 5;
    third.annual_output = BTreeMap::from([("white_fish".into(), 20)]);
    third.made_by = BTreeMap::from([("white_fish".into(), "maker".into())]);
    def.methods.push(third);
    let mut demand_place = place.clone();
    demand_place.buildings.truncate(1);
    for pop in &mut demand_place.pops {
        pop.employment.truncate(1);
    }
    demand_place.pops[0].workers = 5;
    demand_place.pops[0].employment[0].workers = 5;
    demand_place.pops[0].employment[0]
        .jobs
        .insert("maker".into(), 5);
    let farm = &mut demand_place.buildings[0];
    farm.employment[0] = demand_place.pops[0].employment[0].clone();
    farm.method_levels = vec![1, 0, 0];
    farm.production_carries
        .push(vec![0; demand_rules.goods.len()]);
    farm.method_suitability
        .push(vec![0; demand_rules.goods.len()]);
    farm.level_records[0].unpaid_work.clear();
    let one_prices = vec![1; demand_rules.goods.len()];
    let demand = test_look_in_year(
        &demand_rules,
        &demand_place,
        &land,
        0,
        5,
        Some(768),
        &one_prices,
        &BTreeMap::from([("oats".into(), 15), ("white_fish".into(), 20)]),
    )
    .unwrap();
    let b = demand.moves.iter().rfind(|item| item.method == 1).unwrap();
    let c = demand.moves.iter().rfind(|item| item.method == 2).unwrap();
    assert_eq!(b.switching, Fraction::integer(15));
    assert_eq!(c.switching, Fraction::integer(20));
    assert_eq!(demand.moves[demand.answer.unwrap()].method, 2);
    demand_place.buildings[0].units = 6;
    let tied = test_look_in_year(
        &demand_rules,
        &demand_place,
        &land,
        0,
        5,
        Some(768),
        &one_prices,
        &BTreeMap::from([("oats".into(), 5), ("white_fish".into(), 5)]),
    )
    .unwrap();
    let best = &tied.moves[tied.answer.unwrap()];
    assert_eq!(best.method, 1);
    assert!(
        best.plan.as_ref().unwrap().sources.is_empty(),
        "an opening wins the equal-surplus tie"
    );

    let mut leftover_rules = rules.clone();
    leftover_rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap()
        .methods[1]
        .size_units = 2;
    let mut leftover_place = place.clone();
    let leftover = test_look_in_year(
        &leftover_rules,
        &leftover_place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let chosen = &leftover.moves[leftover.answer.unwrap()];
    // The second level adds nothing the one worker can staff, so the smaller count wins the tie (CK-541 §1.1).
    assert_eq!(chosen.plan.as_ref().unwrap().grounds.len(), 1);
    let mut ledger = crate::PlaceProductionLedger::new(
        &leftover_place.id,
        leftover_rules.goods.len(),
        leftover_rules.herd_species.len(),
    );
    test_make_move(
        &leftover_rules,
        &mut leftover_place,
        0,
        chosen,
        768,
        5,
        1000,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        free_capacity(
            definition(&leftover_rules, &leftover_place.buildings[0]).unwrap(),
            &leftover_place.buildings[0]
        )
        .unwrap(),
        3
    );

    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    // One worker staffs any number of the small levels, so every count scores the same and the smallest wins (CK-541 §1.1).
    let best = &looked.moves[looked.answer.unwrap()];
    assert_eq!(best.plan.as_ref().unwrap().grounds.len(), 1);
    let chosen = looked
        .moves
        .iter()
        .rfind(|entry| entry.method == 1)
        .unwrap();
    let plan = chosen.plan.as_ref().unwrap();
    assert_eq!(plan.sources, vec![0]);
    assert_eq!(plan.grounds, vec![None; 5]);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, chosen, 768, 5, 1000, &mut ledger).unwrap();
    let building = &place.buildings[0];
    assert_eq!(building.units, 5);
    assert_eq!(building.method_levels, vec![0, 5]);
    assert_eq!(
        building
            .level_records
            .iter()
            .map(|record| record.number)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4]
    );
    assert!(
        building
            .level_records
            .iter()
            .all(|record| record.ground.is_none()
                && record.last_switch == Some((768, 5))
                && record.paydays == 13)
    );
    assert_eq!(building.employment[0].workers, 1);

    // The five small levels can merge into one field level in the following month.
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 50_000);
    def.methods[1].annual_output.insert("oats".into(), 1);
    rules.invalidate_derived_caches();
    let mut weighted = place.clone();
    weighted.buildings[0].units = 7;
    let ranked = test_look_in_year(
        &rules,
        &weighted,
        &land,
        0,
        6,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let chosen = &ranked.moves[ranked.answer.unwrap()];
    assert_eq!(chosen.plan.as_ref().unwrap().sources, vec![0, 1, 2]);
    let mut ledger = crate::PlaceProductionLedger::new(
        &weighted.id,
        rules.goods.len(),
        rules.herd_species.len(),
    );
    test_make_move(&rules, &mut weighted, 0, chosen, 768, 6, 1000, &mut ledger).unwrap();
    assert_eq!(weighted.buildings[0].method_levels, vec![1, 2]);
    assert_eq!(weighted.buildings[0].employment[0].workers, 1);

    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        6,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let chosen = &looked.moves[looked.answer.unwrap()];
    assert_eq!(chosen.method, 0);
    assert_eq!(chosen.plan.as_ref().unwrap().sources, vec![0, 1, 2, 3, 4]);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, chosen, 768, 6, 1000, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].method_levels, vec![1, 0]);
    assert_eq!(place.buildings[0].units, 5);
    assert_eq!(
        place.buildings[0].level_records[0].ground.as_deref(),
        Some("pasture")
    );

    // An empty, one-method building applies a saved opening without land or sea.
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    let mut processor = def.methods[1].clone();
    processor.size_units = 2;
    processor.jobs[0].places = 2;
    processor.annual_output.insert("oats".into(), 12_000);
    def.methods = vec![processor];
    rules.invalidate_derived_caches();
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment = vec![crate::Employment::default()];
        pop.stock.fill(0);
    }
    place.pops[0].workers = 2;
    let building = &mut place.buildings[0];
    building.levels = 0;
    building.units = 2;
    building.method_levels = vec![0];
    building.level_records.clear();
    building.planned_move = Some(crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources: Vec::new(),
        target: 0,
        grounds: vec![None],
        feeders: Vec::new(),
        downsize: None,
    });
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    building.production_carries.truncate(1);
    building.method_suitability = vec![vec![0; rules.goods.len()]];
    let empty_land = LandCounts::default();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    run_place_switches(
        &rules,
        &mut place,
        &empty_land,
        Date {
            year: 768,
            month: 6,
            day: 1,
            hour: 12,
        },
        &prices,
        &mut ledger,
        0,
    )
    .unwrap();
    assert_eq!(place.buildings[0].method_levels, vec![1]);
    assert_eq!(place.buildings[0].level_records[0].ground, None);
    assert_eq!(place.buildings[0].employment[0].workers, 0);
    crate::fill_local_hiring(&rules, &mut place).unwrap();
    assert_eq!(place.buildings[0].employment[0].workers, 1);
    crate::fill_local_hiring(&rules, &mut place).unwrap();
    assert_eq!(place.buildings[0].employment[0].workers, 2);
    rules.buildings.retain(|building| building.id != "other");
    rules.invalidate_derived_caches();
    let mut state = crate::EconomyState {
        supper: crate::SupperState::default(),
        contracts: crate::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        places: vec![place],
        trade: crate::TradeCounters::default(),
        waters: crate::Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: crate::OpeningPeasantReservations::default(),
    };
    crate::tests::prepare_test_people(&mut state.places[0]);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let daily = crate::run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    assert!(daily.produced[oats] > 0);
    crate::validate_level_records(&rules, &state).unwrap();
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let restored = crate::EconomyState::decode(&mut reader).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}

#[test]
fn the_filed_fewer_levels_case_runs_through_the_look_and_the_first() {
    // §5: a 5-unit source and a 1-unit target that two hands staff. The look builds the five counts; two and three tie because
    // the third level has no hand, so the smaller count wins; the 1st leaves two levels and three unused units.
    let (rules, mut place, land, prices) = five_unit_farm(2);
    let look = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let of = |count: usize| {
        look.moves
            .iter()
            .find(|entry| entry.method == 1 && entry.plan.as_ref().unwrap().grounds.len() == count)
            .unwrap()
    };
    let counts = look
        .moves
        .iter()
        .filter(|entry| entry.method == 1)
        .map(|entry| entry.plan.as_ref().unwrap().grounds.len())
        .collect::<Vec<_>>();
    assert_eq!(counts, [1, 2, 3, 4, 5]);
    assert!(of(2).surplus.cmp(&of(1).surplus) == Ordering::Greater);
    assert_eq!(of(2).surplus, of(3).surplus);
    let chosen = &look.moves[look.answer.unwrap()];
    assert_eq!(chosen.plan.as_ref().unwrap().grounds.len(), 2);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, chosen, 768, 5, 1000, &mut ledger).unwrap();
    let building = &place.buildings[0];
    assert_eq!(building.method_levels, vec![0, 2]);
    let def = definition(&rules, building).unwrap();
    // Two levels of one unit stand in five units: three are unused, the figure the building line shows as `unused: 3`.
    assert_eq!(free_capacity(def, building).unwrap(), 3);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness builds the herd farm and runs the look, the saved plan and the first."
)]
fn the_filed_milking_case_runs_through_the_saved_plan_and_the_first() {
    // §5, fewer levels, milking: a 5-unit mixed-farming source, two herding levels holding 50 cows (room for two milking levels'
    // worth: 25 cows each), and 7 units. The look builds the five counts of the milking target; two levels milk the whole
    // herd, so the third ties with two and the smaller count wins; the plan is saved and the next 1st applies it, leaving two
    // milking levels and three unused units. Homes keep no crops, so giving the field up costs nobody food.
    let (mut rules, mut place) = fixture(100, "oats");
    crate::tests::homes_keep_none(&mut rules, &["oats", "barley", "peas_beans", "vegetables"]);
    // Milk that keeps, of which a home takes one unit, feeds the hungry no further than one level gives.
    let milk = good_at(&rules, "cow_milk");
    rules.goods[milk].spoil_ppm = 0;
    rules.goods[milk].pop_limit_milli = 1000;
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let farm_def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm_def
        .methods
        .retain(|item| ["mixed_farming", "cattle_herding", "milking"].contains(&item.id.as_str()));
    let keep = farm_def.methods.len();
    for method in &mut farm_def.methods {
        method.gear_annual_milli.clear();
    }
    let find = |rules: &Rules, id: &str| {
        rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods
            .iter()
            .position(|item| item.id == id)
            .unwrap()
    };
    let (mixed, herd, milk) = (
        find(&rules, "mixed_farming"),
        find(&rules, "cattle_herding"),
        find(&rules, "milking"),
    );
    {
        let recipes = &mut rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods[milk]
            .recipes;
        recipes.retain(
            |recipe| matches!(&recipe.input, crate::RecipeInput::Milk(id) if id == "cattle"),
        );
    }
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 0;
        pop.employment = vec![crate::Employment::default(); 2];
    }
    place.pops[0].workers = 100;
    let mut entry = crate::Employment {
        sex_jobs: BTreeMap::new(),
        workers: 100,
        ..crate::Employment::default()
    };
    entry.jobs.insert("peasant_labour".into(), 100);
    place.pops[0].employment[0] = entry.clone();
    let building = &mut place.buildings[0];
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    building.employment[0] = entry;
    building.level_records = vec![
        crate::tests::level(0, u32::try_from(mixed).unwrap(), Some("pasture"), 13),
        crate::tests::level(1, u32::try_from(herd).unwrap(), Some("pasture"), 13),
        crate::tests::level(2, u32::try_from(herd).unwrap(), Some("pasture"), 13),
    ]
    .into();
    building.method_levels = vec![0; keep];
    building.method_levels[mixed] = 1;
    building.method_levels[herd] = 2;
    building.production_carries.truncate(keep);
    building.method_suitability.truncate(keep);
    building.units = 7;
    building.herds.fill(0);
    // 40 cows: two milking levels' work (four places over the year) covers them, a third has nothing left to milk.
    building.herds[cattle] = 40;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let (suitability, grazing) = derive_level_sums(&rules, def, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        sea: 0,
        ..Default::default()
    };
    let mut prices = vec![0; rules.goods.len()];
    let milk_good = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    prices[milk_good] = 1000;
    // A herd that neither grows nor shrinks: two milking levels milk all 50 cows, so a third adds nothing.
    rules.herd_species[cattle].births_pm_year = rules.herd_species[cattle].deaths_pm_year;
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm.look = LookCadence::Winter;
    place.id = "place19".into();
    place.month_opening_prices_milli = prices.clone();
    for method in &farm.methods {
        for job in &method.jobs {
            place.buildings[0]
                .wage_offers
                .entry(job.id.clone())
                .or_insert(0);
        }
    }
    let wants = BTreeMap::from([("cow_milk".to_owned(), 1_000_000_u64)]);
    place.id = own_look_place_id(
        "fixed-wants-milking",
        Date {
            year: 768,
            month: 11,
            day: 14,
            hour: 12,
        },
    );
    let _fixed = fix_place_wants(&place.id, wants.clone());
    let look = test_look_in_year(&rules, &place, &land, 0, 12, Some(768), &prices, &wants).unwrap();
    let surplus = |count: usize| {
        look.moves
            .iter()
            .find(|entry| {
                entry.method == milk
                    && entry.plan.as_ref().unwrap().grounds.len() == count
                    && entry.plan.as_ref().unwrap().sources == [0]
            })
            .unwrap()
            .surplus
            .clone()
    };
    let counts = look
        .moves
        .iter()
        .filter(|entry| entry.method == milk && entry.plan.as_ref().unwrap().sources == [0])
        .map(|entry| entry.plan.as_ref().unwrap().grounds.len())
        .collect::<Vec<_>>();
    assert_eq!(counts, [1, 2, 3, 4, 5]);
    assert!(surplus(2).cmp(&surplus(1)) == Ordering::Greater);
    assert_eq!(surplus(2), surplus(3));
    // The fixed wants belong to this place alone: an overridden look and an ordinary look of the same farm, planned at the same
    // time on two threads (each plans on the rayon pool as the daily step does), differ, and only the first sees the milk wants.
    let day = Date {
        year: 768,
        month: 11,
        day: 14,
        hour: 12,
    };
    let mut overridden = place.clone();
    let mut ordinary = place.clone();
    ordinary.id = own_look_place_id("ordinary-milking", day);
    assert_ne!(ordinary.id, overridden.id);
    let (first, second) = (&mut overridden, &mut ordinary);
    std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            plan_place_switches(
                &rules,
                first,
                &land,
                day,
                0,
                None,
                &crate::contracts::ContractBook::default(),
            )
            .unwrap();
        });
        let b = scope.spawn(|| {
            plan_place_switches(
                &rules,
                second,
                &land,
                day,
                0,
                None,
                &crate::contracts::ContractBook::default(),
            )
            .unwrap();
        });
        a.join().unwrap();
        b.join().unwrap();
    });
    let with_wants = overridden.buildings[0]
        .planned_move
        .clone()
        .expect("the overridden look saves its two-level milking move");
    assert_eq!(with_wants.grounds.len(), 2);
    assert_eq!(fixed_place_wants(&overridden.id), wants);
    assert!(fixed_place_wants(&ordinary.id).is_empty());
    assert_ne!(
        ordinary.buildings[0].planned_move.as_ref(),
        Some(&with_wants),
        "the ordinary look must not see the milk wants"
    );
    // Without them the same farm's look opens one milking level, not two.
    let unchanged = ordinary.buildings[0].planned_move.as_ref().expect("a plan");
    assert_eq!(
        (unchanged.target as usize, unchanged.grounds.len()),
        (milk, 1)
    );
    // The scheduled look saves its plan on the decision day...
    plan_place_switches(
        &rules,
        &mut place,
        &land,
        Date {
            year: 768,
            month: 11,
            day: 14,
            hour: 12,
        },
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let plan = place.buildings[0].planned_move.clone().expect("a plan");
    assert_eq!(plan.downsize, None);
    assert_eq!(plan.target, u32::try_from(milk).unwrap());
    assert_eq!(plan.grounds.len(), 2);
    // ...and the next 1st applies it: two milking levels and three unused units of seven.
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    run_place_switches(
        &rules,
        &mut place,
        &land,
        Date {
            year: 768,
            month: 12,
            day: 1,
            hour: 12,
        },
        &prices,
        &mut ledger,
        0,
    )
    .unwrap();
    let building = &place.buildings[0];
    assert_eq!(building.method_levels[milk], 2);
    assert_eq!(building.units, 7);
    let def = definition(&rules, building).unwrap();
    // Two herding levels and two milking levels use four of seven: the building line then reads `unused: 3`.
    assert_eq!(free_capacity(def, building).unwrap(), 3);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The two-pop staffing and herd witness compares the look with settlement."
)]
fn multi_source_settlement_matches_the_look_and_releases_net_excess() {
    let (mut rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods.truncate(2);
    let job = crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "maker".into(),
        places: 2,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    };
    def.methods[0].jobs = vec![job.clone()];
    def.methods[0].size_units = 1;
    def.methods[1] = def.methods[0].clone();
    def.methods[1].id = "processor".into();
    def.methods[1].resource = "none".into();
    def.methods[1].size_units = 2;
    def.methods[1].jobs[0].places = 1;
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.employment = vec![crate::Employment::default(); 2];
    }
    for (index, workers) in [(0, 2), (1, 1)] {
        place.pops[index].workers = workers;
        place.pops[index].employment[0] = crate::Employment {
            sex_jobs: BTreeMap::new(),
            workers,
            jobs: BTreeMap::from([("maker".into(), workers)]),
            labour: BTreeMap::new(),
        };
    }
    let farm = &mut place.buildings[0];
    farm.levels = 2;
    farm.units = 2;
    farm.method_levels = vec![2, 0];
    farm.level_records = vec![
        crate::tests::level(0, 0, Some("pasture"), 13),
        crate::tests::level(1, 0, Some("pasture"), 13),
    ]
    .into();
    farm.employment = place
        .pops
        .iter()
        .map(|pop| pop.employment[0].clone())
        .collect();
    farm.production_carries.truncate(2);
    farm.method_suitability.truncate(2);
    farm.herds = vec![0; rules.herd_species.len()];
    farm.herds[0] = 8;
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let mut exact = vec![farm.clone()];
    test_offers(def, &mut exact[0]);
    test_offers(def, &mut place.buildings[0]);
    let mut pops = place.pops.clone();
    replace_levels(
        &rules,
        &mut pops,
        &mut exact,
        def,
        0,
        &[0, 1],
        &[level_group(1, &[None])],
        768,
        5,
        &place.prices_milli,
        &crate::FarmlandQuality::uniform(1000),
        None,
        &place.waters,
        None,
    )
    .unwrap();
    let exact = exact.remove(0);
    let expected_herds =
        switching_heads_for(&rules, &exact, def, &exact.method_levels, false, None)
            .unwrap()
            .0;
    assert_eq!(
        exact
            .employment
            .iter()
            .map(|entry| entry.workers)
            .collect::<Vec<_>>(),
        vec![1, 0, 0]
    );
    let zero = Fraction::integer(0);
    let entry = MoveLook {
        level: 0,
        method: 1,
        ground: None,
        plan: Some(MovePlan {
            ore_claims: Vec::new(),
            sources: vec![0, 1],
            grounds: vec![None],
            feeders: Vec::new(),
        }),
        staying: zero.clone(),
        switching: zero.clone(),
        unpaid: zero.clone(),
        slow_start: zero.clone(),
        herd_cost: zero.clone(),
        surplus: SignedFraction::difference(&zero, &zero),
        makes_more: true,
        keeps_food: true,
    };
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, &entry, 768, 5, 1000, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].employment, exact.employment);
    assert_eq!(place.buildings[0].herds, expected_herds);
    assert_eq!(
        place.buildings[0].herds[0], 8,
        "roomless animals stay alive"
    );
}
