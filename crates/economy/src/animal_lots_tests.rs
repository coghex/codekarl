use super::*;

fn lot(building: usize, points: u32, heads: u64) -> AnimalLot {
    AnimalLot {
        from: Stand::Building(building),
        points,
        heads,
    }
}

#[test]
fn ck881_the_first_of_a_list_are_worth_what_those_are() {
    let lots = vec![lot(0, FULL, 1), lot(1, 500_000, 1), lot(2, FULL, 1)];
    let mut left = lots.clone();
    let two = take_first(&mut left, 2);
    assert_eq!((worth(&two, 2400), worth(&left, 2400)), (4200, 2400));
    assert_eq!(left, lots[2..]);
    // Only what stood there leaves, and only as far as it is there.
    let mut left = lots.clone();
    remove(&mut left, &[lot(1, 500_000, 3), lot(2, 999_999, 1)]);
    assert_eq!(left, [lots[0], lots[2]]);
    // The price of a large reference is not rounded to whole thousands.
    let large = u128::MAX / 1000 * 1000 + 7;
    assert_eq!(worth_at(large, 750), large / 1000 * 750 + 5);
}

#[test]
fn ck881_animals_on_their_way_stay_apart_until_they_reach_one_destination() {
    let of = |points| HerdTransfer::standing(2, 0, points, 0);
    let mut arrivals = Arrivals::of(Stand::Job(3), of(500_000));
    arrivals.push(Stand::Job(4), of(501_000));
    assert_eq!(arrivals.take(1).unwrap().condition(), 500_000);
    // The next two come from both jobs, and the last from the second alone.
    assert_eq!(arrivals.take(2).unwrap().condition(), 500_500);
    assert!(arrivals.clone().take(2).is_err());
    assert_eq!(arrivals.rest().unwrap().condition(), 501_000);
    assert!(arrivals.is_empty());
}
