//! What the other buildings have to spare counts in the forecast (CK-776 slice 3).

use super::chain_support::{FarmOf, method_at, place_of};
use super::chains::{Case, coast, named, with_cows};
use super::*;
use crate::tests::good_at;

const YEAR: u16 = 769;

pub(super) const PAN: FarmOf<'static> = FarmOf {
    levels: &[("salt_boiling", 1)],
    units: 2,
    // A level without tools makes less.
    stock: &[("iron_tools", 100)],
};

const TURF: FarmOf<'static> = FarmOf {
    levels: &[("turf_cutting", 1)],
    units: 5,
    stock: &[],
};

/// What is to spare for the farm at `index`, and its forecast with it.
pub(super) fn forecast(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
) -> (Vec<Fraction>, JointProjection) {
    let quality = crate::FarmlandQuality::uniform(1000);
    let prices = vec![7; rules.goods.len()];
    let jobs = BTreeMap::new();
    let base = wanted_base(rules, place, &jobs, 1, &quality, YEAR, &prices, None).unwrap();
    let spare = with_lots(
        to_spare(rules, &base, index).unwrap(),
        &place.buildings[index],
    );
    let context = LookUpkeep {
        place,
        quality: &quality,
        reserved: &base.survival_reserves[index],
        spare: &spare,
        salting: None,
    };
    let building = &place.buildings[index];
    let def = definition(rules, building).unwrap();
    let year = current_joint_projection(rules, building, def, YEAR, 1, &prices, &context).unwrap();
    (spare, year)
}

pub(super) fn whole(amount: &Fraction) -> u128 {
    let (whole, _) = amount.numerator.divmod(&amount.denominator);
    whole.to_u128().unwrap()
}

#[test]
fn a_pan_burns_what_the_homes_leave_of_a_neighbours_turf() {
    let rules = crate::fixtures::shipped();
    let (salt, peat) = (good_at(&rules, "sea_salt"), good_at(&rules, "peat"));
    let mut place = place_of(&rules, &[PAN, TURF]);
    let (spare, year) = forecast(&rules, &place, 0);
    assert!(spare[peat].positive());
    // It makes what a pan with its own year of peat makes, but for the units its store keeps back.
    let mut stocked = place.clone();
    stocked.buildings[0].stock[peat] = 1000;
    let own = whole(&forecast(&rules, &stocked, 0).1.output[salt]);
    let boiled = whole(&year.output[salt]);
    assert!(
        own > 1000 && boiled <= own && boiled > own * 99 / 100,
        "{boiled} {own}"
    );
    // A full year of the pan burns 388.62 of fuel, and a load of peat gives 0.7.
    let fuel: u128 = rules
        .goods
        .iter()
        .zip(&year.used)
        .map(|(good, units)| good.category_supplied("fuel", u128::from(*units)))
        .sum();
    assert!((380_000..=390_000).contains(&fuel), "{fuel}");
    let used: u64 = year.used.iter().sum();
    assert!(
        year.debit
            .cmp(&Fraction::integer(u128::from(used) * 7))
            .is_ge()
    );
    // The homes burn all of it.
    place.pops[0].workers = 4000;
    let (spare, year) = forecast(&rules, &place, 0);
    assert!(
        spare
            .iter()
            .zip(&rules.goods)
            .all(|(units, good)| { !units.positive() || good.category_supplied("fuel", 1) == 0 })
    );
    assert_eq!(year.output[salt], Fraction::integer(0));
}

#[test]
fn a_farm_is_never_spared_its_own_turf() {
    let rules = crate::fixtures::shipped();
    let peat = good_at(&rules, "peat");
    let place = place_of(&rules, &[TURF, PAN]);
    assert!(!forecast(&rules, &place, 0).0[peat].positive());
    assert!(forecast(&rules, &place, 1).0[peat].positive());
    let farm = Case {
        rules: &rules,
        place,
        land: coast(),
        forecast: &[],
    };
    // Its turf level gone, nothing in the place feeds the pan.
    assert_eq!(farm.set(&["turf_cutting"], "salt_boiling", 1), None);
}

#[test]
fn what_the_store_has_no_room_for_is_offered_again() {
    let rules = crate::fixtures::shipped();
    let salt = good_at(&rules, "sea_salt");
    let mut place = place_of(
        &rules,
        &[FarmOf {
            levels: &[("fish_curing", 1)],
            units: 1,
            stock: &[],
        }],
    );
    let farm = &mut place.buildings[0];
    let def = definition(&rules, farm).unwrap();
    let mut spare = vec![Fraction::integer(0); rules.goods.len()];
    spare[salt] = Fraction::integer(2500);
    let prices = vec![7; rules.goods.len()];
    let mut allocations = Allocations::new(&rules, def, farm, &spare, YEAR, &prices).unwrap();
    let mut received = Vec::new();
    for month in 1..=12 {
        // The store empties as it salts; in January it is full of other things.
        farm.stock.fill(0);
        if month == 1 {
            for good in (0..rules.goods.len()).filter(|good| *good != salt) {
                crate::receive_building(&rules, farm, good, 10_000_000).unwrap();
            }
        }
        allocations.offer(&rules, farm, month).unwrap();
        received.push(farm.stock[salt]);
    }
    assert_eq!(received[0], 0);
    assert!(received.iter().all(|units| *units < 2500 / 4));
    // February alone uses 28 days of the 3,041 pounds a year, 233 of them.
    assert!(received[1] > 233);
    assert_eq!(received.iter().sum::<u64>(), 2500);
}

#[test]
fn a_neighbours_pan_without_fuel_spares_no_salt() {
    let rules = crate::fixtures::shipped();
    let dairy = FarmOf {
        levels: &[("cattle_herding", 1), ("milking", 1)],
        units: 10,
        stock: &[],
    };
    let idle = with_cows(&rules, place_of(&rules, &[dairy, PAN]));
    let farm = Case {
        rules: &rules,
        place: idle,
        land: coast(),
        forecast: &[],
    };
    let chain = [
        ("salt_boiling", 1),
        ("turf_cutting", 1),
        ("cheese_making", 1),
    ];
    assert_eq!(farm.set(&[], "cheese_making", 1), named(&chain, &[]));
}

#[test]
fn cheese_is_made_alone_from_a_neighbours_spare_salt() {
    let rules = crate::fixtures::shipped();
    let dairy = FarmOf {
        levels: &[("cattle_herding", 1), ("milking", 1)],
        units: 4,
        stock: &[],
    };
    let pan = FarmOf {
        stock: &[("iron_tools", 100), ("peat", 1000)],
        ..PAN
    };
    let place = with_cows(&rules, place_of(&rules, &[dairy, pan]));
    let farm = Case {
        rules: &rules,
        place: place.clone(),
        land: coast(),
        forecast: &[],
    };
    assert_eq!(
        farm.set(&[], "cheese_making", 1),
        named(&[("cheese_making", 1)], &[])
    );
    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(&rules, "cow_cheese")] = 1000;
    let jobs = BTreeMap::from([("cow_cheese".to_owned(), 1_000_000)]);
    let land = coast();
    let look = look_in_year(&rules, &place, &land, 0, 12, Some(YEAR), &prices, &jobs).unwrap();
    let answer = &look.moves[look.answer.unwrap()];
    assert_eq!(answer.method, method_at(&rules, "cheese_making"));
    assert!(answer.plan.as_ref().unwrap().feeders.is_empty());
}
