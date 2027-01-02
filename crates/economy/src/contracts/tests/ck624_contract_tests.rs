//! CK-624 witnesses for the caller-facing rollback and ordered policy callbacks.
use super::*;

#[derive(Clone)]
struct LaterFailure {
    offer: Offer,
    oats: usize,
    fail: bool,
    calls: Vec<u64>,
    saw_first_payment: bool,
}

impl MatchPolicy for LaterFailure {
    fn offers(
        &mut self,
        _: &ContractKind,
        seeker: u64,
        _: Date,
        world: &WorldAssets<'_>,
        book: &ContractBook,
    ) -> Result<Option<Vec<Offer>>, &'static str> {
        self.calls.push(seeker);
        if seeker == 4 {
            self.saw_first_payment = world.state.places[0].pops[0].stock[self.oats] == 0
                && world.state.places[1].pops[0].stock[self.oats] == 10
                && book.records.len() == 1
                && world.state.contracts.records.is_empty();
            assert!(self.saw_first_payment);
            if self.fail {
                return Err("failure after earlier accepted offer");
            }
        }
        Ok((seeker == 3).then(|| vec![self.offer.clone()]))
    }
}

#[test]
fn ck624_public_matching_late_policy_failure_rolls_back_and_retries() {
    let mut f = Fixture::new();
    f.state.contracts.records.clear();
    f.state.places[0].pops[0].stock[f.oats] = 10;
    let mut direction = term(f.resource(), 0, 0);
    direction.term = OrderedBundle::default();
    direction.initial = BTreeMap::from([(f.resource(), 10)]).into();
    let offer = Offer {
        offerer: 1,
        distance_m: 0,
        order: (0, 0),
        offerer_accepts: true,
        seeker_accepts: true,
        contract: record([1, 3], direction),
    };
    let kind = f.loan().clone();
    let mut book = f.state.contracts.clone();
    let mut world = WorldAssets::new(&f.rules, &f.state, &book, 0).unwrap();
    let before = world_snapshot(&world);
    let book_before = book.clone();
    let mut policy = LaterFailure {
        offer,
        oats: f.oats,
        fail: true,
        calls: Vec::new(),
        saw_first_payment: false,
    };
    let today = date(768, 2, 1);
    assert_eq!(
        match_in_world(
            &mut world,
            &mut book,
            today,
            std::slice::from_ref(&kind),
            &mut policy
        ),
        Err("failure after earlier accepted offer")
    );
    assert_eq!(policy.calls, [1, 2, 3, 4]);
    assert!(policy.saw_first_payment);
    assert_eq!(world_snapshot(&world), before);
    assert_eq!(book, book_before);
    assert_eq!(f.state.places[0].pops[0].stock[f.oats], 10);
    let mut clean_world = WorldAssets::new(&f.rules, &f.state, &book_before, 0).unwrap();
    let mut clean_book = book_before;
    policy.fail = false;
    policy.calls.clear();
    let mut control = policy.clone();
    match_in_world(
        &mut clean_world,
        &mut clean_book,
        today,
        std::slice::from_ref(&kind),
        &mut control,
    )
    .unwrap();
    match_in_world(&mut world, &mut book, today, &[kind], &mut policy).unwrap();
    assert_eq!(policy.calls, [1, 2, 3, 4]);
    assert_eq!(world_snapshot(&world), world_snapshot(&clean_world));
    assert_eq!(book, clean_book);
    assert_eq!(book.records.len(), 1);
    assert_eq!(world.state.places[0].pops[0].stock[f.oats], 0);
    assert_eq!(world.state.places[1].pops[0].stock[f.oats], 10);
    let digest = ck_sim::fnv1a(format!("{}\n{book:?}", world_snapshot(&world)).as_bytes());
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-809 gives farms and three other kinds one more method, boiled bones.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-778 adds `local_tools` to each building's state. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
    // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    assert_eq!(digest, 4_663_746_008_517_556_352);
}

#[test]
fn ck624_world_validation_precedes_invalid_loan_kind() {
    let mut f = Fixture::new();
    f.state.places[1].pops[0].id = f.state.places[0].pops[0].id;
    f.rules.contract_kinds.retain(|kind| kind.id != "loan");
    let before = format!("{:?}", f.state);
    assert_eq!(
        f.noon().unwrap_err(),
        crate::missing_data("contracts.stage".into(), "invalid contract world")
    );
    assert_eq!(format!("{:?}", f.state), before);
    f.state.places[1].pops[0].id = 3;
    let repaired = format!("{:?}", f.state);
    assert_eq!(
        f.noon().unwrap_err(),
        crate::missing_data("contracts.stage".into(), "loan kind missing")
    );
    assert_eq!(format!("{:?}", f.state), repaired);
}

#[test]
fn ck624_owned_stage_keeps_accepted_pins_and_stage_distinction() {
    let run = |mut f: Fixture, nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>| {
        let (state, segments, stages) =
            run_noon_stage_owned(&f.rules, f.state, date(768, 2, 1), nearby, 0).unwrap();
        f.state = state;
        assert!(
            segments
                .iter()
                .all(crate::daily_ledger::Segment::reconciles)
        );
        (f, segments, stages)
    };
    let empty_nearby = BTreeMap::new();
    let (f, segments, stages) = run(Fixture::new(), &empty_nearby);
    assert_eq!(f.stock(), (6, 5, 1));
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-809 gives farms and three other kinds one more method, boiled bones.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(
        f.digest(&segments, stages.as_deref()),
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0x2189_8db2_ecf9_b159
    );
    assert_eq!(
        f.state.contracts.records[&2].directions[0].term[&f.resource()].arrears,
        4
    );
    let mut stages = stages.unwrap();
    let mut payer = f.state.places[0].clone();
    assert_eq!(
        asset_stage::draw_good(&mut stages[0], &mut payer, 0, f.oats, 1, &BTreeMap::new()),
        Some(0)
    );

    let mut empty = Fixture::new();
    empty.state.contracts.records.clear();
    let before = format!("{:?}", empty.state);
    let (empty, segments, stages) = run(empty, &empty_nearby);
    assert!(stages.is_none());
    assert_eq!(format!("{:?}", empty.state), before);
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(
        empty.digest(&segments, stages.as_deref()),
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0x1a64_ffb2_e383_882b
    );

    let mut estate = Fixture::new();
    estate.state.contracts.records.clear();
    estate.capture_estate(0);
    let (estate, segments, stages) = run(estate, &empty_nearby);
    assert!(stages.is_some());
    assert!(estate.state.contracts.estates.is_empty());
    assert_eq!(estate.stock(), (12, 0, 0));
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(
        estate.digest(&segments, stages.as_deref()),
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0x714b_a11a_a15c_fbc2
    );

    let mut forced = Fixture::new();
    forced.state.contracts.records.clear();
    forced.loan_mut().range_m = Some(100);
    forced.loan_mut().forced_end[0] = ForcedEnd::CloseOut;
    let resource = forced.resource();
    let mut direction = term(resource, 0, 5);
    direction.final_payment = BTreeMap::from([(resource, 3)]).into();
    forced
        .state
        .contracts
        .credit
        .insert(10, Credit::new(500).unwrap());
    let number = forced
        .state
        .contracts
        .insert(record([10, 3], direction))
        .unwrap();
    forced
        .state
        .contracts
        .note_movement(10, 1, "payer", &BTreeMap::from([(3, "receiver".into())]))
        .unwrap();
    forced.state.contracts.merge_full(10, 1, 1, 1).unwrap();
    forced.state.contracts =
        ContractBook::from_bytes(&forced.state.contracts.to_bytes().unwrap()).unwrap();
    let nearby = BTreeMap::from([(
        "payer".into(),
        vec![crate::NearbyPlace {
            id: "receiver".into(),
            distance_m: 101,
        }],
    )]);
    let (forced, segments, stages) = run(forced, &nearby);
    assert_eq!(forced.stock(), (9, 3, 0));
    assert!(!forced.state.contracts.records.contains_key(&number));
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(
        forced.digest(&segments, stages.as_deref()),
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0x87e0_62f5_202d_738e
    );
}

#[test]
fn ck624_owned_stage_retains_late_matching_error() {
    let mut f = Fixture::new();
    f.loan_mut().seeking_rule = "unknown".into();
    f.loan_mut().timing = MatchTiming::Monthly;
    assert_eq!(
        run_noon_stage_owned(&f.rules, f.state, date(768, 2, 1), &BTreeMap::new(), 0).unwrap_err(),
        crate::missing_data("contracts.stage".into(), "unknown contract seeking rule")
    );
}
