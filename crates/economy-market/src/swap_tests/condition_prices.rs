//! Animals are bought, sold and given in payment at what they are worth in their condition (CK-881).

use super::*;
use crate::herd_condition::Condition;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};

fn stands(place: &mut PlaceState, farm: usize, species: usize, points: u32) {
    let condition = Condition {
        points,
        ..Condition::default()
    };
    let conditions = &mut place.buildings[farm].recipe_state.conditions;
    conditions.set(species, condition);
}

fn points(place: &PlaceState, farm: usize) -> u32 {
    place.buildings[farm].recipe_state.conditions.points(0)
}

/// Farms of the first home, each with a cow past its standard in this condition, and a farm of the third that wants `wanted`. Oats are the
/// only payment, and the first wants too few of them to give a cow for them itself. Gives the cows left on each farm, the oats paid, the
/// condition of the buyer's herd and the place afterwards.
fn sell(herds: &[u32], wanted: u64) -> (Vec<u64>, u64, u32, PlaceState) {
    let mut rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 240);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats"]);
    spare(&rules, &mut place, THIRD, "oats", 400);
    let oats = if wanted == 1 { 150 } else { 1000 };
    want(&rules, &mut place, PEASANT, "oats", oats);
    spare(&rules, &mut place, PEASANT, "honey", 1000);
    capacity(&mut rules, &mut place, THIRD, 1_000_000_000);
    let farms = herds
        .iter()
        .map(|&points| {
            let farm = cattle_farm(&rules, &mut place, 8, &[(PEASANT, 1)]);
            stands(&mut place, farm, 0, points);
            farm
        })
        .collect::<Vec<_>>();
    let buyer = cattle_farm(&rules, &mut place, 7 - wanted, &[(THIRD, 1)]);
    let before = stock(&rules, &place, THIRD, "oats");
    // What a save keeps is enough to agree on the same trades.
    let prices = place.prices_milli.clone();
    let bytes = fixtures::world(vec![place.clone()]).to_bytes().unwrap();
    let mut again = EconomyState::from_bytes(&bytes).unwrap().places.remove(0);
    again.prices_milli = prices;
    exchange(&rules, &mut place);
    exchange(&rules, &mut again);
    let result = |place: &PlaceState| {
        let left = farms.iter().map(|&farm| head(place, farm)).collect();
        let paid = before - stock(&rules, place, THIRD, "oats");
        (left, paid, points(place, buyer))
    };
    assert_eq!(result(&place), result(&again));
    let (left, paid, points) = result(&place);
    (left, paid, points, place)
}

#[test]
fn ck881_a_cow_costs_what_its_condition_leaves_of_the_price() {
    let (left, healthy, points, sound) = sell(&[1_000_000], 1);
    assert_eq!((left, points), (vec![7], 1_000_000));
    let (left, half, _, thin) = sell(&[500_000], 1);
    assert_eq!(left, [7]);
    // Three quarters of the price, and the grain is paid in whole bushels.
    assert!((healthy * 3 / 4).abs_diff(half) <= 1, "{healthy} {half}");
    let (_, most, ..) = sell(&[750_000], 1);
    assert!((healthy * 7 / 8).abs_diff(most) <= 1, "{healthy} {most}");
    // The price that the place remembers is that of a healthy cow, whatever was sold.
    assert_eq!(sound.market, thin.market);
}

#[test]
fn ck881_each_herd_has_a_price_of_its_own_and_the_cheaper_cow_goes_first() {
    let (left, both, points, _) = sell(&[1_000_000, 500_000], 2);
    assert_eq!(left, [7, 7]);
    // Five in full condition are joined by one at half and then by one like themselves, each time rounded down.
    assert_eq!(points, 928_570);
    let (left, one, ..) = sell(&[1_000_000, 500_000], 1);
    assert_eq!(left, [8, 7]);
    let (_, sound, ..) = sell(&[1_000_000, 1_000_000], 2);
    // What they are joined to has no part in the price: 1,000 and 750 of every 2,000.
    assert!((sound * 7 / 8).abs_diff(both) <= 2, "{sound} {both}");
    assert!(one * 2 < both, "{one} {both}");
}

#[test]
fn ck881_no_source_gives_a_cow_in_another_condition_than_the_agreed_one() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    let farm = cattle_farm(&rules, &mut place, 8, &[(0, 1)]);
    stands(&mut place, farm, 0, 500_000);
    let cattle = good(&rules, "cattle");
    let exchange = swap::Exchange {
        rules: &rules,
        estate_locks: None,
        accounts: true,
        kept: food_plan::Kept::default(),
    };
    let mut sold = |points| {
        let lot = animal_lots::AnimalLot {
            from: animal_lots::Stand::Building(farm),
            points,
            heads: 1,
        };
        let taken = exchange.pay_animals(&mut place, 0, 0, &lot);
        taken.map(|animals| animals.heads)
    };
    // One at 500,100 would have cost the same, but it is not the one that was offered.
    assert!(sold(500_100).is_err());
    assert!(sold(1_000_000).is_err());
    assert_eq!(sold(500_000).unwrap(), 1);
    assert!(
        exchange
            .pay_source(&mut place, farm + 1, 0, cattle, 1)
            .is_err()
    );
}

#[test]
fn ck881_cows_at_one_price_keep_each_its_own_condition_to_the_herd_that_gets_it() {
    let mut rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 240);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats"]);
    spare(&rules, &mut place, THIRD, "oats", 400);
    want(&rules, &mut place, PEASANT, "oats", 1000);
    spare(&rules, &mut place, PEASANT, "honey", 1000);
    capacity(&mut rules, &mut place, THIRD, 1_000_000_000);
    for points in [500_000, 501_000] {
        let farm = cattle_farm(&rules, &mut place, 8, &[(PEASANT, 1)]);
        stands(&mut place, farm, 0, points);
    }
    let buyers = [(); 2].map(|()| cattle_farm(&rules, &mut place, 6, &[(THIRD, 1)]));
    exchange(&rules, &mut place);
    let got = buyers.map(|farm| (head(&place, farm), points(&place, farm)));
    // Six healthy ones and that cow. Were the two cows mixed on the way, both farms would stand at 928,642.
    assert_eq!(got, [(7, 928_571), (7, 928_714)]);
}
