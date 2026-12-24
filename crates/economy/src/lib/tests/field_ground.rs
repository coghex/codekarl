//! A field yields by the quality of the ground it stands on (CK-706).

use super::*;
use crate::daily_production::TICKS_PER_UNIT;

/// Pasture of 600 and bog of 300, twice as many cells of bog: 400 on average.
pub(crate) fn pasture_and_bog() -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10), ("bog".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 6_000), ("bog".into(), 6_000)]),
        fertile_cells: 30,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10), ("bog".into(), 20)]),
        ..LandCounts::default()
    }
}

/// Rules whose only crop is oats, sown by the farm's first method and reaped in October: 700 on pasture, 500 on bog.
pub(crate) fn oats_only(annual: u64) -> Rules {
    let mut rules = level_rules();
    rules.fertility_reference_pm = 550;
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let field = &mut farm.methods[0];
    assert_eq!(field.resource, "usable_land");
    field.annual_output = BTreeMap::from([("oats".into(), annual)]);
    field.byproducts.clear();
    field.weight_byproducts.clear();
    field.score_share_pm = BTreeMap::from([("oats".into(), 1000)]);
    let mut season = vec![0; 12];
    season[9] = 1000;
    rules.seasons.insert("grain".into(), season);
    for (ground, suitability) in [("pasture", 700), ("bog", 500)] {
        let table = rules.suitability.get_mut(ground).unwrap();
        table.insert("oats".into(), suitability);
    }
    rules
}

/// One farm with a field on pasture, a field on bog and a paused field on pasture.
pub(crate) fn two_fields(annual: u64) -> (Rules, EconomyState) {
    let rules = oats_only(annual);
    let mut state = shipped_production_fixture(&level_rules());
    let mut paused = level(2, 0, Some("pasture"), 13);
    paused.paused = true;
    paused.paydays_at_pause = Some(13);
    paused.paused_month = Some((768, 9));
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("bog"), 13),
            paused,
        ],
    );
    // The paused field employs nobody.
    let place = &mut state.places[0];
    let crew = &mut place.buildings[0].employment[0];
    crew.workers = crew.workers / 3 * 2;
    crew.jobs.insert("peasant_labour".into(), crew.workers);
    place.pops[0].employment[0] = crew.clone();
    (rules, state)
}

/// A day of October at full staffing, in ticks: the season's whole harvest divided by 31.
fn day(rules: &Rules, building: &mut BuildingState, quality: &FarmlandQuality) -> u128 {
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pools = building_job_pools(definition, &working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    let oats = good_at(rules, "oats");
    let annual = definition.methods[0].annual_output["oats"];
    let factors = vec![1000; building.level_records.len()];
    let date = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 12,
    };
    let exact = daily_production::accrue_raw_pooled_exact(
        rules,
        definition,
        &mut building.clone(),
        0,
        oats,
        annual,
        false,
        quality,
        date,
        (&pools, &staffed, 1000),
        &vec![switching::Fraction::integer(1); factors.len()],
        &ck_sim::exact_ratio::ExactRatio::ZERO,
        1000,
        None,
    )
    .unwrap();
    let units = daily_production::accrue_raw_pooled(
        rules,
        definition,
        building,
        0,
        oats,
        annual,
        false,
        quality,
        date,
        (&pools, &staffed, 1000),
        &factors,
        0,
        1000,
        None,
    )
    .unwrap();
    assert_eq!(units, exact);
    u128::from(units) * TICKS_PER_UNIT + building.production_carries[0][oats]
}

fn on(rules: &Rules, ground: &str, quality: &FarmlandQuality) -> u128 {
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let field = &farm.methods[0];
    let annual = field.annual_output["oats"];
    starting_method_output(rules, farm, field, "oats", annual, Some(ground), quality).unwrap()
}

#[test]
fn the_bog_beside_a_field_takes_nothing_from_it() {
    let rules = oats_only(5_500);
    let plain = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 6_600)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        ..LandCounts::default()
    };
    let mut boggy = plain.clone();
    boggy.land_cells.insert("bog".into(), 20);
    boggy.fertility_pm.insert("bog".into(), 2_400);
    boggy.fertile_cells = 30;
    boggy.fertile_cells_by_terrain.insert("bog".into(), 20);
    assert_eq!(mean_fertility(&plain).unwrap(), 660);
    assert_eq!(mean_fertility(&boggy).unwrap(), 300);
    let mut state = shipped_production_fixture(&level_rules());
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    for land in [plain, boggy] {
        let quality = FarmlandQuality::of(&land).unwrap();
        // 5,500 × 0.7 × 660 / 550.
        assert_eq!(on(&rules, "pasture", &quality), 4_620);
        let mut farm = state.places[0].buildings[0].clone();
        assert_eq!(
            day(&rules, &mut farm, &quality) * 31,
            4_620 * TICKS_PER_UNIT
        );
    }
}

#[test]
fn a_day_sums_its_fields_each_by_its_own_ground_and_rounds_once() {
    let quality = FarmlandQuality::of(&pasture_and_bog()).unwrap();
    // 5,500 × (0.7 × 600 + 0.5 × 300) / 550 = 4,200 + 1,500; the paused field makes nothing.
    let (rules, mut state) = two_fields(5_500);
    let made = day(&rules, &mut state.places[0].buildings[0], &quality);
    assert_eq!(made * 31, 5_700 * TICKS_PER_UNIT);
    assert_eq!(on(&rules, "pasture", &quality), 4_200);
    assert_eq!(on(&rules, "bog", &quality), 1_500);

    // Five units a year do not divide evenly. Each field rounded by itself would make 558,065,454,545,454 and
    // 199,309,090,909,090 ticks, one fewer together.
    let (rules, mut state) = two_fields(5);
    let made = day(&rules, &mut state.places[0].buildings[0], &quality);
    assert_eq!(made, 757_374_545_454_545);
}

#[test]
fn the_opening_credits_each_field_with_the_work_of_its_own_ground() {
    let (rules, state) = two_fields(5_500);
    let place = &state.places[0];
    let mut buildings = place.buildings.clone();
    let quality = FarmlandQuality::of(&pasture_and_bog()).unwrap();
    seed_unpaid_work(&rules, &place.pops, &mut buildings, &quality, 10).unwrap();
    let account = |index: usize| {
        buildings[0].level_records[index].unpaid_work["oats"]
            .to_u128()
            .unwrap()
    };
    assert!(account(0) > 0);
    assert_eq!(account(0) * 1_500, account(1) * 4_200);
}

#[test]
fn a_new_field_takes_the_ground_where_it_yields_most() {
    let mut rules = oats_only(5_500);
    for (ground, suitability) in [("pasture", 700), ("forest", 300)] {
        let table = rules.suitability.get_mut(ground).unwrap();
        table.insert("oats".into(), suitability);
    }
    let field = &rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0];
    let land = |pasture: u64| LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 30), ("forest".into(), 30)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 30 * pasture), ("forest".into(), 27_000)]),
        fertile_cells: 60,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 30), ("forest".into(), 30)]),
        ..LandCounts::default()
    };
    let chosen = |left: &LandCounts, map: &LandCounts| {
        let quality = FarmlandQuality::of(map).unwrap();
        choose_terrain(&rules, field, left, 5_000, &quality)
    };
    let poor = land(300);
    assert_eq!(chosen(&poor, &poor).as_deref(), Some("forest"));
    let good = land(600);
    assert_eq!(chosen(&good, &good).as_deref(), Some("pasture"));
    // Two thirds of the pasture's room taken: what is left still yields 600.
    let mut left = good.clone();
    left.fertility_pm.insert("pasture".into(), 6_000);
    assert_eq!(chosen(&left, &good).as_deref(), Some("pasture"));
}

#[test]
fn a_ground_without_a_count_takes_the_average_of_the_place() {
    let rules = oats_only(5_500);
    let mut land = pasture_and_bog();
    land.fertile_cells_by_terrain.remove("pasture");
    let quality = FarmlandQuality::of(&land).unwrap();
    assert_eq!(quality.on(Some("pasture")), 400);
    assert_eq!(quality.on(Some("bog")), 300);
    assert_eq!(quality.on(None), 400);
    // 5,500 × 0.7 × 400 / 550, as before the change.
    assert_eq!(on(&rules, "pasture", &quality), 2_800);
    let barren = FarmlandQuality::of(&LandCounts::default()).unwrap();
    assert_eq!(barren.on(Some("pasture")), 0);
}

#[test]
fn only_fields_read_the_quality_of_the_ground() {
    let rules = shipped_rules();
    let [poor, rich] = [0, 1000].map(FarmlandQuality::uniform);
    let mut seen = std::collections::BTreeSet::new();
    let mut land = pasture_and_bog();
    land.land_cells = BTreeMap::from([
        ("pasture".into(), 9_000),
        ("bog".into(), 9_000),
        ("forest".into(), 9_000),
    ]);
    for building in &rules.buildings {
        for method in building
            .methods
            .iter()
            .filter(|m| m.resource != "usable_land")
        {
            for (good, &annual) in &method.annual_output {
                for ground in ["pasture", "bog", "forest"] {
                    let made = |quality| {
                        let ground = Some(ground);
                        starting_method_output(
                            &rules, building, method, good, annual, ground, quality,
                        )
                        .unwrap()
                    };
                    assert_eq!(made(&poor), made(&rich), "{} {good}", method.id);
                }
            }
            assert_eq!(
                choose_terrain(&rules, method, &land, 1, &poor),
                choose_terrain(&rules, method, &land, 1, &rich),
                "{}",
                method.id
            );
            seen.insert(method.resource.clone());
        }
    }
    assert!(seen.len() >= 4, "{seen:?}");
}

#[test]
fn a_save_with_fields_on_two_grounds_and_a_carry_loads() {
    use ck_sim::Canonical;
    let (rules, mut state) = two_fields(5);
    let quality = FarmlandQuality::of(&pasture_and_bog()).unwrap();
    let oats = good_at(&rules, "oats");
    day(&rules, &mut state.places[0].buildings[0], &quality);
    assert!(state.places[0].buildings[0].production_carries[0][oats] > 0);
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let farm = &loaded.places[0].buildings[0];
    assert_eq!(farm, &state.places[0].buildings[0]);
    validate_level_records(&rules, &loaded).unwrap();
}
