//! Whole-day contract due-stage tests (moved from `ck-economy` in CK-924).

use super::*;
use ck_economy::contracts::Resource;
use contracts::*;

fn date(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

#[test]
fn noon_day_loop_runs_due_contracts_once() {
    let mut rules = rules();
    let wood = good(&rules, "hemp");
    rules.goods[wood].pop_limit_milli = 100_000;
    let mut payer = place(&rules, 1);
    payer.id = "payer".into();
    payer.pops[0].id = 11;
    payer.pops[0].stock[wood] = 10;
    let mut receiver = place(&rules, 1);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    receiver.pops[0].stock[wood] = 0;
    let mut state = world(vec![payer, receiver]);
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
    run_daily_economy(&rules, &mut state, date(768, 2, 2)).unwrap();
    assert_eq!(
        (
            state.places[0].pops[0].stock[wood],
            state.places[1].pops[0].stock[wood]
        ),
        (0, 10)
    );
    assert_eq!(
        ck_economy::internal::testing::schedule_paid(&state.contracts.records[&1].schedule),
        1
    );
}
