//! Upkeep forecasts.

use ck_economy::fixtures::two_producers as fixture;
use ck_economy::internal::consumption::wage_offers::business_value_at;
use ck_sim::Date;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows the structural and repair charges through insolvency."
)]
fn ck499_business_value_charges_structural_upkeep_and_one_repair_reserve() {
    use ck_economy::building_condition::RepairAmount;
    use ck_economy::building_condition::RepairIntent;
    use ck_economy::building_condition::RepairPlan;
    use ck_economy::building_condition::RepairReserveLot;
    use ck_economy::building_condition::RepairSource;
    use ck_sim::exact_ratio::ExactRatio as R;
    use num_bigint::BigInt;
    let (mut rules, mut place) = fixture(100, "oats");
    let definition = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    definition.methods[0].annual_output = BTreeMap::from([("oats".into(), 1_000_000)]);
    let straw = ck_economy::fixtures::good(&rules, "straw");
    place.buildings[0].stock[straw] = 2;
    place.buildings[0].condition.value = 100_000;
    place.pops[0].workers = place.buildings[0].employment[0].workers;
    place.pops[1].workers = 1;
    // Insolvency resolves ownership before it reads business value.
    ck_economy::resolve_owner_shares(&mut place, 0).unwrap();
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let normal_cost = ck_economy::building_condition::forecast_annual_maintenance_cost(
        &rules,
        def,
        &place.buildings[0],
        &prices,
    )
    .unwrap();
    let (no_reserve_value, reserve_value) = {
        let initial = business_value_at(
            &rules,
            &place,
            &place.buildings[0],
            0,
            &ck_economy::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        let mut bare = rules.clone();
        let cost = bare
            .building_costs
            .get_mut("farm")
            .unwrap()
            .get_mut(place.buildings[0].form.key())
            .unwrap();
        *cost = ck_economy::BuildingCost {
            work_days: cost.work_days,
            ..ck_economy::BuildingCost::default()
        };
        let bare_def = bare
            .buildings
            .iter()
            .find(|kind| kind.id == "farm")
            .unwrap();
        let bare_cost = ck_economy::building_condition::forecast_annual_maintenance_cost(
            &bare,
            bare_def,
            &place.buildings[0],
            &prices,
        )
        .unwrap();
        let bare_value = business_value_at(
            &bare,
            &place,
            &place.buildings[0],
            0,
            &ck_economy::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        let expected = u64::try_from((&normal_cost - bare_cost).to_integer()).unwrap();
        assert!(expected > 0);
        assert!(bare_value.abs_diff(initial + expected) <= 1);
        place.buildings[0].condition.repair_intent = Some(RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::new(),
            plan: None,
        });
        assert_eq!(
            business_value_at(
                &rules,
                &place,
                &place.buildings[0],
                0,
                &ck_economy::FarmlandQuality::uniform(1000),
                date
            )
            .unwrap(),
            initial
        );
        let building = &mut place.buildings[0];
        building.condition.repair_intent = Some(RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::new(),
            plan: Some(RepairPlan {
                progress: RepairAmount(R::ONE),
                work_days: RepairAmount(R::ONE),
                attended: RepairAmount(R::ZERO),
                needs: BTreeMap::from([(
                    u32::try_from(straw).unwrap(),
                    RepairAmount(R::from_signed(3, 2)),
                )]),
                source_order: vec![RepairSource::Building],
            }),
        });
        building
            .condition
            .repair_reserve
            .entry(RepairSource::Building)
            .or_default()
            .insert(
                u32::try_from(straw).unwrap(),
                RepairReserveLot::new(1500, 0, 2).unwrap(),
            );
        let charged = business_value_at(
            &rules,
            &place,
            &place.buildings[0],
            0,
            &ck_economy::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        (initial, charged)
    };
    let repair = R::new(BigInt::from(prices[straw]) * 3, 2.into());
    let reserved_cost = ck_economy::building_condition::forecast_annual_maintenance_cost(
        &rules,
        def,
        &place.buildings[0],
        &prices,
    )
    .unwrap();
    assert_eq!(reserved_cost - normal_cost, repair);
    assert_eq!(no_reserve_value - reserve_value, prices[straw] * 3 / 2);
    assert!(reserve_value > 0);
    // CK-449 reads the charged business value at the actual liquidation
    // decision, so the same debt falls on different sides of the threshold.
    let debt = reserve_value + (no_reserve_value - reserve_value) / 2;
    for (with_reserve, expected_abandoned) in [(false, false), (true, true)] {
        let mut candidate = place.clone();
        if !with_reserve {
            candidate.buildings[0].condition.repair_intent = None;
            candidate.buildings[0].condition.repair_reserve.clear();
        }
        candidate.buildings[0].wage_arrears.insert(1, debt);
        let live_value = business_value_at(
            &rules,
            &candidate,
            &candidate.buildings[0],
            0,
            &ck_economy::FarmlandQuality::uniform(1000),
            date,
        )
        .unwrap();
        assert_eq!(
            live_value < debt,
            expected_abandoned,
            "charged business value {live_value}, debt {debt}"
        );
        let locks = ck_economy::contracts::PlaceEstateLocks::snapshot(
            &candidate,
            &ck_economy::contracts::ContractBook::default(),
        )
        .unwrap();
        let mut ledger = ck_economy::PlaceProductionLedger::new(
            &candidate.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        crate::internal::liquidate_insolvent_with_locks(
            &rules,
            &mut candidate,
            0,
            &ck_economy::FarmlandQuality::uniform(1000),
            &mut ledger,
            date,
            &locks,
        )
        .unwrap();
        assert_eq!(candidate.buildings[0].abandoned, expected_abandoned);
    }
}
