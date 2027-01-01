//! Monthly upkeep's atomic and caller-owned forecast boundaries.
use super::*;

struct Fixture {
    rules: Rules,
    building: BuildingState,
    prices: Vec<u64>,
    needs: Vec<Need>,
    gross: [ExactRatio; 2],
    iron: usize,
    stone: usize,
    wood: usize,
}

fn fixture() -> Fixture {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    place.buildings[farm].method_levels[0] = 2;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut prices = vec![100_000; rules.goods.len()];
    prices[iron] = 14_000;
    prices[stone] = 1500;
    prices[wood] = 1500;
    let mut building = place.buildings.remove(farm);
    building.stock[iron] = 1;
    building.stock[stone] = 1;
    building.stock[wood] = 1;
    building
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(stone).unwrap(),
            crate::building_condition::RepairReserveLot::new(1000, 0, 1).unwrap(),
        );
    let key = u32::try_from(wood).unwrap();
    building.recipe_state.stock_spoilage.set(key, 250_000);
    building.recipe_state.communal_spoilage.set(key, 250_000);
    building.recipe_state.pantry_spoilage.set(key, 250_000);
    building
        .monthly_make
        .insert(u32::try_from(iron).unwrap(), 1);
    let needs = (0..2)
        .map(|level| Need {
            level,
            class: "tools".into(),
            amount: ExactRatio::from_signed(1, 2),
        })
        .collect();
    let gross = [ExactRatio::from(30_000), ExactRatio::from(10_000)];
    Fixture {
        rules,
        building,
        prices,
        needs,
        gross,
        iron,
        stone,
        wood,
    }
}

fn snapshot(building: &BuildingState, factors: &[ExactRatio], costs: &[ExactRatio]) -> u64 {
    ck_sim::fnv1a(format!("{building:?}\n{factors:?}\n{costs:?}").as_bytes())
}

#[test]
fn ck625_atomic_two_months_keep_opened_tool_and_protected_stock() {
    let f = fixture();
    let mut building = f.building.clone();
    for month in 0..2 {
        let result = forecast_month_upkeep(
            &f.rules,
            &f.prices,
            &mut building,
            &f.needs,
            &f.gross,
            &idle(),
            1,
        )
        .unwrap();
        assert_eq!(
            (
                building.stock[f.iron],
                building.stock[f.stone],
                building.stock[f.wood]
            ),
            (0, 1, 1)
        );
        let key = u32::try_from(f.wood).unwrap();
        assert_eq!(building.recipe_state.stock_spoilage.get(key), 0);
        assert_eq!(building.recipe_state.communal_spoilage.get(key), 0);
        assert_eq!(building.recipe_state.pantry_spoilage.get(key), 0);
        assert_eq!(
            building
                .monthly_make
                .get(&u32::try_from(f.iron).unwrap())
                .copied()
                .unwrap_or(0),
            0
        );
        assert_eq!(
            building.condition.repair_reserve,
            f.building.condition.repair_reserve
        );
        if month == 0 {
            assert_eq!(result.factors, vec![ExactRatio::ONE; 2]);
            assert_eq!(
                result.costs.iter().cloned().sum::<ExactRatio>(),
                ExactRatio::from(14_000)
            );
        } else {
            assert_eq!(result.factors, vec![ExactRatio::from_signed(1, 2); 2]);
            assert_eq!(
                result.costs.iter().cloned().sum::<ExactRatio>(),
                ExactRatio::ZERO
            );
        }
        // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
        assert_eq!(
            snapshot(&building, &result.factors, &result.costs),
            // CK-724 adds a good, tallow, to every list kept by good.
            // CK-802 adds two more, bone and sheepskins.
            // CK-809 gives farms and three other kinds one more method, boiled bones.
            // CK-812 adds three, flax, woollen cloth and leather.
            // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
            // CK-778 adds `local_tools` to each building's state. Nothing else moves.
            // CK-820 adds a good, soap.
            // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
            // CK-877 adds three, oatmeal, barley flour and husks.
            [6_417_287_061_026_522_649, 16_267_272_620_205_086_075][month]
        );
    }
}

#[test]
fn ck625_atomic_forecast_rejects_bad_late_make_without_mutating() {
    let f = fixture();
    let mut building = f.building.clone();
    building.monthly_make.insert(u32::MAX, 1);
    let before = building.clone();
    let error = forecast_month_upkeep(
        &f.rules,
        &f.prices,
        &mut building,
        &f.needs,
        &f.gross,
        &idle(),
        1,
    )
    .err()
    .expect("bad monthly make must fail");
    assert_eq!(
        error,
        missing_data("upkeep.forecast".into(), "invalid repair hold")
    );
    assert_eq!(building, before);
    let early = forecast_month_upkeep(
        &f.rules,
        &f.prices,
        &mut building,
        &f.needs,
        &[],
        &idle(),
        1,
    )
    .err()
    .expect("bad gross dimensions must fail first");
    assert_eq!(
        early,
        missing_data("upkeep.forecast".into(), "invalid monthly allocation")
    );
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(building, before);
}

#[test]
fn ck625_disposable_two_months_match_atomic_complete_state() {
    let f = fixture();
    let mut atomic = f.building.clone();
    let mut direct = f.building.clone();
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-809 gives farms and three other kinds one more method, boiled bones.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
    // CK-778 adds `local_tools` to each building's state. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    // CK-877 adds three, oatmeal, barley flour and husks.
    for expected in [6_417_287_061_026_522_649, 16_267_272_620_205_086_075] {
        let staged = forecast_month_upkeep(
            &f.rules,
            &f.prices,
            &mut atomic,
            &f.needs,
            &f.gross,
            &idle(),
            1,
        )
        .unwrap();
        let owned = forecast_month_upkeep_disposable(
            &f.rules,
            &f.prices,
            &mut direct,
            &f.needs,
            &f.gross,
            &idle(),
            1,
        )
        .unwrap();
        assert_eq!(atomic, direct);
        assert_eq!(staged.factors, owned.factors);
        assert_eq!(staged.costs, owned.costs);
        assert_eq!(snapshot(&direct, &owned.factors, &owned.costs), expected);
    }
}

#[test]
fn ck625_disposable_late_failure_has_same_error_and_dirties_only_private_input() {
    let f = fixture();
    let mut atomic = f.building.clone();
    atomic.monthly_make.insert(u32::MAX, 1);
    let before = atomic.clone();
    let mut direct = before.clone();
    let early = forecast_month_upkeep_disposable(
        &f.rules,
        &f.prices,
        &mut direct,
        &f.needs,
        &[],
        &idle(),
        1,
    )
    .err()
    .expect("bad gross dimensions");
    assert_eq!(
        early,
        missing_data("upkeep.forecast".into(), "invalid monthly allocation")
    );
    assert_eq!(direct, before);
    let staged_error = forecast_month_upkeep(
        &f.rules,
        &f.prices,
        &mut atomic,
        &f.needs,
        &f.gross,
        &idle(),
        1,
    )
    .err()
    .expect("bad monthly make");
    let direct_error = forecast_month_upkeep_disposable(
        &f.rules,
        &f.prices,
        &mut direct,
        &f.needs,
        &f.gross,
        &idle(),
        1,
    )
    .err()
    .expect("bad monthly make");
    assert_eq!(staged_error, direct_error);
    assert_eq!(
        direct_error,
        missing_data("upkeep.forecast".into(), "invalid repair hold")
    );
    assert_eq!(atomic, before);
    assert_ne!(direct, before);
    let key = u32::try_from(f.wood).unwrap();
    assert_eq!(before.recipe_state.pantry_spoilage.get(key), 250_000);
    assert_eq!(direct.recipe_state.stock_spoilage.get(key), 0);
    assert_eq!(direct.recipe_state.communal_spoilage.get(key), 0);
    assert_eq!(direct.recipe_state.pantry_spoilage.get(key), 0);
}
