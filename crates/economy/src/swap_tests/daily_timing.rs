//! Noon exchange within daily economy, spoilage, payments and prices.

use super::*;

// ---------------------------------------------------------------- one swap: the worked cases

#[test]
fn ck519_local_exchange_records_both_actual_sides() {
    let (rules, place) = example_a(PEASANT, 1_000_000);
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let opening = vec![place.prices_milli.clone()];
    let mut state = fixtures::world(vec![place]);
    let segments = swap::run_noon_exchange_traced(
        &rules,
        &mut state,
        &opening,
        &BTreeMap::new(),
        0,
        None,
        None,
    )
    .unwrap();
    assert_eq!(segments[0].left["exchange payments"][oats], 6);
    assert_eq!(segments[0].entered["exchange receipts"][oats], 6);
    assert_eq!(segments[0].left["exchange payments"][fish], 21);
    assert_eq!(segments[0].entered["exchange receipts"][fish], 21);
    assert!(segments[0].reconciles());
}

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
    let mut after_exchange = fixtures::world(vec![place.clone()]);
    swap::run_daily_swaps(&rules, &mut after_exchange).unwrap();
    assert!(after_exchange.places[0].pops[PEASANT].stock[oats] > initial);
    let due = initial + 1;
    let mut state = fixtures::world(vec![place]);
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

#[test]
fn rule_20_the_price_after_the_first_noon_is_the_literal_the_formula_gives_for_the_new_order() {
    // One pop that holds a pound of wool above its target, where nobody wants wool and no building offers any, at a price of 40: no
    // stock moves; the place's sell order for wool is one unit; and the price after the first noon is the one the formula gives.
    let rules = rules();
    let mut place = place(&rules, 1);
    let wool = good(&rules, "wool");
    place.pops[PEASANT].stock[wool] = 1;
    set_price(&rules, &mut place, "wool", 40);
    let mut state = EconomyState {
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
    };
    let before_stock = state.places[0].pops[0].stock.clone();
    update_daily_prices(&rules, &mut state).unwrap();
    swap::run_daily_swaps(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].pops[0].stock, before_stock);
    assert!(state.places[0].pops[0].consumption.market_orders.is_some());
    let orders = state.places[0].last_market_orders.as_ref().unwrap();
    assert_eq!(orders.sell_units[wool], 1);
    let expected = daily_price_target(&rules, &rules.goods[wool], 40_000, 0, 1).unwrap();
    assert!(expected < 40_000);
    let drifted = state.places[0].prices_milli[wool];
    assert!(drifted < 40_000 && drifted >= expected);
    // Review 1 computed 38 (where today the price stays 40).
    assert_eq!(drifted / 1000, 38);
}

// ---------------------------------------------------------------- rule 20: the accepted build's day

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
    swap::run_daily_swaps(&rules, &mut idle).unwrap();
    assert_eq!(idle, state);
    let orders = daily_market_orders(&rules, place).unwrap();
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

// The day's non-zero stocks and prices for this fixture. CK-518 r27 §§1, 4.1
// and 5 change spoilage, fresh-food values and targets; the fuel reserve is unchanged. CK-538 works the day's food
// in whole numbers on one body a pop, so what the households burn and eat moves in its last digits.
// CK-786: the households plan to their leanest month, which lies further off than the year did, and eat a little less.
// CK-696: each thousand people begin with a year of table salt, 9,125 pounds, and use 25 in the day.
// CK-793: half of the fish past the day's share is eaten as a second helping, 222 and 230 pounds.
// CK-875: the day's meals give each thousand people their first load of night soil.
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
