//! CK-618: noon uses one transaction and public settlement retains rollback.
use super::*;
use std::collections::BTreeMap;

struct Fixture {
    rules: crate::Rules,
    state: crate::EconomyState,
    oats: usize,
    farm: usize,
}

fn term(resource: Resource, payer: u8, units: u64) -> Direction {
    Direction {
        given_value: 0,
        value_ahead: 0,
        payer,
        initial: OrderedBundle::default(),
        final_payment: OrderedBundle::default(),
        principal: OrderedBundle::default(),
        rate_pm: 1000,
        term: BTreeMap::from([(
            resource,
            TermItem {
                base_millionths: u128::from(units) * 1_000_000,
                arrears: 0,
                carry: TermCarry::default(),
            },
        )])
        .into(),
        term_due_once: false,
    }
}

fn record(parties: [u64; 2], direction: Direction) -> Contract {
    Contract {
        kind: "loan".into(),
        parties,
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
        directions: vec![direction],
    }
}

impl Fixture {
    fn new() -> Self {
        let mut rules = crate::fixtures::rules();
        for kind in &mut rules.contract_kinds {
            kind.seeking_rule = "never".into();
        }
        let oats = crate::fixtures::good(&rules, "oats");
        rules.goods[oats].pop_limit_milli = 100_000;
        let mut payer = crate::fixtures::place(&rules, 2);
        payer.id = "payer".into();
        payer.pops[1].kind = "peasant".into();
        let mut receiver = crate::fixtures::place(&rules, 2);
        receiver.id = "receiver".into();
        for (id, pop) in (1_u64..).zip(payer.pops.iter_mut().chain(&mut receiver.pops)) {
            pop.id = id;
            pop.stock.fill(0);
            pop.consumption.pantry_kcal.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
            pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
        }
        let farm = crate::swap_tests::add_building(&rules, &mut payer, "farm", 1);
        crate::swap_tests::own(&mut payer, farm, 0, 1);
        crate::swap_tests::own(&mut payer, farm, 1, 1);
        payer.buildings[farm].stock[oats] = 12;
        let mut state = crate::fixtures::world(vec![payer, receiver]);
        for id in 1..=4 {
            state.contracts.credit.insert(id, Credit::new(500).unwrap());
        }
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        assert_eq!(
            state.contracts.insert(record([1, 3], term(resource, 0, 5))),
            Some(1)
        );
        assert_eq!(
            state.contracts.insert(record([1, 4], term(resource, 0, 5))),
            Some(2)
        );
        Self {
            rules,
            state,
            oats,
            farm,
        }
    }

    fn resource(&self) -> Resource {
        Resource::Good(u32::try_from(self.oats).unwrap())
    }

    fn loan(&self) -> &ContractKind {
        self.rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
    }

    fn loan_mut(&mut self) -> &mut ContractKind {
        self.rules
            .contract_kinds
            .iter_mut()
            .find(|kind| kind.id == "loan")
            .unwrap()
    }

    fn noon(
        &mut self,
    ) -> Result<
        (
            Vec<crate::daily_ledger::Segment>,
            Option<Vec<PlaceAssetStage>>,
        ),
        crate::DataError,
    > {
        run_noon_stage_traced_with_stages(
            &self.rules,
            &mut self.state,
            date(768, 2, 1),
            &BTreeMap::new(),
            0,
        )
    }

    fn capture_estate(&mut self, index: usize) {
        self.state
            .contracts
            .capture_estate(&self.state.places[0], index)
            .unwrap();
        let pop = &mut self.state.places[0].pops[index];
        pop.workers = 0;
        pop.dependents = 0;
        pop.cells = crate::population::Population::default();
    }

    fn stock(&self) -> (u64, u64, u64) {
        (
            self.state.places[0].buildings[self.farm].stock[self.oats],
            self.state.places[1].pops[0].stock[self.oats],
            self.state.places[1].pops[1].stock[self.oats],
        )
    }

    fn digest(
        &self,
        segments: &[crate::daily_ledger::Segment],
        stages: Option<&[PlaceAssetStage]>,
    ) -> u64 {
        ck_sim::fnv1a(format!("{:?}\n{segments:?}\n{stages:?}", self.state).as_bytes())
    }
}

pub(super) fn world_snapshot(world: &WorldAssets<'_>) -> String {
    let flows = world
        .stock_flows
        .iter()
        .map(|f| (&f.received, &f.paid, &f.alms_lost, &f.routed))
        .collect::<Vec<_>>();
    format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{flows:?}\n{}",
        world.state,
        world.stages,
        world.locks,
        world.made_locks,
        world.estates,
        world.now()
    )
}

#[test]
fn ck618_noon_claims_share_one_opening_allowance() {
    let mut f = Fixture::new();
    let (segments, stages) = f.noon().unwrap();
    assert_eq!(f.stock(), (6, 5, 1));
    assert_eq!(
        f.state.contracts.records[&1].directions[0].term[&f.resource()].arrears,
        0
    );
    assert_eq!(
        f.state.contracts.records[&2].directions[0].term[&f.resource()].arrears,
        4
    );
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
    let mut stages = stages.unwrap();
    let mut payer = f.state.places[0].clone();
    // Six units still physically exist and a fresh snapshot would grant more.
    // The returned opening snapshot has no remaining allowance for this payer.
    assert_eq!(
        asset_stage::draw_good(&mut stages[0], &mut payer, 0, f.oats, 1, &BTreeMap::new()),
        Some(0)
    );
    let mut rebuilt = PlaceAssetStage::snapshot(&payer).unwrap();
    assert_eq!(
        asset_stage::draw_good(&mut rebuilt, &mut payer, 0, f.oats, 1, &BTreeMap::new()),
        Some(1)
    );
}

#[test]
fn ck618_empty_fast_path_and_estate_release_keep_stage_distinction() {
    let mut empty = Fixture::new();
    empty.state.contracts.records.clear();
    let before = format!("{:?}", empty.state);
    let (segments, stages) = empty.noon().unwrap();
    assert!(stages.is_none());
    assert_eq!(format!("{:?}", empty.state), before);
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-809 gives farms and three other kinds one more method, boiled bones.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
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
    let (segments, stages) = estate.noon().unwrap();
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
    let mut held = Fixture::new();
    held.state.contracts.records.clear();
    let resource = held.resource();
    let mut direction = term(resource, 0, 0);
    direction.term = OrderedBundle::default();
    direction.final_payment = BTreeMap::from([(resource, 6)]).into();
    held.state
        .contracts
        .insert(record([1, 3], direction))
        .unwrap();
    held.capture_estate(0);
    let (segments, stages) = held.noon().unwrap();
    assert!(stages.is_some());
    assert!(held.state.contracts.estates.is_empty());
    assert!(held.state.contracts.records.is_empty());
    assert_eq!(held.stock(), (6, 6, 0));
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(
        held.digest(&segments, stages.as_deref()),
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0x7228_6372_e08a_0468
    );
}

#[test]
fn ck618_forced_close_after_saved_rebinding_precedes_due_payment() {
    let mut f = Fixture::new();
    f.state.contracts.records.clear();
    let loan = f.loan_mut();
    loan.range_m = Some(100);
    loan.forced_end[0] = ForcedEnd::CloseOut;
    let resource = f.resource();
    let mut direction = term(resource, 0, 5);
    direction.final_payment = BTreeMap::from([(resource, 3)]).into();
    f.state
        .contracts
        .credit
        .insert(10, Credit::new(500).unwrap());
    let number = f
        .state
        .contracts
        .insert(record([10, 3], direction))
        .unwrap();
    f.state
        .contracts
        .note_movement(10, 1, "payer", &BTreeMap::from([(3, "receiver".into())]))
        .unwrap();
    f.state.contracts.merge_full(10, 1, 1, 1).unwrap();
    f.state.contracts = ContractBook::from_bytes(&f.state.contracts.to_bytes().unwrap()).unwrap();
    let nearby = BTreeMap::from([(
        "payer".into(),
        vec![crate::NearbyPlace {
            id: "receiver".into(),
            distance_m: 101,
        }],
    )]);
    assert_eq!(
        pending_forced_ends(&f.state.contracts, &f.rules.contract_kinds, &nearby).unwrap(),
        vec![(number, 0)]
    );
    let (segments, stages) =
        run_noon_stage_traced_with_stages(&f.rules, &mut f.state, date(768, 2, 1), &nearby, 0)
            .unwrap();
    assert_eq!(f.stock(), (9, 3, 0));
    assert!(!f.state.contracts.records.contains_key(&number));
    assert!(f.state.contracts.range_checks.is_empty());
    assert!(f.state.contracts.merged_pops.is_empty());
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
        0x87e0_62f5_202d_738e
    );
}

#[test]
fn ck618_later_bad_direction_and_matching_error_roll_back_noon_and_public_pending() {
    let mut one = Fixture::new();
    one.state.contracts.records.remove(&2).unwrap();
    one.noon().unwrap();
    assert_eq!(one.stock(), (7, 5, 0));
    let mut f = Fixture::new();
    f.state.contracts.records.get_mut(&2).unwrap().directions[0].payer = 2;
    let mut book = f.state.contracts.clone();
    let mut world = WorldAssets::new(&f.rules, &f.state, &book, 0).unwrap();
    let before_world = world_snapshot(&world);
    let before_book = book.clone();
    let loan = f.loan();
    assert_eq!(
        settle_pending_in_world(
            &mut world,
            &mut book,
            date(768, 2, 1),
            &f.rules.contract_kinds,
            &BTreeMap::new(),
            u16::try_from(loan.rate_pm).unwrap(),
            u32::try_from(loan.duration_periods.unwrap()).unwrap(),
        ),
        Err("invalid contract side")
    );
    assert_eq!(world_snapshot(&world), before_world);
    assert_eq!(book, before_book);
    let before = format!("{:?}", f.state);
    assert_eq!(
        f.noon().unwrap_err(),
        crate::missing_data("contracts.stage".into(), "invalid contract side")
    );
    assert_eq!(format!("{:?}", f.state), before);
    f.loan_mut().seeking_rule = "unknown".into();
    f.loan_mut().timing = MatchTiming::Monthly;
    assert_eq!(
        f.noon().unwrap_err(),
        crate::missing_data("contracts.stage".into(), "invalid contract side")
    );
    assert_eq!(format!("{:?}", f.state), before);
    f.state.contracts.records.get_mut(&2).unwrap().directions[0].payer = 0;
    let repaired = format!("{:?}", f.state);
    assert_eq!(
        f.noon().unwrap_err(),
        crate::missing_data("contracts.stage".into(), "unknown contract seeking rule")
    );
    assert_eq!(format!("{:?}", f.state), repaired);
}

#[test]
fn ck618_public_estate_release_rolls_back_after_a_later_lock_underflows() {
    let mut f = Fixture::new();
    f.state.contracts.records.clear();
    f.capture_estate(0);
    f.capture_estate(1);
    let mut book = f.state.contracts.clone();
    let resource = f.resource();
    let farm = u32::try_from(f.farm).unwrap();
    assert_eq!(book.estates[&1].buildings[&farm][&resource], 6);
    assert_eq!(book.estates[&2].buildings[&farm][&resource], 6);
    let mut world = WorldAssets::new(&f.rules, &f.state, &book, 0).unwrap();
    assert_eq!(world.locks[0][&(farm, resource)], 12);
    // Without the later malformed hold, releasing the first is valid.
    let mut valid_book = book.clone();
    valid_book.estates.remove(&2);
    let mut valid_world = world.clone();
    release_settled_estates_in_world(&mut valid_world, &mut valid_book).unwrap();
    assert_eq!(valid_world.locks[0][&(farm, resource)], 6);
    let later = book
        .estates
        .get_mut(&2)
        .unwrap()
        .buildings
        .get_mut(&farm)
        .unwrap()
        .get_mut(&resource)
        .unwrap();
    *later = 7;
    let before_world = world_snapshot(&world);
    let before_book = book.clone();
    assert_eq!(
        release_settled_estates_in_world(&mut world, &mut book),
        Err("estate lock underflow")
    );
    assert_eq!(world_snapshot(&world), before_world);
    assert_eq!(book, before_book);
}

#[path = "ck624_contract_tests.rs"]
mod ck624_contract_tests;
