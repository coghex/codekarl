//! Payment dates, due order, transfers, and arrears.

use super::*;

#[test]
fn older_due_contract_takes_stock_first_and_the_newer_records_arrears() {
    use std::collections::BTreeMap;
    #[derive(Clone)]
    struct Wallets(BTreeMap<u64, u64>);
    impl SettlementHost for Wallets {
        fn transfer(
            &mut self,
            payer: u64,
            receiver: u64,
            _: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let balance = self.0.get_mut(&payer).ok_or("payer missing")?;
            let paid = (*balance).min(requested);
            *balance -= paid;
            *self.0.entry(receiver).or_default() += paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    let oats = Resource::Good(0);
    let contract = |receiver| Contract {
        kind: "fixture".into(),
        parties: [1, receiver],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term: BTreeMap::from([(
                oats,
                TermItem {
                    base_millionths: 10_000_000,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            )])
            .into(),
            principal: OrderedBundle::default(),
            rate_pm: 1000,
            term_due_once: false,
        }],
    };
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    assert_eq!(book.insert(contract(2)), Some(1));
    assert_eq!(book.insert(contract(3)), Some(2));
    let mut wallets = Wallets(BTreeMap::from([(1, 12)]));
    assert!(
        book.pay_due(&mut wallets, date(768, 11, 1))
            .unwrap()
            .is_empty()
    );
    assert_eq!((wallets.0[&1], wallets.0[&2], wallets.0[&3]), (0, 10, 2));
    assert_eq!(book.records[&2].directions[0].term[&oats].arrears, 8);
    assert_eq!(book.credit[&1].value(), 460);
    assert_eq!(
        book.years[&1],
        CleanYear {
            owed: true,
            short: true
        }
    );
    assert!(
        book.pay_due(&mut wallets, date(768, 11, 1))
            .unwrap()
            .is_empty()
    );
    assert_eq!((wallets.0[&2], wallets.0[&3]), (10, 2));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares stage transfers, prices and food history together."
)]
fn live_world_due_transfer_admits_a_good_without_changing_culture_ledgers() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut payer = crate::fixtures::place(&rules, 1);
    payer.id = "payer".into();
    payer.pops[0].id = 11;
    payer.pops[0].stock[oats] = 10;
    let mut receiver = crate::fixtures::place(&rules, 1);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    receiver.pops[0].stock[oats] = 0;
    let culture = payer.pops[0].culture.clone();
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut state = crate::fixtures::world(vec![payer, receiver]);
    state.culture_goods.insert(
        culture,
        crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        ),
    );
    let ledgers = state.culture_goods.clone();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let mut book = ContractBook::default();
    book.credit.insert(11, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "fixture".into(),
        parties: [11, 22],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term: BTreeMap::from([(
                resource,
                TermItem {
                    base_millionths: 10_000_000,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            )])
            .into(),
            principal: OrderedBundle::default(),
            rate_pm: 1000,
            term_due_once: false,
        }],
    })
    .unwrap();
    let now = GameTime::from_date(date(768, 11, 1)).unwrap().hours();
    let mut noon = state.clone();
    noon.contracts = book.clone();
    let segments =
        run_noon_stage_traced(&rules, &mut noon, date(768, 11, 1), &BTreeMap::new(), now).unwrap();
    assert_eq!(segments[0].left["contract payments"][oats], 10);
    assert_eq!(segments[1].entered["contract receipts"][oats], 10);
    assert!(
        segments
            .iter()
            .all(crate::daily_ledger::Segment::reconciles)
    );
    assert_eq!(
        (
            noon.places[0].pops[0].stock[oats],
            noon.places[1].pops[0].stock[oats]
        ),
        (0, 10)
    );
    assert_eq!(noon.culture_goods, ledgers);
    let mut assets = WorldAssets::new(&rules, &state, &book, now).unwrap();
    assert_eq!(assets.can_receive_good(22, oats, 10), Some(true));
    assert!(assets.substitutable().contains(&resource));
    assert_eq!(assets.available(11, resource), Ok(10));
    assert_eq!(assets.available(11, resource), Ok(10));
    assert_eq!(assets.state.places[0].pops[0].stock[oats], 10);
    let payer_history = assets.state.places[0].pops[0]
        .consumption
        .food_history
        .expected_kcal();
    let receiver_history = assets.state.places[1].pops[0]
        .consumption
        .food_history
        .expected_kcal();
    assert!(
        book.pay_due(&mut assets, date(768, 11, 1))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        (
            assets.state.places[0].pops[0].stock[oats],
            assets.state.places[1].pops[0].stock[oats]
        ),
        (0, 10)
    );
    assert_eq!(assets.state.culture_goods, ledgers);
    assert_eq!(
        assets.state.places[0].pops[0]
            .consumption
            .food_history
            .expected_kcal(),
        payer_history
    );
    assert_eq!(
        assets.state.places[1].pops[0]
            .consumption
            .food_history
            .expected_kcal(),
        receiver_history + 10 * u128::from(rules.goods[oats].kcal)
    );
    assert_eq!(
        assets.state.places[1]
            .market
            .price(u32::try_from(oats).unwrap()),
        Some(rules.goods[oats].base_price * 1000)
    );
}

#[test]
fn noon_day_loop_runs_due_contracts_once() {
    let mut rules = crate::fixtures::rules();
    let wood = crate::fixtures::good(&rules, "hemp");
    rules.goods[wood].pop_limit_milli = 100_000;
    let mut payer = crate::fixtures::place(&rules, 1);
    payer.id = "payer".into();
    payer.pops[0].id = 11;
    payer.pops[0].stock[wood] = 10;
    let mut receiver = crate::fixtures::place(&rules, 1);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    receiver.pops[0].stock[wood] = 0;
    let mut state = crate::fixtures::world(vec![payer, receiver]);
    state.contracts.credit.insert(11, Credit::new(500).unwrap());
    state.contracts.credit.insert(22, Credit::new(500).unwrap());
    let resource = Resource::Good(u32::try_from(wood).unwrap());
    state
        .contracts
        .insert(Contract {
            kind: "loan".into(),
            parties: [11, 22],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 2), Period::Days(31), Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term: std::collections::BTreeMap::from([(
                    resource,
                    TermItem {
                        base_millionths: 10_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
    crate::run_daily_economy(&rules, &mut state, date(768, 2, 2)).unwrap();
    assert_eq!(
        (
            state.places[0].pops[0].stock[wood],
            state.places[1].pops[0].stock[wood]
        ),
        (0, 10)
    );
    assert_eq!(state.contracts.records[&1].schedule.paid, 1);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn due_receipt_overflow_never_becomes_arrears() {
    use std::collections::BTreeMap;
    let mut rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    rules.goods[oats].pop_limit_milli = 1000;
    let mut payer = crate::fixtures::place(&rules, 1);
    payer.id = "payer".into();
    payer.pops[0].id = 11;
    payer.pops[0].stock[oats] = 10;
    let mut receiver = crate::fixtures::place(&rules, 2);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    receiver.pops[1].id = 33;
    let people = receiver.pops[0].workers + receiver.pops[0].dependents;
    receiver.pops[0].stock[oats] = people - 3;
    receiver.pops[1].stock[oats] = 0;
    let state = crate::fixtures::world(vec![payer, receiver]);
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let mut book = ContractBook::default();
    for id in [11, 22, 33] {
        book.credit.insert(id, Credit::new(500).unwrap());
    }
    book.insert(Contract {
        kind: "fixture".into(),
        parties: [11, 22],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term: BTreeMap::from([(
                resource,
                TermItem {
                    base_millionths: 10_000_000,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            )])
            .into(),
            principal: OrderedBundle::default(),
            rate_pm: 1000,
            term_due_once: false,
        }],
    })
    .unwrap();
    let now = GameTime::from_date(date(768, 11, 1)).unwrap().hours();
    let assets = WorldAssets::new(&rules, &state, &book, now).unwrap();
    assert_eq!(assets.can_receive_good(22, oats, 10), Some(false));
    // When even the overflow recipient is full, the place ledger names
    // the lost part while the payment itself remains fully settled.
    let mut full = state.clone();
    full.places[1].pops[1].stock[oats] =
        full.places[1].pops[1].workers + full.places[1].pops[1].dependents;
    full.contracts = book.clone();
    let segments =
        run_noon_stage_traced(&rules, &mut full, date(768, 11, 1), &BTreeMap::new(), now).unwrap();
    assert_eq!(segments[0].left["contract payments"][oats], 10);
    assert_eq!(segments[1].entered["contract receipts"][oats], 10);
    assert_eq!(segments[1].left["contract overflow lost"][oats], 7);
    assert!(
        segments
            .iter()
            .all(crate::daily_ledger::Segment::reconciles)
    );
    assert_eq!(
        full.contracts.records[&1].directions[0].term[&resource].arrears,
        0
    );
    let payer_out = state.places[0].pops[0]
        .consumption
        .food_out_history
        .expected_kcal();
    let receiver_in = state.places[1].pops[0]
        .consumption
        .food_history
        .expected_kcal();
    let alms_in = state.places[1].pops[1]
        .consumption
        .food_history
        .expected_kcal();
    let mut noon = state.clone();
    noon.contracts = book.clone();
    run_noon_stage(&rules, &mut noon, date(768, 11, 1), &BTreeMap::new(), now).unwrap();
    let item = noon.contracts.records[&1].directions[0]
        .term
        .get(resource)
        .unwrap()
        .clone();
    let r = &noon.places[1];
    assert_eq!(item.arrears, 0);
    assert_eq!(noon.contracts.credit[&11].value(), 500);
    assert_eq!(noon.places[0].pops[0].stock[oats], 0);
    assert_eq!(r.pops[0].stock[oats], people);
    assert_eq!(r.pops[1].stock[oats], 7);
    assert_eq!(r.counters.current.losses, 0);
    assert_eq!(
        noon.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal()
            - payer_out,
        406_000
    );
    assert_eq!(
        r.pops[0].consumption.food_history.expected_kcal() - receiver_in,
        121_800
    );
    assert_eq!(
        r.pops[1].consumption.food_history.expected_kcal() - alms_in,
        284_200
    );
}

#[test]
fn schedule_end_date_and_elapsed_periods_follow_due_dates() {
    let nov_nine = date(767, 11, 9);
    let finite = Schedule::new(nov_nine, Period::Monthly, Some(84)).unwrap();
    assert_eq!(finite.end_date(date(763, 3, 1)), Some(date(770, 3, 1)));
    assert_eq!(finite.elapsed_periods(nov_nine, date(767, 12, 10)), 0);
    assert_eq!(finite.elapsed_periods(nov_nine, date(768, 1, 1)), 1);
    assert_eq!(finite.elapsed_periods(nov_nine, date(768, 1, 31)), 1);
    assert_eq!(finite.elapsed_periods(nov_nine, date(768, 2, 1)), 2);
    let open_ended = Schedule::new(nov_nine, Period::Monthly, None).unwrap();
    assert_eq!(open_ended.end_date(nov_nine), None);
    assert_eq!(open_ended.elapsed_periods(nov_nine, date(768, 2, 1)), 2);
}
