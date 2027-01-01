//! What a home gives out of its store and its accounts (CK-831).

use super::*;
use crate::{
    Rules,
    contracts::ContractBook,
    fixtures::{self, good},
    food_lots::FoodStore,
    swap::Exchange,
    swap_tests::{account as credit, own, storehouse},
};

/// Two homes. The first has one unit of oats in its store, three in the first storehouse and four in the second, and an estate holds one
/// in each account. The other home has nine in the first, and six are common in the second. Every store is a little old.
struct Case {
    rules: Rules,
    place: PlaceState,
    locks: PlaceEstateLocks,
    oats: usize,
    houses: [usize; 2],
}

impl Case {
    fn new() -> Self {
        let rules = fixtures::rules();
        let oats = good(&rules, "oats");
        let mut place = fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[0].stock.fill(0);
        let houses = [0, 1].map(|_| storehouse(&rules, &mut place));
        for house in houses {
            credit(&mut place, house, 0, oats, 1);
        }
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].stock[oats] = 1;
        credit(&mut place, houses[0], 0, oats, 2);
        credit(&mut place, houses[1], 0, oats, 3);
        credit(&mut place, houses[0], 1, oats, 9);
        let common = &mut place.buildings[houses[1]];
        common.stock[oats] += 6;
        common.storehouse_accounts.as_mut().unwrap().communal[oats] = 6;
        let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let key = u32::try_from(oats).unwrap();
        let age = &mut place.pops[0].consumption.stock_spoilage;
        age.set(key, 500_000);
        for (house, age) in houses.into_iter().zip([300_000, 800_000]) {
            let ages = &mut place.buildings[house].recipe_state.account_spoilage;
            ages.entry(0).or_default().set(key, age);
        }
        Self {
            rules,
            place,
            locks,
            oats,
            houses,
        }
    }

    /// What the home has in its store and in each account.
    fn left(&self, place: &PlaceState) -> [u64; 3] {
        let [first, second] = self
            .houses
            .map(|house| account(place, house, 0, self.oats).unwrap());
        [place.pops[0].stock[self.oats], first, second]
    }

    /// The age of the home's oats in its store and in each account.
    fn ages(&self, place: &PlaceState) -> [u128; 3] {
        let key = u32::try_from(self.oats).unwrap();
        let [first, second] = self.houses.map(|house| {
            let ages = &place.buildings[house].recipe_state.account_spoilage;
            ages.get(&0).map_or(0, |ages| ages.get(key))
        });
        let store = place.pops[0].consumption.stock_spoilage.get(key);
        [store, first, second]
    }

    /// The age of the home's oats, wherever they lie.
    fn age(&self, place: &PlaceState) -> u128 {
        self.ages(place).iter().sum()
    }

    fn unspent(&self, place: &PlaceState) {
        assert_eq!(account(place, self.houses[0], 1, self.oats), Some(9));
        let accounts = self
            .houses
            .map(|house| place.buildings[house].storehouse_accounts.clone().unwrap());
        assert_eq!(accounts[1].communal[self.oats], 6);
        for (house, accounts) in self.houses.into_iter().zip(accounts) {
            let physical = crate::storehouse_physical_stock(&self.rules, &accounts);
            assert_eq!(place.buildings[house].stock, physical);
        }
    }

    /// What a job takes that has `held` of them already.
    fn load(&self, place: &mut PlaceState, wanted: u64, held: u64, age: &mut Ages) -> u64 {
        let none = vec![0; self.rules.goods.len()];
        let (mut goods, mut stock) = (none.clone(), none);
        goods[self.oats] = wanted;
        stock[self.oats] = held;
        let prices = place.prices_milli.clone();
        let mut store = FoodStore::plain(&self.rules, place, &self.locks, &prices).unwrap();
        let none = vec![0; self.rules.herd_species.len()];
        crate::trade::take(
            &self.rules,
            place,
            &prices,
            0,
            &goods,
            &none,
            &self.locks,
            &stock,
            age,
            false,
            &mut store,
        )
        .unwrap()
        .goods[self.oats]
    }
}

type Payment = fn(&Case, &mut PlaceState, u64) -> Result<Ages, DataError>;

/// A wage, and either side of a sale or an exchange.
const PAYMENTS: [Payment; 2] = [
    |case, place, units| {
        crate::trade::pay_from_with_locks(&case.rules, place, 0, case.oats, units, &case.locks)
    },
    |case, place, units| {
        let exchange = Exchange {
            rules: &case.rules,
            estate_locks: Some(&case.locks),
            accounts: true,
            kept: Kept::default(),
        };
        let paid = exchange.pay_source(place, 0, 0, case.oats, units);
        paid.map(|(_, age)| age)
    },
];

#[test]
fn a_payment_comes_from_the_store_and_then_from_each_account() {
    let case = Case::new();
    let key = u32::try_from(case.oats).unwrap();
    for pay in PAYMENTS {
        let mut place = case.place.clone();
        let paid = pay(&case, &mut place, 5).unwrap();
        assert_eq!(case.left(&place), [0, 1, 2]);
        case.unspent(&place);
        // Each source gives of its age by what lies in it, the units that an estate holds included.
        assert_eq!(case.ages(&place), [0, 100_000, 400_000]);
        assert_eq!(paid.get(key), 1_100_000);
        // The two that an estate holds stay out of reach, and a payment that fails takes nothing.
        let mut place = case.place.clone();
        assert!(pay(&case, &mut place, 7).is_err());
        assert_eq!(place, case.place);
        assert!(pay(&case, &mut place, 6).is_ok());
        assert_eq!(case.left(&place), [0, 1, 1]);
    }
}

#[test]
fn four_of_five_come_out_of_a_second_account_also_on_a_voucher() {
    let mut case = Case::new();
    case.locks = PlaceEstateLocks::default();
    let key = u32::try_from(case.oats).unwrap();
    let first = &mut case.place.buildings[case.houses[0]];
    debit_storehouse(first, Some(0), case.oats, 3).unwrap();
    first.recipe_state.account_spoilage.clear();
    case.place.pops[0].stock[case.oats] = 0;
    case.place.pops[0].consumption.stock_spoilage = Ages::default();
    credit(&mut case.place, case.houses[1], 0, case.oats, 1);
    assert_eq!(case.left(&case.place), [0, 0, 5]);
    // The second storehouse is the home's own, and then the other home's, where its account is a voucher.
    for owner in [0, 1] {
        for pop in [0, 1] {
            own(
                &mut case.place,
                case.houses[1],
                pop,
                u64::from(pop == owner),
            );
        }
        let (shares, _) = crate::owner_shares_readonly(&case.place, case.houses[1]).unwrap();
        assert_eq!(shares[0] > 0, owner == 0);
        assert_eq!(shares[1] > 0, owner == 1);
        for pay in PAYMENTS {
            let mut place = case.place.clone();
            let paid = pay(&case, &mut place, 4).unwrap();
            assert_eq!(case.left(&place), [0, 0, 1], "owner {owner}");
            case.unspent(&place);
            assert_eq!(paid.get(key) + case.age(&place), case.age(&case.place));
        }
        let mut place = case.place.clone();
        assert_eq!(case.load(&mut place, 4, 0, &mut Ages::default()), 4);
        assert_eq!(case.left(&place), [0, 0, 1], "owner {owner}");
        case.unspent(&place);
    }
}

#[test]
fn a_payment_that_fails_at_the_last_storehouse_takes_nothing() {
    let mut case = Case::new();
    let key = u32::try_from(case.oats).unwrap();
    // The second storehouse has nothing of what its account says.
    case.place.buildings[case.houses[1]].stock[case.oats] = 0;
    for pay in PAYMENTS {
        let mut place = case.place.clone();
        assert!(pay(&case, &mut place, 5).is_err());
        assert_eq!(place, case.place);
    }
    let parts = HomeParts::of(
        &case.place,
        Some(&case.locks),
        0,
        case.oats,
        5,
        &Kept::default(),
    )
    .unwrap();
    assert_eq!(parts.store, 1);
    assert_eq!(
        parts.accounts,
        [(case.houses[0], 2), (case.houses[1], 2)],
        "the last one fails"
    );
    let mut place = case.place.clone();
    let mut age = Ages::default();
    age.set(key, 700_000);
    let before = age.clone();
    assert!(parts.take(&mut place, 0, case.oats, 2, &mut age).is_err());
    assert_eq!((&place, &age), (&case.place, &before));
    assert!(parts.leave(&mut place, 0, case.oats).is_err());
    assert_eq!(place, case.place);
}

#[test]
fn a_job_takes_what_there_is_in_every_account() {
    let case = Case::new();
    let key = u32::try_from(case.oats).unwrap();
    // Of the second account's four units, which are 800,000 old, two go in the first case and three in the other.
    let cases = [
        (5, 5, [0, 1, 2], [0, 100_000, 400_000], 1_800_000),
        (7, 6, [0, 1, 1], [0, 100_000, 200_000], 2_000_000),
    ];
    for (wanted, got, left, ages, job) in cases {
        let mut place = case.place.clone();
        let mut age = Ages::default();
        age.set(key, 700_000);
        assert_eq!(case.load(&mut place, wanted, 2, &mut age), got);
        assert_eq!(case.left(&place), left);
        case.unspent(&place);
        assert_eq!(case.ages(&place), ages);
        assert_eq!(age.get(key), job);
    }
}

#[test]
fn what_a_home_supplies_to_its_workshops_leaves_its_accounts_alone() {
    let case = Case::new();
    let exchange = Exchange {
        rules: &case.rules,
        estate_locks: Some(&case.locks),
        accounts: false,
        kept: Kept::default(),
    };
    let mut place = case.place.clone();
    assert!(exchange.pay_source(&mut place, 0, 0, case.oats, 2).is_err());
    assert_eq!(place, case.place);
    exchange.pay_source(&mut place, 0, 0, case.oats, 1).unwrap();
    assert_eq!(case.left(&place), [0, 3, 4]);
}
