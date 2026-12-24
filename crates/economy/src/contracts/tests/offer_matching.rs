//! Contract kind validation, live matching, and calendar limits.

use super::*;

#[test]
fn new_match_limits_use_calendar_windows_and_merge_counts() {
    let month = NewLimit {
        group: "fief".into(),
        count: 3,
        window: LimitWindow::Month,
    };
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(500).unwrap());
    book.note_match(1, &month, date(768, 11, 2)).unwrap();
    book.note_match(2, &month, date(768, 11, 8)).unwrap();
    let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    book.merge_full(1, 2, 1, 1).unwrap();
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(768, 11, 9)),
        Some(2)
    );
    book.note_match(2, &month, date(768, 11, 9)).unwrap();
    assert_eq!(book.note_match(2, &month, date(768, 11, 10)), None);
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 1)),
        Some(0)
    );
    book.note_match(2, &month, date(768, 12, 1)).unwrap();
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 31)),
        Some(1)
    );
    let forced = successor_loan(
        3,
        2,
        date(768, 12, 1),
        std::collections::BTreeMap::from([(
            Resource::Good(0),
            PrincipalPart {
                millionths: 1_000_000,
                rounded: false,
            },
        )])
        .into(),
        10,
        12,
    )
    .unwrap();
    book.insert(forced).unwrap();
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 31)),
        Some(1)
    );
    assert_eq!(
        book.matched_count(2, "loan", LimitWindow::Month, date(768, 12, 31)),
        Some(0)
    );
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(769, 1, 1)),
        Some(0)
    );
}

#[test]
fn merge_does_not_carry_an_old_window_into_the_current_one() {
    let limit = NewLimit {
        group: "fief".into(),
        count: 2,
        window: LimitWindow::Month,
    };
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(500).unwrap());
    book.note_match(1, &limit, date(768, 11, 30)).unwrap();
    book.note_match(2, &limit, date(768, 12, 1)).unwrap();
    book.merge_full(1, 2, 1, 1).unwrap();
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 1)),
        Some(1)
    );
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(769, 1, 1)),
        Some(0)
    );
}

#[test]
fn shared_limit_group_blocks_other_kind_until_next_calendar_window() {
    #[derive(Clone)]
    struct Empty;
    impl SettlementHost for Empty {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            _: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            Ok(requested)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    impl InitialPaymentHost for Empty {
        fn can_receive(&self, _: u64, _: Resource, _: u64) -> Result<bool, &'static str> {
            Ok(true)
        }
    }
    let limit = NewLimit {
        group: "fief".into(),
        count: 1,
        window: LimitWindow::Month,
    };
    let offer = |kind: &str, seeker| Offer {
        offerer: 1,
        distance_m: 0,
        order: (0, 0),
        offerer_accepts: true,
        seeker_accepts: true,
        contract: Contract {
            kind: kind.into(),
            parties: [1, seeker],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(12)).unwrap(),
            directions: Vec::new(),
        },
    };
    let mut book = ContractBook::default();
    book.credit.insert(2, Credit::new(500).unwrap());
    book.credit.insert(3, Credit::new(500).unwrap());
    let mut host = Empty;
    assert_eq!(
        book.match_offers(
            &mut host,
            2,
            "free_clientship",
            0,
            None,
            None,
            0,
            date(768, 3, 15),
            Some(&limit),
            Some(&limit),
            &[offer("free_clientship", 2)]
        ),
        Ok(Some(1))
    );
    assert_eq!(
        book.match_offers(
            &mut host,
            3,
            "base_clientship",
            0,
            None,
            None,
            0,
            date(768, 3, 15),
            Some(&limit),
            Some(&limit),
            &[offer("base_clientship", 3)]
        ),
        Ok(None)
    );
    assert_eq!(
        book.match_offers(
            &mut host,
            3,
            "base_clientship",
            0,
            None,
            None,
            0,
            date(768, 4, 1),
            Some(&limit),
            Some(&limit),
            &[offer("base_clientship", 3)]
        ),
        Ok(Some(2))
    );
}

#[test]
fn kind_data_names_sides_and_reports_invalid_credit_and_periods() {
    let text = r#"
id = "example"
sides = ["giver", "receiver"]
offering_side = 0
timing = "daily"
seeking_rule = "never"
term_rule = "principal"
offering_rule = "eligible"
seeker_rule = "eligible"
minimum_credit_pm = 200
breakable_sides = [false, false]
forced_end = ["close_out", "close_out"]
tradable_sides = [true, true]
duration_periods = 12
allow_open_ended = false
rate_pm = 10
[new_limits.receiver]
group = "example"
count = 1
window = "month"
"#;
    let kind: ContractKind = toml::from_str(text).unwrap();
    assert_eq!(
        kind.new_limits["receiver"],
        NewLimit {
            group: "example".into(),
            count: 1,
            window: LimitWindow::Month
        }
    );
    let mut rules = crate::fixtures::rules();
    let index = rules.contract_kinds.len();
    rules.contract_kinds.push(kind);
    rules.validate("fixture").unwrap();
    rules.contract_kinds[index].seeking_rule = "unknown".into();
    let error = rules.validate("fixture").unwrap_err();
    assert_eq!(error.entry, "contract_kinds.example.seeking_rule");
    assert!(error.problem.contains("unknown contract seeking rule"));
    rules.contract_kinds[index].seeking_rule = "never".into();
    let mut other = rules.contract_kinds[index].clone();
    other.id = "other".into();
    other.new_limits.get_mut("receiver").unwrap().count = 2;
    rules.contract_kinds.push(other);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.other.new_limits"
    );
    rules.contract_kinds.pop();
    rules.contract_kinds[index].minimum_credit_pm = 1001;
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.minimum_credit_pm"
    );
    rules.contract_kinds[index].minimum_credit_pm = 200;
    rules.contract_kinds[index].duration_periods = Some(-1);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.duration_periods"
    );
    rules.contract_kinds[index].duration_periods = None;
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.duration_periods"
    );
    rules.contract_kinds[index].duration_periods = Some(0);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.duration_periods"
    );
    rules.contract_kinds[index].duration_periods = Some(12);
    rules.contract_kinds[index].period_days = Some(0);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.period_days"
    );
    rules.contract_kinds[index].period_days = None;
    rules.contract_kinds[index].new_limits.insert(
        "stranger".into(),
        NewLimit {
            group: "example".into(),
            count: 1,
            window: LimitWindow::Day,
        },
    );
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.new_limits"
    );
    rules.contract_kinds[index].new_limits.remove("stranger");
    rules.contract_kinds[index].sides[1] = "giver".into();
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.sides"
    );
}

#[test]
fn kind_data_accepts_known_icons_and_refuses_unknown_ones() {
    let mut rules = crate::fixtures::rules();
    let mut kind = rules.contract_kinds[0].clone();
    kind.id = "icon_example".into();
    kind.icon = Some("unknown".into());
    let index = rules.contract_kinds.len();
    rules.contract_kinds.push(kind);
    let err = rules.validate("fixture").unwrap_err();
    assert_eq!(err.entry, "contract_kinds.icon_example.icon");
    assert!(err.problem.contains("unknown contract icon"));
    rules.contract_kinds[index].icon = Some("sack".into());
    rules.validate("fixture").unwrap();
    rules.contract_kinds[index].icon = None;
    rules.validate("fixture").unwrap();
}

#[test]
fn shipped_loan_kind_has_no_range_or_voluntary_break_and_closes_out_when_forced() {
    let rules = crate::fixtures::shipped();
    let kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap();
    assert_eq!(kind.sides, ["lender", "borrower"]);
    assert_eq!(kind.offering_side, 0);
    assert_eq!(kind.timing, MatchTiming::Daily);
    assert_eq!(
        kind.seeking_rule, "never",
        "ordinary loan seeking is deferred"
    );
    assert_eq!(kind.range_m, None);
    assert!(kind.active_limits.is_empty() && kind.new_limits.is_empty());
    assert_eq!(kind.minimum_credit_pm, 200);
    assert_eq!(kind.breakable_sides, [false, false]);
    assert_eq!(kind.forced_end, [ForcedEnd::CloseOut, ForcedEnd::CloseOut]);
    assert_eq!(kind.tradable_sides, [true, true]);
    assert_eq!(
        (kind.period_days, kind.duration_periods, kind.rate_pm),
        (None, Some(12), 10)
    );
}

#[test]
fn matching_uses_live_stage_assets_and_kind_sides() {
    struct OneOffer(Offer);
    impl MatchPolicy for OneOffer {
        fn offers(
            &mut self,
            _: &ContractKind,
            seeker: u64,
            _: Date,
            _: &WorldAssets<'_>,
            _: &ContractBook,
        ) -> Result<Option<Vec<Offer>>, &'static str> {
            Ok((seeker == 22).then(|| vec![self.0.clone()]))
        }
    }
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut lender = crate::fixtures::place(&rules, 1);
    lender.id = "lender".into();
    lender.pops[0].id = 11;
    lender.pops[0].stock[oats] = 10;
    let mut borrower = crate::fixtures::place(&rules, 1);
    borrower.id = "borrower".into();
    borrower.pops[0].id = 22;
    let state = crate::fixtures::world(vec![lender, borrower]);
    let mut book = ContractBook::default();
    book.credit.insert(11, Credit::new(500).unwrap());
    book.credit.insert(22, Credit::new(500).unwrap());
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    let contract = Contract {
        kind: "loan".into(),
        parties: [11, 22],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: std::collections::BTreeMap::from([(resource, 10)]).into(),
            term: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    };
    let kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    let mut policy = OneOffer(Offer {
        offerer: 11,
        distance_m: 0,
        order: (0, 0),
        offerer_accepts: true,
        seeker_accepts: true,
        contract,
    });
    match_in_world(&mut world, &mut book, date(768, 1, 1), &[kind], &mut policy).unwrap();
    assert_eq!(book.records.len(), 1);
    assert_eq!(
        (
            world.state.places[0].pops[0].stock[oats],
            world.state.places[1].pops[0].stock[oats]
        ),
        (0, 10)
    );
}

#[test]
fn live_matching_shares_new_limit_across_grades_and_resets_next_month() {
    struct Fiefs {
        first_month: bool,
    }
    impl MatchPolicy for Fiefs {
        fn offers(
            &mut self,
            kind: &ContractKind,
            seeker: u64,
            today: Date,
            _: &WorldAssets<'_>,
            _: &ContractBook,
        ) -> Result<Option<Vec<Offer>>, &'static str> {
            let offerers: &[u64] = match (kind.id.as_str(), seeker, self.first_month) {
                ("free_fief", 2, true) => &[1],
                ("base_fief", 3, _) => &[1, 4],
                _ => return Ok(None),
            };
            Ok(Some(
                offerers
                    .iter()
                    .map(|&offerer| Offer {
                        offerer,
                        distance_m: offerer - 1,
                        order: (0, u32::try_from(offerer - 1).unwrap()),
                        offerer_accepts: true,
                        seeker_accepts: true,
                        contract: Contract {
                            kind: kind.id.clone(),
                            parties: [offerer, seeker],
                            start: 0,
                            number: 0,
                            schedule: Schedule::new(today, Period::Monthly, Some(12)).unwrap(),
                            directions: Vec::new(),
                        },
                    })
                    .collect(),
            ))
        }
    }
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 3);
    place.pops.push(place.pops[0].clone());
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    let state = crate::fixtures::world(vec![place]);
    let mut book = ContractBook::default();
    for pop in 1..=4 {
        book.credit.insert(pop, Credit::new(500).unwrap());
    }
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    let mut free = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    free.id = "free_fief".into();
    let limit = NewLimit {
        group: "fief".into(),
        count: 1,
        window: LimitWindow::Month,
    };
    free.new_limits.insert(free.sides[0].clone(), limit.clone());
    free.new_limits.insert(free.sides[1].clone(), limit);
    let mut base = free.clone();
    base.id = "base_fief".into();
    let kinds = [free, base];
    let mut policy = Fiefs { first_month: true };
    let march = date(768, 3, 1);
    match_in_world(&mut world, &mut book, march, &kinds, &mut policy).unwrap();
    assert_eq!(book.records[&1].parties, [1, 2]);
    assert_eq!(book.records[&2].parties, [4, 3]);
    assert_eq!(
        book.matched_count(1, "fief", LimitWindow::Month, march),
        Some(1)
    );
    let april = date(768, 4, 1);
    assert_eq!(
        book.matched_count(1, "fief", LimitWindow::Month, april),
        Some(0)
    );
    policy.first_month = false;
    match_in_world(&mut world, &mut book, april, &kinds, &mut policy).unwrap();
    assert_eq!(book.records[&3].parties, [1, 3]);
}

#[test]
fn offering_side_only_limit_applies_when_roles_reverse() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 3);
    for (i, pop) in place.pops.iter_mut().enumerate() {
        pop.id = [1, 2, 3][i];
    }
    let mut other = crate::fixtures::place(&rules, 1);
    other.id = "other".into();
    other.pops[0].id = 4;
    let state = crate::fixtures::world(vec![place, other]);
    let mut book = ContractBook::default();
    for id in 1..=4 {
        book.credit.insert(id, Credit::new(500).unwrap());
    }
    let now = GameTime::from_date(date(768, 3, 3)).unwrap().hours();
    let mut world = WorldAssets::new(&rules, &state, &book, now).unwrap();
    let limit = NewLimit {
        group: "g".into(),
        count: 1,
        window: LimitWindow::Month,
    };
    let offer = |offerer: u64, seeker: u64, d: u64| Offer {
        offerer,
        distance_m: d,
        order: (0, u32::try_from(offerer).unwrap()),
        offerer_accepts: true,
        seeker_accepts: true,
        contract: Contract {
            kind: "k".into(),
            parties: [offerer, seeker],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 3, 3), Period::Monthly, Some(1)).unwrap(),
            directions: Vec::new(),
        },
    };
    // 3 March: A=1 offers to S=2.
    let n = book
        .match_offers(
            &mut world,
            2,
            "k",
            u64::MAX,
            None,
            None,
            0,
            date(768, 3, 3),
            None,
            Some(&limit),
            &[offer(1, 2, 0)],
        )
        .unwrap();
    assert!(n.is_some());
    assert_eq!(
        book.matched_count(1, "g", LimitWindow::Month, date(768, 3, 3)),
        Some(1)
    );
    assert_eq!(
        book.matched_count(2, "g", LimitWindow::Month, date(768, 3, 3)),
        Some(0)
    );
    // 10 March: A seeks, B=3 offers.
    let n = book
        .match_offers(
            &mut world,
            1,
            "k",
            u64::MAX,
            None,
            None,
            0,
            date(768, 3, 10),
            None,
            Some(&limit),
            &[offer(3, 1, 0)],
        )
        .unwrap();
    assert!(n.is_some());
    assert_eq!(
        book.matched_count(1, "g", LimitWindow::Month, date(768, 3, 10)),
        Some(1)
    );
    assert_eq!(
        book.matched_count(3, "g", LimitWindow::Month, date(768, 3, 10)),
        Some(1)
    );
    // A later seeker (4) is refused A's offer and takes C (also at count? use 2 as offerer with count 0).
    let n = book
        .match_offers(
            &mut world,
            4,
            "k",
            u64::MAX,
            None,
            None,
            0,
            date(768, 3, 12),
            None,
            Some(&limit),
            &[offer(1, 4, 0), offer(2, 4, 5)],
        )
        .unwrap()
        .unwrap();
    assert_eq!(book.records[&n].parties, [2, 4]);
}

#[test]
fn seekable_credit_kinds_ignores_live_credit_and_checks_structural_eligibility() {
    let rules = crate::fixtures::rules();
    let peasant_gaelic: Vec<&str> =
        crate::clientship::seekable_credit_kinds(&rules, "peasant", "ulaid")
            .into_iter()
            .map(|kind| kind.id.as_str())
            .collect();
    assert_eq!(peasant_gaelic, ["free_clientship", "base_clientship"]);
    assert!(crate::clientship::seekable_credit_kinds(&rules, "clergy", "ulaid").is_empty());
    assert!(crate::clientship::seekable_credit_kinds(&rules, "noble", "ulaid").is_empty());
    assert!(crate::clientship::seekable_credit_kinds(&rules, "labourer", "ulaid").is_empty());
    assert!(crate::clientship::seekable_credit_kinds(&rules, "peasant", "northumbrian").is_empty());
}
