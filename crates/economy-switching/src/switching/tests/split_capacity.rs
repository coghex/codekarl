//! Split capacity.

use super::*;
use crate::tests::good_at;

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
