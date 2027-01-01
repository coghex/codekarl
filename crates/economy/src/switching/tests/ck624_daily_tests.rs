//! CK-624 active noon contracts across the outer joint and non-joint transactions.
use super::*;
use crate::contracts::{
    Contract, Credit, Direction, OrderedBundle, Period, Resource, Schedule, TermCarry, TermItem,
};

fn active_fixture() -> (Fixture, usize, u64) {
    let mut f = Fixture::new();
    f.date.day = 1;
    for kind in &mut f.rules.contract_kinds {
        kind.seeking_rule = "never".into();
    }
    let oats = crate::fixtures::good(&f.rules, "oats");
    let payer = f.state.places[0].pops[0].id;
    let receiver = f.state.places[1].pops[0].id;
    f.state.places[0].pops[0].stock[oats] = 1000;
    f.state.places[1].pops[0].stock[oats] = 0;
    for id in [payer, receiver] {
        f.state
            .contracts
            .credit
            .insert(id, Credit::new(500).unwrap());
    }
    let start = Date {
        month: 10,
        day: 1,
        ..f.date
    };
    let schedule = Schedule::new(start, Period::Monthly, Some(12)).unwrap();
    let number = f
        .state
        .contracts
        .insert(Contract {
            kind: "loan".into(),
            parties: [payer, receiver],
            start: ck_sim::GameTime::from_date(start).unwrap().hours(),
            number: 0,
            schedule,
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term: BTreeMap::from([(
                    Resource::Good(u32::try_from(oats).unwrap()),
                    TermItem {
                        base_millionths: 5_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                term_due_once: false,
            }],
        })
        .unwrap();
    (f, oats, number)
}

fn assert_contract_payment(
    state: &EconomyState,
    ledger: &crate::ProductionLedger,
    oats: usize,
    number: u64,
) {
    let contract = &state.contracts.records[&number];
    assert_eq!(contract.schedule.periods_paid(), 1);
    let payer = ledger.places[0]
        .daily
        .as_ref()
        .unwrap()
        .segments
        .iter()
        .find(|s| s.phase == crate::daily_ledger::Phase::Contracts)
        .unwrap();
    let receiver = ledger.places[1]
        .daily
        .as_ref()
        .unwrap()
        .segments
        .iter()
        .find(|s| s.phase == crate::daily_ledger::Phase::Contracts)
        .unwrap();
    assert_eq!(payer.left["contract payments"][oats], 5);
    assert_eq!(receiver.entered["contract receipts"][oats], 5);
    assert!(payer.reconciles() && receiver.reconciles());
}

#[test]
fn ck624_joint_daily_active_contract_late_error_retry_and_thread_parity() {
    let (f, oats, number) = active_fixture();
    let [one, eight] = both_threads(|| {
        let mut state = f.state.clone();
        let before = format!("{state:?}");
        let mut seas = f.neighbours.clone();
        seas.remove(&state.places[2].id);
        let error = missing_data(
            "disease.snapshot".into(),
            "inconsistent census, disease state, or exposure",
        );
        assert_eq!(f.daily(&mut state, &seas).unwrap_err(), error);
        assert_eq!(format!("{state:?}"), before);
        let mut clean = f.state.clone();
        let control = f.daily(&mut clean, &f.neighbours).unwrap();
        let actual = f.daily(&mut state, &f.neighbours).unwrap();
        assert_eq!(actual, control);
        assert_eq!(format!("{state:?}"), format!("{clean:?}"));
        assert_contract_payment(&state, &actual, oats, number);
        (
            digest(&format!("{state:?}")),
            digest(&format!("{actual:?}")),
        )
    });
    assert_eq!(one, eight);
    // B18 adds `pantry_left` to each place of the pending supper; the ledger is unchanged.
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
    // CK-792 adds `keeping` to each place of the pending supper; the ledger is unchanged.
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-778 adds `local_tools` to each building's state. Nothing else moves.
    // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
    // CK-886 adds `herd_starved` and `held_starved` to the ledgers. Nothing else moves.
    // CK-887 adds a good, hay, `open_feed` to each home and `feed_opened` to the ledgers, all empty. Nothing else moves.
    // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
    // CK-882 adds `taken_apart` to the ledgers, here nothing. Nothing else moves.
    assert_eq!(one, (8_028_001_625_958_527_210, 11_530_981_604_296_410_239));
}

#[test]
fn ck624_non_joint_daily_active_contract_matches_accepted() {
    let (f, oats, number) = active_fixture();
    let mut state = f.state.clone();
    let empty = BTreeMap::new();
    let actual = crate::run_daily_economy_with_climate(
        &f.rules,
        &mut state,
        f.date,
        &empty,
        &f.shelter,
        &f.neighbours,
        &BTreeMap::new(),
        &f.land,
        &f.neighbours,
        &f.shelter,
        &BTreeMap::new(),
    )
    .unwrap();
    assert_contract_payment(&state, &actual, oats, number);
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(
        (
            digest(&format!("{state:?}")),
            digest(&format!("{actual:?}"))
        ),
        // CK-882 adds `taken_apart` to the ledgers, here nothing. Nothing else moves.
        // B18 adds `pantry_left` to each place of the pending supper; the ledger is unchanged.
        // CK-724 adds a good, tallow, to every list kept by good.
        // CK-802 adds two more, bone and sheepskins.
        // CK-812 adds three, flax, woollen cloth and leather.
        // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
        // CK-792 adds `keeping` to each place of the pending supper; the ledger is unchanged.
        // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-820 adds a good, soap.
        // CK-877 adds three, oatmeal, barley flour and husks.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-886 adds `herd_starved` and `held_starved` to the ledgers. Nothing else moves.
        // CK-887 adds a good, hay, `open_feed` to each home and `feed_opened` to the ledgers, all empty. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        (1_542_068_728_801_172_260, 11_530_981_604_296_410_239)
    );
}
