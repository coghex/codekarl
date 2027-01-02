//! Initial exchanges, minimum credit, and atomic refusal.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness exercises atomic rejection and nearest acceptable offer together."
)]
fn initial_payment_is_all_or_nothing_and_obeys_minimum_credit() {
    use std::collections::BTreeMap;
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Wallets {
        goods: BTreeMap<u64, u64>,
        capacity: u64,
    }
    impl SettlementHost for Wallets {
        fn transfer(
            &mut self,
            payer: u64,
            receiver: u64,
            _: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let source = self.goods.get_mut(&payer).ok_or("payer missing")?;
            let paid = (*source).min(requested);
            *source -= paid;
            *self.goods.entry(receiver).or_default() += paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    impl InitialPaymentHost for Wallets {
        fn can_receive(
            &self,
            receiver: u64,
            _: Resource,
            requested: u64,
        ) -> Result<bool, &'static str> {
            Ok(self
                .goods
                .get(&receiver)
                .copied()
                .unwrap_or(0)
                .saturating_add(requested)
                <= self.capacity)
        }
    }
    let offer = Contract {
        kind: "loan".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::new(vec![BundleItem {
                resource: Resource::Good(0),
                value: 10,
            }])
            .unwrap(),
            final_payment: OrderedBundle::default(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 10,
            term_due_once: false,
        }],
    };
    let mut book = ContractBook::default();
    book.credit.insert(2, Credit::new(250).unwrap());
    let mut wallet = Wallets {
        goods: BTreeMap::from([(1, 9), (2, 0)]),
        capacity: 10,
    };
    let original = wallet.clone();
    assert_eq!(
        commit_initial(&mut book, &mut wallet, offer.clone(), 2, Some(200)),
        Ok(None)
    );
    assert_eq!(wallet, original);
    assert!(book.records.is_empty());
    wallet.goods.insert(1, 10);
    wallet.capacity = 9;
    let original = wallet.clone();
    assert_eq!(
        commit_initial(&mut book, &mut wallet, offer.clone(), 2, Some(200)),
        Ok(None)
    );
    assert_eq!(wallet, original);
    wallet.capacity = 10;
    assert_eq!(
        commit_initial(&mut book, &mut wallet, offer.clone(), 2, Some(300)),
        Ok(None)
    );
    assert_eq!(
        commit_initial(&mut book, &mut wallet, offer, 2, Some(200)),
        Ok(Some(1))
    );
    assert_eq!((wallet.goods[&1], wallet.goods[&2]), (0, 10));

    let terms = |lender| Contract {
        kind: "loan".into(),
        parties: [lender, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::new(vec![BundleItem {
                resource: Resource::Good(0),
                value: 10,
            }])
            .unwrap(),
            final_payment: OrderedBundle::default(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 10,
            term_due_once: false,
        }],
    };
    let mut book = ContractBook::default();
    book.credit.insert(2, Credit::new(250).unwrap());
    let mut wallet = Wallets {
        goods: BTreeMap::from([(1, 9), (2, 0), (3, 10)]),
        capacity: 10,
    };
    let offers = [
        Offer {
            offerer: 3,
            distance_m: 20,
            order: (0, 3),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: terms(3),
        },
        Offer {
            offerer: 1,
            distance_m: 10,
            order: (0, 1),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: terms(1),
        },
    ];
    let limit = NewLimit {
        group: "loan".into(),
        count: 1,
        window: LimitWindow::Month,
    };
    assert_eq!(
        match_offers(
            &mut book,
            &mut wallet,
            2,
            "loan",
            100,
            Some(1),
            None,
            200,
            date(768, 10, 1),
            Some(&limit),
            None,
            &offers
        ),
        Ok(Some(1))
    );
    assert_eq!(
        (wallet.goods[&1], wallet.goods[&2], wallet.goods[&3]),
        (9, 10, 0)
    );
    assert_eq!(book.records[&1].parties, [3, 2]);
    assert_eq!(
        book.matched_count(1, "loan", LimitWindow::Month, date(768, 10, 1)),
        Some(0)
    );
    assert_eq!(
        book.matched_count(3, "loan", LimitWindow::Month, date(768, 10, 1)),
        Some(0)
    );
    assert_eq!(
        book.matched_count(2, "loan", LimitWindow::Month, date(768, 10, 1)),
        Some(1)
    );
    let mut capacity_book = ContractBook::default();
    capacity_book.credit.insert(2, Credit::new(250).unwrap());
    let mut capacity_wallet = Wallets {
        goods: BTreeMap::from([(1, 10), (2, 0), (3, 10)]),
        capacity: 5,
    };
    let mut smaller = terms(3);
    smaller.directions[0].initial = BTreeMap::from([(Resource::Good(0), 5)]).into();
    let candidates = [
        Offer {
            offerer: 1,
            distance_m: 1,
            order: (0, 1),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: terms(1),
        },
        Offer {
            offerer: 3,
            distance_m: 2,
            order: (0, 3),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: smaller,
        },
    ];
    assert_eq!(
        match_offers(
            &mut capacity_book,
            &mut capacity_wallet,
            2,
            "loan",
            100,
            None,
            None,
            200,
            date(768, 10, 1),
            None,
            None,
            &candidates
        ),
        Ok(Some(1))
    );
    assert_eq!(capacity_book.records[&1].parties, [3, 2]);
    assert_eq!(
        (
            capacity_wallet.goods[&1],
            capacity_wallet.goods[&2],
            capacity_wallet.goods[&3]
        ),
        (10, 5, 5)
    );
    book.credit.insert(1, Credit::new(250).unwrap());
    wallet.goods.insert(1, 0);
    let mut reverse = terms(2);
    reverse.parties = [2, 1];
    let next_offer = [Offer {
        offerer: 2,
        distance_m: 1,
        order: (0, 2),
        offerer_accepts: true,
        seeker_accepts: true,
        contract: reverse,
    }];
    assert_eq!(
        match_offers(
            &mut book,
            &mut wallet,
            1,
            "loan",
            100,
            Some(1),
            Some(1),
            200,
            date(768, 10, 1),
            Some(&limit),
            None,
            &next_offer
        ),
        Ok(Some(2))
    );
    assert_eq!(
        book.matched_count(2, "loan", LimitWindow::Month, date(768, 10, 1)),
        Some(1)
    );
}

#[test]
fn ck517_initial_food_transfer_records_both_legs_and_refusal_records_neither() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.workers = 100;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
    }
    place.pops[0].stock[oats] = 2;
    let state = crate::fixtures::world(vec![place]);
    let offer = Contract {
        kind: "loan".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::new(vec![BundleItem {
                resource: Resource::Good(u32::try_from(oats).unwrap()),
                value: 2,
            }])
            .unwrap(),
            final_payment: OrderedBundle::default(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    };
    let mut book = ContractBook::default();
    let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(
        commit_initial(&mut book, &mut assets, offer.clone(), 2, None),
        Ok(Some(1))
    );
    assert_eq!(
        assets.state.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal(),
        81_200
    );
    assert_eq!(
        assets.state.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal(),
        81_200
    );

    let mut blocked_state = state;
    let pop = &mut blocked_state.places[0].pops[1];
    pop.stock[oats] = ck_economy::internal::market_tests::pop_store_accepts(
        &rules,
        pop.workers,
        &pop.stock,
        oats,
        u64::MAX,
    )
    .unwrap();
    let mut blocked_book = ContractBook::default();
    let mut blocked = WorldAssets::new(&rules, &blocked_state, &blocked_book, 0).unwrap();
    assert_eq!(
        commit_initial(&mut blocked_book, &mut blocked, offer, 2, None),
        Ok(None)
    );
    assert_eq!(blocked.state, blocked_state);
    assert!(blocked_book.records.is_empty());
}
