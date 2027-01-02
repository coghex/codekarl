//! What a home gives out of its store and its accounts (CK-831).

use ck_economy::internal::testing::{Kept, debit_storehouse};
use ck_economy_consumption::fixtures::home_stores::Case;
use ck_economy_consumption::internal::testing::leave_parts;
use ck_economy_market::internal::testing::pay_out_of_home;
use ck_economy_world::fixtures::{account as credit, own};

use crate::contracts::PlaceEstateLocks;
use crate::spoilage::Ages;
use crate::{DataError, PlaceState};

/// A job that loads oats of the home.
trait Load {
    /// What a job takes that has `held` of them already.
    fn load(&self, place: &mut PlaceState, wanted: u64, held: u64, age: &mut Ages) -> u64;
}

impl Load for Case {
    fn load(&self, place: &mut PlaceState, wanted: u64, held: u64, age: &mut Ages) -> u64 {
        let none = vec![0; self.rules.goods.len()];
        let (mut goods, mut stock) = (none.clone(), none);
        goods[self.oats] = wanted;
        stock[self.oats] = held;
        let prices = place.prices_milli.clone();
        let mut store = ck_economy_consumption::internal::food_lots::FoodStore::plain(
            &self.rules,
            place,
            &self.locks,
            &prices,
        )
        .unwrap();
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

#[test]
fn four_of_five_come_out_of_a_second_account_also_on_a_voucher() {
    let mut case = ck_economy_consumption::fixtures::home_stores::Case::new();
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
fn a_job_takes_what_there_is_in_every_account() {
    let case = ck_economy_consumption::fixtures::home_stores::Case::new();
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

type Payment = fn(&Case, &mut PlaceState, u64) -> Result<Ages, DataError>;

/// A wage, and either side of a sale or an exchange.
const PAYMENTS: [Payment; 2] = [
    |case, place, units| {
        crate::trade::pay_from_with_locks(&case.rules, place, 0, case.oats, units, &case.locks)
    },
    |case, place, units| pay_out_of_home(&case.rules, &case.locks, place, 0, case.oats, units),
];

#[test]
fn a_payment_comes_from_the_store_and_then_from_each_account() {
    let case = ck_economy_consumption::fixtures::home_stores::Case::new();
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
fn a_payment_that_fails_at_the_last_storehouse_takes_nothing() {
    let mut case = ck_economy_consumption::fixtures::home_stores::Case::new();
    let key = u32::try_from(case.oats).unwrap();
    // The second storehouse has nothing of what its account says.
    case.place.buildings[case.houses[1]].stock[case.oats] = 0;
    for pay in PAYMENTS {
        let mut place = case.place.clone();
        assert!(pay(&case, &mut place, 5).is_err());
        assert_eq!(place, case.place);
    }
    let parts = ck_economy_consumption::internal::testing::HomeParts::of(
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
    assert!(leave_parts(&parts, &mut place, 0, case.oats).is_err());
    assert_eq!(place, case.place);
}
