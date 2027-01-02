//! First-year and seasonal lumber camp production.

use super::*;
use ck_economy_opening::internal::{FreeGround, StartDemand, place_camp};
use ck_economy_production::internal::opening::{BuildingAssignment, camp_building};

/// The shipped rules on flat pasture, as the production fixture needs them.
fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    flatten_pasture(&mut rules);
    rules
}

fn camp_row(levels: u32, owner_type: &str) -> CampStart {
    CampStart {
        levels,
        owner_type: owner_type.to_owned(),
    }
}

fn forest(cells: u32) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("forest".to_owned(), cells)]),
        ..LandCounts::default()
    }
}

/// Places `levels` of one camp on `land` at a fixture place, with the given budget.
fn place(
    rules: &Rules,
    land: &mut LandCounts,
    levels: u32,
    demand: &mut StartDemand,
    budget: Option<&mut ck_economy::internal::opening::land_claims::LandBudget>,
) -> Result<BuildingAssignment, DataError> {
    place_camp(
        rules,
        "fort",
        0,
        &camp_row(levels, "peasant"),
        land,
        &mut 0,
        demand,
        &FarmlandQuality::uniform(1000),
        budget,
        &mut FreeGround::default(),
        (768, 10),
    )
}

/// Equal staffing gives the camp and the former farm method the same annual hardwood rate and in-season and out-of-season daily output.
#[test]
fn a_camp_level_makes_the_first_year_hardwood_of_the_farm_level_it_replaces() {
    let mut rules = shipped();
    with_farm_wood(&mut rules);
    let wood = rules.goods.iter().position(|g| g.id == "hardwood").unwrap();
    let hemp = rules.goods.iter().position(|g| g.id == "hemp").unwrap();
    let days = |camp: bool| {
        let mut state = shipped_production_fixture(&rules);
        let building = if camp {
            let mut land = forest(4);
            let assignment = place(
                &rules,
                &mut land,
                1,
                &mut StartDemand::fixture(&rules, 0, 100_000_000),
                None,
            )
            .unwrap();
            let mut camp = camp_building(&rules, 3, assignment, "peasant").unwrap();
            camp.employment[0] = Employment {
                sex_jobs: BTreeMap::new(),
                jobs: BTreeMap::from([("fellers".to_owned(), 10)]),
                workers: 10,
                labour: BTreeMap::new(),
            };
            camp
        } else {
            let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
            let method = farm
                .methods
                .iter()
                .position(|m| m.id == "woodcutting")
                .unwrap();
            let mut building = state.places[0].buildings[0].clone();
            building.levels = 1;
            building.units = 5;
            building.level_records.truncate(1);
            building.level_records[0].method = u32::try_from(method).unwrap();
            building.level_records[0].ground = Some("forest".to_owned());
            building.level_records[0].paydays = MATURE_PAYDAYS;
            building.method_levels = vec![0; farm.methods.len()];
            building.method_levels[method] = 1;
            building
        };
        let mut building = building;
        building.stock[wood] = 10_000;
        building.stock[hemp] = 10_000;
        let entry = building.employment[0].clone();
        state.places[0].pops[0].employment[0] = entry;
        state.places[0].buildings[0] = building;
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        [12, 6]
            .into_iter()
            .map(|month| {
                let date = Date {
                    year: 768,
                    month,
                    day: 15,
                    hour: 12,
                };
                run_daily_economy(&rules, &mut state.clone(), date)
                    .unwrap()
                    .produced[wood]
            })
            .collect::<Vec<_>>()
    };
    let camp = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let camp_method = camp.methods.iter().find(|m| m.id == "woodcutting").unwrap();
    let farm_method = farm.methods.iter().find(|m| m.id == "woodcutting").unwrap();
    let camp_annual = camp_method.annual_output["hardwood"];
    let farm_annual = farm_method.annual_output["hardwood"];
    assert_eq!(camp_annual, farm_annual);
    assert_eq!(camp_annual, 12_000);
    assert_eq!(
        rules.seasons["hardwood"]
            .iter()
            .map(|&x| u64::from(x))
            .sum::<u64>(),
        1000
    );
    let (camp, farm) = (days(true), days(false));
    assert_eq!(
        camp, farm,
        "equal staffing has equal in- and out-of-season daily output"
    );
    assert!(camp[0] > 0);
    assert_eq!(camp[1], 0);
}

/// One daily step of a camp level with ten staffed fellers (CK-498 section 4): December makes 96 whole hardwood loads and 24 faggots,
/// with fractional output carried and no tools opened from stock; an out-of-season June day makes none.
#[test]
fn a_camp_level_makes_daily_hardwood_and_faggots_in_season_and_none_out_of_it() {
    let rules = shipped();
    let (wood, brush) = (
        rules.goods.iter().position(|g| g.id == "hardwood").unwrap(),
        rules
            .goods
            .iter()
            .position(|g| g.id == "brushwood")
            .unwrap(),
    );
    let day = |month: u8| {
        let mut state = shipped_production_fixture(&rules);
        let mut land = forest(4);
        let assignment = place(
            &rules,
            &mut land,
            1,
            &mut StartDemand::fixture(&rules, 0, 100_000_000),
            None,
        )
        .unwrap();
        let mut camp = camp_building(&rules, 3, assignment, "peasant").unwrap();
        camp.recipe_state
            .pantry_milli
            .insert("iron_tools".into(), 1000);
        camp.employment[0] = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("fellers".to_owned(), 10)]),
            workers: 10,
            labour: BTreeMap::new(),
        };
        state.places[0].pops[0].employment[0] = camp.employment[0].clone();
        state.places[0].buildings[0] = camp;
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let date = Date {
            year: 768,
            month,
            day: 15,
            hour: 12,
        };
        let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
        (
            ledger.produced[wood],
            ledger.produced[brush],
            ledger.recipe_inputs_opened[wood],
        )
    };
    assert_eq!(day(12), (96, 24, 0));
    assert_eq!(day(6), (0, 0, 0));
}

/// CK-499 draws tools before today's raw output: neither annual nor by-product hardwood is withheld as tools.
#[test]
fn a_method_does_not_withhold_todays_hardwood_for_tools() {
    let wood = shipped()
        .goods
        .iter()
        .position(|g| g.id == "hardwood")
        .unwrap();
    let december = |annual: bool| {
        let mut rules = shipped();
        with_farm_wood(&mut rules);
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        let method = farm
            .methods
            .iter()
            .position(|m| m.id == "woodcutting")
            .unwrap();
        // Another name, and the hardwood either as the annual output or as a by-product only.
        farm.methods[method].id = "felling".to_owned();
        if !annual {
            farm.methods[method].annual_output = BTreeMap::from([("peat".to_owned(), 4000)]);
            farm.methods[method].score_share_pm = BTreeMap::from([("peat".to_owned(), 1000)]);
            farm.methods[method].made_by = BTreeMap::new();
            farm.methods[method].byproducts = BTreeMap::from([("hardwood".to_owned(), 12_000)]);
        }
        let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let mut state = shipped_production_fixture(&rules);
        let building = &mut state.places[0].buildings[0];
        building.levels = 1;
        building.level_records.truncate(1);
        building.level_records[0].method = u32::try_from(method).unwrap();
        building.level_records[0].ground = Some("forest".to_owned());
        building.level_records[0].paydays = MATURE_PAYDAYS;
        building.method_levels = vec![0; farm.methods.len()];
        building.method_levels[method] = 1;
        building.stock[wood] = 10_000;
        building
            .recipe_state
            .pantry_milli
            .insert("iron_tools".into(), 1000);
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let date = Date {
            year: 768,
            month: 12,
            day: 15,
            hour: 12,
        };
        let produced = run_daily_economy(&rules, &mut state, date)
            .unwrap()
            .produced[wood];
        u128::from(produced) * daily_production::TICKS_PER_UNIT
            + state.places[0].buildings[0].production_carries[method][wood]
    };
    let annual = december(true);
    let byproduct = december(false);
    assert!(annual > 0);
    assert_eq!(
        annual, byproduct,
        "neither output lot supplies today's tools"
    );
}
