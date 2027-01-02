//! Whole-day exchange timing tests (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};
use std::collections::BTreeMap;

use super::*;

#[test]
fn noon_exchange_goods_can_pay_a_contract_due_the_same_day() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    rules.goods[barley].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 50);
    set_price(&rules, &mut place, "barley", 50);
    want(&rules, &mut place, PEASANT, "oats", 10);
    spare(&rules, &mut place, PEASANT, "barley", 10);
    spare(&rules, &mut place, CLERGY, "oats", 10);
    want(&rules, &mut place, CLERGY, "barley", 10);
    settle_the_rest(&rules, &mut place, &["oats", "barley"]);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    let initial = place.pops[PEASANT].stock[oats];
    let mut after_exchange = world(vec![place.clone()]);
    ck_economy_market::internal::testing::run_daily_swaps(&rules, &mut after_exchange).unwrap();
    assert!(after_exchange.places[0].pops[PEASANT].stock[oats] > initial);
    let due = initial + 1;
    let mut state = world(vec![place]);
    let payer = state.places[0].pops[PEASANT].id;
    let creditor = state.places[0].pops[THIRD].id;
    state
        .contracts
        .credit
        .insert(payer, contracts::Credit::new(500).unwrap());
    state
        .contracts
        .credit
        .insert(creditor, contracts::Credit::new(500).unwrap());
    let resource = contracts::Resource::Good(u32::try_from(oats).unwrap());
    state
        .contracts
        .insert(contracts::Contract {
            kind: "loan".into(),
            parties: [payer, creditor],
            start: 0,
            number: 0,
            schedule: contracts::Schedule::new(on(1, 2), contracts::Period::Days(31), Some(2))
                .unwrap(),
            directions: vec![contracts::Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: contracts::OrderedBundle::default(),
                final_payment: contracts::OrderedBundle::default(),
                principal: contracts::OrderedBundle::default(),
                term: BTreeMap::from([(
                    resource,
                    contracts::TermItem {
                        base_millionths: u128::from(due) * 1_000_000,
                        arrears: 0,
                        carry: contracts::TermCarry::default(),
                    },
                )])
                .into(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
    run_daily_economy(&rules, &mut state, on(2, 2)).unwrap();
    assert_eq!(
        state.contracts.records[&1].directions[0].term[&resource].arrears, 0,
        "the borrower could not have paid before the exchange"
    );
}

pub(super) fn on(month: u8, day: u8) -> Date {
    Date {
        year: 768,
        month,
        day,
        hour: 12,
    }
}

/// Two pops with market capacity for one of them, where no pop holds a good without a hunger value above its target and nobody has
/// what the other wants: the peasants hold oats above target and want fish, the monks the same with other figures, and neither has
/// fish to spare. The exchange makes no swap and no order changes.
fn nothing_to_swap() -> (Rules, EconomyState) {
    let mut rules = rules();
    let mut place = place(&rules, 2);
    spare(&rules, &mut place, PEASANT, "oats", 10);
    want(&rules, &mut place, PEASANT, "white_fish", 5);
    spare(&rules, &mut place, CLERGY, "oats", 3);
    want(&rules, &mut place, CLERGY, "white_fish", 7);
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    (
        rules,
        EconomyState {
            supper: SupperState::default(),
            contracts: contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: OpeningPeasantReservations::default(),
            places: vec![place],
            trade: TradeCounters::default(),
        },
    )
}

#[test]
fn a_day_with_no_swap_keeps_the_expected_stocks_and_prices() {
    let (rules, mut state) = nothing_to_swap();
    let place = &state.places[0];
    // No swap is possible, and the orders are what they were: food only, since nobody holds a good without a hunger value above target.
    let mut idle = state.clone();
    ck_economy_market::internal::testing::run_daily_swaps(&rules, &mut idle).unwrap();
    assert_eq!(idle, state);
    let orders = ck_economy_market::internal::testing::daily_market_orders(&rules, place).unwrap();
    for (index, item) in rules.goods.iter().enumerate() {
        if item.kcal == 0 {
            assert_eq!(orders.sell_units[index], 0, "{}", item.id);
        }
    }
    // The whole day includes the fuel reserve added to keep unrelated fuel demand at target.
    run_daily_economy_with_context(
        &rules,
        &mut state,
        on(9, 15),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .unwrap();
    let place = &state.places[0];
    let held = |pop: usize| -> Vec<(&str, u64)> {
        rules
            .goods
            .iter()
            .zip(&place.pops[pop].stock)
            .filter(|(_, units)| **units > 0)
            .map(|(item, units)| (item.id.as_str(), *units))
            .collect()
    };
    assert_eq!(held(PEASANT), ACCEPTED_PEASANTS);
    assert_eq!(held(CLERGY), ACCEPTED_CLERGYS);
    // Every price of a good the accepted build had, and every price carry (all zero), to the unit.
    for (id, price) in ACCEPTED_PRICES {
        assert_eq!(place.prices_milli[good(&rules, id)], price, "{id}");
    }
    assert!(place.price_drift_carries.iter().all(|carry| *carry == 0));
}

const ACCEPTED_PEASANTS: [(&str, u64); 8] = [
    ("oats", 4961),
    ("barley", 1486),
    ("white_fish", 234),
    ("honey", 72831),
    ("herbs", 11987),
    ("hardwood", 7280),
    ("sea_salt", 9100),
    ("night_soil", 1),
];

const ACCEPTED_CLERGYS: [(&str, u64); 8] = [
    ("oats", 5132),
    ("barley", 1540),
    ("white_fish", 242),
    ("honey", 75444),
    ("herbs", 11982),
    ("hardwood", 7280),
    ("sea_salt", 9100),
    ("night_soil", 1),
];

const ACCEPTED_PRICES: [(&str, u64); 23] = [
    ("oats", 95_000),
    ("barley", 120_000),
    ("peas_beans", 120_000),
    ("vegetables", 40_000),
    ("apples", 150_000),
    ("cow_milk", 60_000),
    ("sheep_milk", 100_000),
    ("beef", 10_000),
    ("pork", 7_000),
    ("mutton", 8_000),
    ("white_fish", 8_400),
    ("bird_game", 20_000),
    ("ale", 60_000),
    ("mead", 450_000),
    ("wine", 600_000),
    ("honey", 120_000),
    ("herbs", 100_000),
    ("wool", 40_000),
    ("beeswax", 150_000),
    ("hides", 200_000),
    ("cattle", 2_400_000),
    ("pigs", 600_000),
    ("sheep", 300_000),
];
