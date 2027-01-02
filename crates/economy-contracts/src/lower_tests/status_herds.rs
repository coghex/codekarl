//! The reserve that standing keeps in a herd, after an estate has paid.

use std::collections::BTreeMap;

use ck_economy::{fractions::Fraction as F, status::Snapshot};

#[test]
fn estate_settlement_rebuilds_the_reserve_after_full_or_partial_collection() {
    use crate::contracts::{
        Contract, ContractBook, Direction, OrderedBundle, Period, Resource, Schedule,
    };
    let mut rules = crate::fixtures::herd_rules();
    crate::tests::flatten_pasture(&mut rules);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].head_per_herder = 25;
    let farm_kind = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[farm_kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 25;
    let mut source = crate::fixtures::place(&rules, 2);
    source.id = "estate".into();
    source.pops[0].id = 1;
    source.pops[1].id = 2;
    let farm = crate::swap_tests::cattle_farm(&rules, &mut source, 22, &[(0, 1), (1, 1)]);
    source.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(10)), None],
    });
    let mut book = ContractBook::default();
    book.capture_estate(&source, 1).unwrap();
    source.pops[1].workers = 0;
    source.pops[1].dependents = 0;
    source.buildings[farm].herds[cattle] = 20; // two live morning commitments
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "creditor".into();
    destination.pops[0].id = 3;
    let creditor = crate::swap_tests::cattle_farm(&rules, &mut destination, 0, &[(0, 1)]);
    let world = crate::fixtures::world(vec![source, destination]);
    for paid in [11, 4] {
        let mut state = world.clone();
        let mut held = book.clone();
        let due = Resource::Herd(u32::try_from(cattle).unwrap());
        held.insert(Contract {
            kind: "loan".into(),
            parties: [2, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(
                ck_sim::Date {
                    year: 768,
                    month: 1,
                    day: 1,
                    hour: 0,
                },
                Period::Monthly,
                Some(12),
            )
            .unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: BTreeMap::from([(due, paid)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        crate::contracts::settle_held_contracts(&rules, &mut state, &mut held, 0).unwrap();
        crate::contracts::release_settled_estates(&rules, &mut state, &mut held).unwrap();
        assert_eq!(state.places[0].buildings[farm].herds[cattle], 20 - paid);
        assert_eq!(state.places[1].buildings[creditor].herds[cattle], paid);
        let plan = crate::status::herd_plan(&rules, &state.places[0], &held, None).unwrap();
        assert_eq!(plan.reserve[farm][cattle], if paid == 11 { 9 } else { 10 });
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let locks = crate::contracts::PlaceEstateLocks::default();
        let supply = locks.supply_view(&state.places[0], &rules).unwrap();
        let cattle_good = rules.goods.iter().position(|g| g.id == "cattle").unwrap();
        let sells = ck_economy_consumption::internal::market::building_market_sells_with_status(
            &rules,
            &state.places[0],
            &supply,
            &prices,
            &locks,
        )
        .unwrap();
        assert_eq!(sells[farm][cattle_good], 0);
    }
}
