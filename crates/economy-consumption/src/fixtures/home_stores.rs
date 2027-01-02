//! Two homes with oats in their stores and in their accounts at two storehouses (CK-831, CK-925).

use crate::home_goods::account_units;
use crate::{PlaceState, Rules};
use ck_economy::contracts::{ContractBook, PlaceEstateLocks};
use ck_economy::fixtures;
use ck_economy::fixtures::{account as credit, good, storehouse};

/// Two homes. The first has one unit of oats in its store, three in the first storehouse and four in the second, and an estate holds one
/// in each account. The other home has nine in the first, and six are common in the second. Every store is a little old.
pub struct Case {
    pub rules: Rules,
    pub place: PlaceState,
    pub locks: PlaceEstateLocks,
    pub oats: usize,
    pub houses: [usize; 2],
}

impl Case {
    #[expect(
        clippy::new_without_default,
        reason = "the tests build it by this name alone"
    )]
    pub fn new() -> Self {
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
    pub fn left(&self, place: &PlaceState) -> [u64; 3] {
        let [first, second] = self
            .houses
            .map(|house| account_units(place, house, 0, self.oats).unwrap());
        [place.pops[0].stock[self.oats], first, second]
    }

    /// The age of the home's oats in its store and in each account.
    pub fn ages(&self, place: &PlaceState) -> [u128; 3] {
        let key = u32::try_from(self.oats).unwrap();
        let [first, second] = self.houses.map(|house| {
            let ages = &place.buildings[house].recipe_state.account_spoilage;
            ages.get(&0).map_or(0, |ages| ages.get(key))
        });
        let store = place.pops[0].consumption.stock_spoilage.get(key);
        [store, first, second]
    }

    /// The age of the home's oats, wherever they lie.
    pub fn age(&self, place: &PlaceState) -> u128 {
        self.ages(place).iter().sum()
    }

    pub fn unspent(&self, place: &PlaceState) {
        assert_eq!(account_units(place, self.houses[0], 1, self.oats), Some(9));
        let accounts = self
            .houses
            .map(|house| place.buildings[house].storehouse_accounts.clone().unwrap());
        assert_eq!(accounts[1].communal[self.oats], 6);
        for (house, accounts) in self.houses.into_iter().zip(accounts) {
            let physical =
                ck_economy::internal::opening::storehouse_physical_stock(&self.rules, &accounts);
            assert_eq!(place.buildings[house].stock, physical);
        }
    }
}
