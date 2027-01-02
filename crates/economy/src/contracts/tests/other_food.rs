//! What a monthly payment lacks, made up in the payer's other food (CK-718).

use super::*;
use std::collections::BTreeMap;

const BEEF: Resource = Resource::Good(0);
const PORK: Resource = Resource::Good(1);
const OATS: Resource = Resource::Good(2);
const MILK: Resource = Resource::Good(3);
const BARLEY: Resource = Resource::Good(4);
const CATTLE: Resource = Resource::Herd(0);
const PAYER: u64 = 1;
const RECEIVER: u64 = 2;
const PRICE: u128 = 1_000_000_000;

/// The stores of two households, with written prices.
#[derive(Clone, Debug, PartialEq)]
struct Larders(BTreeMap<(u64, Resource), u64>);

impl Larders {
    fn of(held: &[(Resource, u64)]) -> Self {
        Self(
            held.iter()
                .map(|&(resource, units)| ((PAYER, resource), units))
                .collect(),
        )
    }

    fn units(&self, pop: u64, resource: Resource) -> u64 {
        self.0.get(&(pop, resource)).copied().unwrap_or(0)
    }

    fn hold(&mut self, held: &[(Resource, u64)]) {
        self.0.retain(|&(pop, _), _| pop != PAYER);
        for &(resource, units) in held {
            self.0.insert((PAYER, resource), units);
        }
    }
}

impl SettlementHost for Larders {
    fn transfer(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<u64, &'static str> {
        let held = self.0.entry((payer, resource)).or_default();
        let paid = (*held).min(requested);
        *held -= paid;
        *self.0.entry((receiver, resource)).or_default() += paid;
        Ok(paid)
    }

    fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
        Ok(PRICE
            * match resource {
                BEEF => 10,
                PORK => 7,
                OATS => 100,
                MILK => 60,
                BARLEY => 120,
                _ => 2_400,
            })
    }

    fn foods(&self, payer: u64) -> Result<Vec<(Resource, u64)>, &'static str> {
        Ok([BEEF, PORK, OATS, MILK, BARLEY]
            .map(|food| (food, self.units(payer, food)))
            .to_vec())
    }
}

impl CloseoutHost for Larders {
    fn substitutable(&self) -> Vec<Resource> {
        vec![BEEF, PORK, OATS, MILK, BARLEY]
    }

    fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str> {
        Ok(self.units(payer, resource))
    }
}

/// A book with one contract of `periods` months that owes `due` each month, and the payer's credit at 500.
fn book(kind: &str, periods: u32, due: &[(Resource, u64)]) -> ContractBook {
    let items = due.iter().map(|&(resource, units)| BundleItem {
        resource,
        value: TermItem {
            base_millionths: u128::from(units) * 1_000_000,
            arrears: 0,
            carry: TermCarry::default(),
        },
    });
    let mut book = ContractBook::default();
    book.credit.insert(PAYER, Credit::new(500).unwrap());
    book.credit.insert(RECEIVER, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: kind.into(),
        parties: [PAYER, RECEIVER],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(periods)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term: OrderedBundle::new(items.collect()).unwrap(),
            principal: OrderedBundle::default(),
            rate_pm: 1000,
            term_due_once: false,
        }],
    })
    .unwrap();
    book
}

fn render(periods: u32) -> ContractBook {
    book("fixture", periods, &[(BEEF, 15), (PORK, 14)])
}

fn arrears(book: &ContractBook) -> Vec<u64> {
    let term = &book.records[&1].directions[0].term;
    term.values().map(|item| item.arrears).collect()
}

/// The value ahead in whole price units.
fn ahead(book: &ContractBook) -> u128 {
    let value = book.records[&1].directions[0].value_ahead;
    assert_eq!(value % PRICE, 0);
    value / PRICE
}

fn given(book: &ContractBook) -> u128 {
    book.records[&1].directions[0].given_value / PRICE
}

fn credit(book: &ContractBook) -> u16 {
    book.credit[&PAYER].value()
}

#[test]
fn the_most_plentiful_food_makes_up_what_lacks_and_the_rest_is_used_first_next_month() {
    let mut book = render(6);
    let mut larders = Larders::of(&[(OATS, 50), (MILK, 20)]);
    settlement_book::pay_due(&mut book, &mut larders, date(768, 11, 1)).unwrap();
    assert_eq!(larders.units(RECEIVER, OATS), 3);
    assert_eq!(larders.units(RECEIVER, MILK), 0);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 0], 52));
    assert_eq!((credit(&book), given(&book)), (500, 300));
    assert!(!book.years[&PAYER].short);

    // Saved and loaded, the 52 stands ahead and is used once.
    let saved = book.to_bytes().unwrap();
    let mut book = ContractBook::from_bytes(&saved).unwrap();
    assert_eq!(ahead(&book), 52);
    settlement_book::pay_due(&mut book, &mut larders, date(768, 12, 1)).unwrap();
    assert_eq!(larders.units(RECEIVER, OATS), 5);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 0], 4));
    assert_eq!((credit(&book), given(&book)), (500, 500));
}

#[test]
fn where_the_food_runs_out_it_pays_for_whole_named_units() {
    let mut book = render(6);
    let mut larders = Larders::of(&[(OATS, 1), (MILK, 1)]);
    settlement_book::pay_due(&mut book, &mut larders, date(768, 11, 1)).unwrap();
    assert_eq!(larders.units(PAYER, OATS), 0);
    assert_eq!(larders.units(PAYER, MILK), 0);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 13], 3));
    assert_eq!((credit(&book), given(&book)), (483, 160));
    assert!(book.years[&PAYER].short);

    // The named goods come back: they go in themselves and the 3 stays ahead.
    larders.hold(&[(BEEF, 15), (PORK, 27)]);
    settlement_book::pay_due(&mut book, &mut larders, date(768, 12, 1)).unwrap();
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 0], 3));
    assert_eq!(credit(&book), 483);
    // One pork lacks: the 3 is used, and a gallon of milk goes for the other 4.
    larders.hold(&[(BEEF, 15), (PORK, 13), (MILK, 1)]);
    settlement_book::pay_due(&mut book, &mut larders, date(769, 1, 1)).unwrap();
    assert_eq!(larders.units(PAYER, MILK), 0);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 0], 56));
    assert_eq!(credit(&book), 483);
}

#[test]
fn a_named_good_goes_as_itself_first_and_then_stands_in() {
    let mut book = render(6);
    let mut larders = Larders::of(&[(BEEF, 10), (OATS, 50), (MILK, 20)]);
    settlement_book::pay_due(&mut book, &mut larders, date(768, 11, 1)).unwrap();
    assert_eq!(larders.units(RECEIVER, BEEF), 10);
    assert_eq!(larders.units(RECEIVER, OATS), 2);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 0], 52));

    let mut book = self::book("fixture", 6, &[(BEEF, 15), (PORK, 14), (BARLEY, 1)]);
    let mut larders = Larders::of(&[(BARLEY, 40)]);
    settlement_book::pay_due(&mut book, &mut larders, date(768, 11, 1)).unwrap();
    assert_eq!(larders.units(RECEIVER, BARLEY), 4);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 0, 0], 112));
    assert_eq!(credit(&book), 500);
}

#[test]
fn a_loans_head_of_cattle_is_paid_whole_in_oats_or_not_at_all() {
    let mut book = book("loan", 6, &[(CATTLE, 1)]);
    let mut short = book.clone();
    let mut larders = Larders::of(&[(OATS, 24)]);
    settlement_book::pay_due(&mut book, &mut larders, date(768, 11, 1)).unwrap();
    assert_eq!(larders.units(RECEIVER, OATS), 24);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0], 0));
    assert_eq!(credit(&book), 500);

    let mut larders = Larders::of(&[(OATS, 23)]);
    settlement_book::pay_due(&mut short, &mut larders, date(768, 11, 1)).unwrap();
    assert_eq!(larders.units(PAYER, OATS), 23);
    assert_eq!((arrears(&short), ahead(&short)), (vec![1], 0));
    assert_eq!(credit(&short), 450);
}

#[test]
fn the_value_ahead_lapses_when_the_contract_ends() {
    let mut book = render(1);
    let mut larders = Larders::of(&[(OATS, 1), (MILK, 1)]);
    let closing = settlement_book::pay_due(&mut book, &mut larders, date(768, 11, 1)).unwrap();
    assert_eq!(closing, vec![1]);
    assert_eq!((arrears(&book), ahead(&book)), (vec![0, 13], 3));
    // The payer has a little pork again, so the close pays, books a loan for the rest and takes credit.
    larders.hold(&[(PORK, 2)]);
    let mut as_built = book.clone();
    as_built.records.get_mut(&1).unwrap().directions[0].value_ahead = 0;
    let mut built_larders = larders.clone();
    let today = date(768, 11, 1);
    settlement_book::close_records(&mut as_built, &mut built_larders, today, &closing, 10, 12)
        .unwrap();
    settlement_book::close_records(&mut book, &mut larders, today, &closing, 10, 12).unwrap();
    assert_eq!(larders, built_larders);
    assert_eq!(book, as_built);
    assert!(credit(&book) < 483, "the 13 pork were claimed");
    assert_eq!(larders.units(RECEIVER, PORK), 2);
    assert!(
        book.records
            .values()
            .flat_map(|record| &record.directions)
            .all(|direction| direction.value_ahead == 0)
    );
}

/// Two households of the real rules, the first with a farm it shares half with the second.
fn real_world(rules: &crate::Rules) -> crate::EconomyState {
    let mut place = crate::fixtures::place(rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
    }
    place.pops[2].kind = "peasant".into();
    let farm = crate::swap_tests::cattle_farm(rules, &mut place, 9, &[(0, 1), (2, 1)]);
    place.buildings[farm].stock.fill(0);
    crate::fixtures::world(vec![place])
}

#[test]
fn no_animal_and_nothing_but_food_makes_up_a_payment() {
    let rules = crate::fixtures::herd_rules();
    let good = |id: &str| crate::fixtures::good(&rules, id);
    let mut state = real_world(&rules);
    state.places[0].pops[0].stock[good("hardwood")] = 40;
    let beef = Resource::Good(u32::try_from(good("beef")).unwrap());
    let mut book = book("fixture", 6, &[(beef, 15)]);
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert!(world.available(PAYER, CATTLE).unwrap() > 0);
    assert_eq!(world.foods(PAYER).unwrap(), Vec::new());
    settlement_book::pay_due(&mut book, &mut world, date(768, 11, 1)).unwrap();
    assert_eq!((arrears(&book), ahead(&book)), (vec![15], 0));
    assert_eq!(credit(&book), 450);
    assert_eq!(world.state.places[0].pops[0].stock[good("hardwood")], 40);
}

#[test]
fn food_comes_from_every_store_a_payment_may_draw_from() {
    let rules = crate::fixtures::herd_rules();
    let good = |id: &str| crate::fixtures::good(&rules, id);
    let (oats, beef) = (good("oats"), good("beef"));
    let mut state = real_world(&rules);
    let place = &mut state.places[0];
    place.pops[0].stock[oats] = 2;
    // Half of the farm's twelve are the payer's; the account is its own.
    place.buildings[0].stock[oats] = 12;
    let house = crate::swap_tests::storehouse(&rules, place);
    crate::swap_tests::account(place, house, 0, oats, 4);
    crate::swap_tests::account(place, house, 1, oats, 9);
    crate::swap_tests::set_price(&rules, place, "oats", 100);
    crate::swap_tests::set_price(&rules, place, "beef", 10);
    let named = Resource::Good(u32::try_from(beef).unwrap());
    let food = Resource::Good(u32::try_from(oats).unwrap());
    // 95 lb of beef are worth 950: ten bushels.
    let mut book = book("fixture", 6, &[(named, 95)]);
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
    assert_eq!(world.foods(PAYER).unwrap(), vec![(food, 12)]);
    assert_eq!(world.available(PAYER, food).unwrap(), 12);
    settlement_book::pay_due(&mut book, &mut world, date(768, 11, 1)).unwrap();
    assert_eq!((arrears(&book), ahead(&book)), (vec![0], 50));
    assert_eq!(world.foods(PAYER).unwrap(), vec![(food, 2)]);
    assert_eq!(world.state.places[0].pops[1].stock[oats], 10);
}
