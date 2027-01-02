//! Assets protected from draws, from cargo to repair earmarks.

use crate::{
    contracts::{
        Contract, ContractBook, Credit, Direction, OrderedBundle, Period, PlaceEstateLocks,
        Resource, Schedule,
    },
    fixtures::noon as date,
};
use ck_economy::internal::market_tests::apply_estate_capture;
use ck_economy_contracts::contracts::run_noon_stage;

#[test]
fn ck499_estate_displaces_repair_backing_before_both_order_books() {
    use crate::building_condition::{RepairAmount, RepairIntent, RepairReserveLot, RepairSource};
    let rules = crate::fixtures::shipped();
    let straw = ck_economy::fixtures::good(&rules, "straw");
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let good = u32::try_from(straw).unwrap();
    let mut place = crate::fixtures::place(&rules, 3);
    for (pop, id) in place.pops.iter_mut().zip([42, 99, 101]) {
        pop.id = id;
    }
    place.pops[1].stock[oats] = 1_000_000;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    crate::swap_tests::own(&mut place, farm, 0, 8);
    crate::swap_tests::own(&mut place, farm, 1, 2);
    place.buildings[farm].stock[straw] = 35;
    place.buildings[farm].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::from([(
            "straw".into(),
            RepairAmount(ck_sim::exact_ratio::ExactRatio::from(12)),
        )]),
        plan: None,
    });
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(good, RepairReserveLot::new(12_000, 0, 12).unwrap());
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    apply_estate_capture(&mut place, &book, 42).unwrap();
    assert_eq!(
        book.estates[&42].buildings[&u32::try_from(farm).unwrap()][&Resource::Good(good)],
        28
    );
    let lot = &place.buildings[farm].condition.repair_reserve[&RepairSource::Building][&good];
    assert_eq!((lot.earmarked_units, lot.reserved_milli), (7, 7000));
    let read_books = |place: &crate::PlaceState, book: &ContractBook| {
        let locks = PlaceEstateLocks::snapshot(place, book).unwrap();
        let supply = locks.supply_view(place, &rules).unwrap();
        let price =
            crate::daily_market_orders_with_views(&rules, place, &supply, None, Some(&locks))
                .unwrap();
        let noon = crate::swap::PlaceMarketSnapshot::new(&rules, place, None, &locks).unwrap();
        let funded = noon.funded_orders().iter().flatten().filter_map(|row| {
            matches!(row.destination, crate::budget::Destination::BuildingInput { building, good } if building == farm && good == straw).then_some(row.funded)
        }).sum::<u128>();
        (price.buy_units[straw], funded)
    };
    assert_eq!(read_books(&place, &book), (0, 0));
    let resource = Resource::Good(good);
    book.credit.insert(101, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [42, 101],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(resource, 28)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut world = crate::fixtures::world(vec![place]);
    world.contracts = book;
    run_noon_stage(
        &rules,
        &mut world,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert_eq!(world.places[0].buildings[farm].stock[straw], 7);
    assert_eq!(read_books(&world.places[0], &world.contracts), (28, 28));
}
