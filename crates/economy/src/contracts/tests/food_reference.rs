//! Contract rewards and saved monthly food references.

use super::*;

#[test]
fn completion_reward_scales_with_value_people_and_month_food_cost() {
    let reference = FoodReference {
        price_milli: 6_000,
        kcal: 72_000,
    };
    for (given, people, expected) in [
        (10, 30, 1),
        (90, 30, 10),
        (400, 30, 20),
        (10, 56, 0),
        (1, 30, 0),
    ] {
        assert_eq!(
            completion_reward(given * 1_000_000_000, people, reference),
            Some(expected)
        );
    }
    assert_eq!(completion_reward(u128::MAX, 1, reference), Some(20));
    assert_eq!(completion_reward(0, 30, reference), Some(0));
    assert_eq!(completion_reward(100, 0, reference), Some(0));
    assert_eq!(
        (0..100)
            .map(|_| completion_reward(1_000_000_000, 30, reference).unwrap())
            .sum::<u16>(),
        0
    );
}

#[test]
fn rules_without_caloric_food_refuse_the_missing_reference() {
    let mut rules = crate::fixtures::rules();
    for good in &mut rules.goods {
        good.kcal = 0;
    }
    let error = rules.validate("fixture").unwrap_err();
    assert_eq!(error.entry, "goods.food_reference");
    assert!(error.problem.contains("kcal-positive"));
}

#[test]
fn due_payment_value_survives_reload_and_uses_month_reference_at_completion() {
    #[derive(Clone)]
    struct Wallet(u64);
    impl SettlementHost for Wallet {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            _: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let paid = requested.min(self.0);
            self.0 -= paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(10_000_000_000)
        }
    }
    impl CloseoutHost for Wallet {
        fn substitutable(&self) -> Vec<Resource> {
            vec![Resource::Good(0)]
        }
        fn available(&self, _: u64, _: Resource) -> Result<u64, &'static str> {
            Ok(self.0)
        }
        fn completion_context(&self, _: u64) -> Result<Option<(u64, FoodReference)>, &'static str> {
            Ok(Some((
                30,
                FoodReference {
                    price_milli: 6_000,
                    kcal: 72_000,
                },
            )))
        }
    }
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "fixture".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(1)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            term: std::collections::BTreeMap::from([(
                Resource::Good(0),
                TermItem {
                    base_millionths: 9_000_000,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            )])
            .into(),
            rate_pm: 1000,
            term_due_once: false,
        }],
    })
    .unwrap();
    let mut wallet = Wallet(9);
    let closing = settlement_book::pay_due(&mut book, &mut wallet, date(768, 11, 1)).unwrap();
    assert_eq!(book.records[&1].directions[0].given_value, 90_000_000_000);
    let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    settlement_book::close_records(&mut book, &mut wallet, date(768, 11, 1), &closing, 10, 12)
        .unwrap();
    assert_eq!(book.credit[&1].value(), 510);
}

#[test]
fn saved_month_food_reference_survives_market_exit_reload_and_reentry() {
    let mut rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    for good in &mut rules.goods {
        good.kcal = 0;
    }
    rules.goods[oats].kcal = 72_000;
    rules.goods[oats].base_price = 12;
    let mut payer = crate::fixtures::place(&rules, 1);
    payer.id = "payer".into();
    payer.pops[0].id = 11;
    payer.pops[0].workers = 30;
    payer.pops[0].dependents = 0;
    payer.pops[0].stock[oats] = 9;
    payer.month_food_reference = Some(FoodReference {
        price_milli: 6_000,
        kcal: 72_000,
    });
    let mut receiver = crate::fixtures::place(&rules, 1);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let mut state = crate::fixtures::world(vec![payer, receiver]);
    state.contracts.credit.insert(11, Credit::new(500).unwrap());
    state
        .contracts
        .insert(Contract {
            kind: "fixture".into(),
            parties: [11, 22],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 11, 19), Period::Days(1), Some(1)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                term: std::collections::BTreeMap::from([(
                    resource,
                    TermItem {
                        base_millionths: 9_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
    let key = u32::try_from(oats).unwrap();
    state.places[0].market.enter(key, 6_000);
    state.places[0].market.0.remove(&key);
    let mut state = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        state.places[0].month_food_reference.unwrap().price_milli,
        6_000
    );
    state.places[0].market.enter(key, 10_000);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut book = state.contracts.clone();
    let now = GameTime::from_date(date(768, 11, 20)).unwrap().hours();
    let mut assets = WorldAssets::new(&rules, &state, &book, now).unwrap();
    let closing = settlement_book::pay_due(&mut book, &mut assets, date(768, 11, 20)).unwrap();
    assert_eq!(book.records[&1].directions[0].given_value, 90_000_000_000);
    settlement_book::close_records(&mut book, &mut assets, date(768, 11, 20), &closing, 10, 12)
        .unwrap();
    assert_eq!(book.credit[&11].value(), 510);
    let mut opening = vec![u64::MAX; rules.goods.len()];
    opening[oats] = 12_000;
    assert_eq!(
        month_food_reference(&rules, &opening).unwrap().price_milli,
        12_000
    );
    assert_eq!(
        completion_reward(
            90_000_000_000,
            30,
            month_food_reference(&rules, &opening).unwrap()
        ),
        Some(5)
    );
}
