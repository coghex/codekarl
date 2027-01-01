//! Tests of herd condition (CK-886).

use std::collections::BTreeMap;

use ck_sim::Canonical;

use super::*;
use crate::animal_lots::{self, AnimalLot, Stand};

/// A group outside any building.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Lot {
    heads: u64,
    fleece: BTreeMap<String, u64>,
    conditions: Conditions,
}

impl Lot {
    fn new(heads: u64, points: u32, starving: u32) -> Self {
        let mut lot = Self {
            heads,
            ..Self::default()
        };
        lot.conditions.set(
            0,
            Condition {
                points,
                starving,
                ..Condition::default()
            },
        );
        lot
    }

    fn group(&mut self) -> Group<'_> {
        Group {
            species: 0,
            name: "sheep",
            heads: &mut self.heads,
            fleece: &mut self.fleece,
            conditions: &mut self.conditions,
        }
    }

    fn condition(&self) -> Condition {
        self.conditions.of(0)
    }
}

#[test]
fn ck886_products_follow_the_table_between_its_rows() {
    let gives = |points| {
        [Give::Milk, Give::Births, Give::Meat, Give::Tallow].map(|give| share_pm(points, give))
    };
    assert_eq!(gives(1_000_000), [1000; 4]);
    assert_eq!(gives(750_000), [1000; 4]);
    assert_eq!(gives(625_000), [750, 625, 875, 750]);
    assert_eq!(gives(500_000), [500, 250, 750, 500]);
    assert_eq!(gives(499_999), [499, 249, 749, 499]);
    assert_eq!(gives(250_000), [0, 0, 500, 100]);
    assert_eq!(gives(0), [0, 0, 250, 0]);
}

#[test]
fn ck886_a_joined_group_takes_the_average_condition() {
    let mut herd = Lot::new(12, 900_000, 0);
    let mut arriving = Lot::new(4, 300_000, 0);
    let all = arriving.group().take(4).unwrap();
    assert_eq!(arriving, Lot::default());
    assert_eq!(herd.group().put(all).unwrap(), 0);
    assert_eq!((herd.heads, herd.condition().points), (16, 750_000));

    let mut herd = Lot::new(1, 700_001, 0);
    let one = Lot::new(1, 701_002, 0).group().take(1).unwrap();
    herd.group().put(one).unwrap();
    assert_eq!(herd.condition().points, 700_501);

    // Arrivals that come at once are counted at once, so their order and their rounding do not matter.
    let mut arrivals = Lot::new(1, 700_001, 0).group().take(1).unwrap();
    arrivals
        .join(Lot::new(1, 700_002, 0).group().take(1).unwrap())
        .unwrap();
    let mut herd = Lot::new(1, 700_000, 0);
    herd.group().put(arrivals).unwrap();
    assert_eq!(herd.condition().points, 700_001);
}

#[test]
fn ck886_leaving_animals_take_their_part_of_the_deaths_owed() {
    let mut herd = Lot::new(10, 200_000, 1_999_999);
    herd.fleece.insert("sheep".into(), 1000);
    let part = herd.group().take(3).unwrap();
    assert_eq!(
        (part.heads, part.fleece, part.condition()),
        (3, 300, 200_000)
    );
    assert_eq!(part.starving, 599_999);
    assert_eq!((herd.heads, herd.fleece["sheep"]), (7, 700));
    assert_eq!(herd.condition().starving, 1_400_000);
    // The last to go take all that is left, and an empty group has no condition.
    let rest = herd.group().take(7).unwrap();
    assert_eq!(rest.starving, 1_400_000);
    assert!(herd.conditions.is_empty());
    // Deaths that together make a whole head happen at the joining, once.
    let mut herd = Lot::new(10, 200_000, 1_300_000);
    let other = Lot::new(10, 200_000, 1_300_000).group().take(10).unwrap();
    assert_eq!(herd.group().put(other).unwrap(), 1);
    assert_eq!((herd.heads, herd.condition().starving), (19, 100_000));
}

#[test]
fn ck886_a_day_of_feed_moves_the_condition() {
    let day = |points, fed_pm| {
        let mut condition = Condition {
            points,
            ..Condition::default()
        };
        assert_eq!(condition.feed(10, fed_pm, 7_680_101).unwrap(), 0);
        assert_eq!((condition.fed_on, condition.fed_pm), (7_680_101, fed_pm));
        condition.points
    };
    assert_eq!(day(600_000, 1000), 605_000);
    assert_eq!(day(600_000, 800), 599_000);
    assert_eq!(day(600_000, 500), 590_000);
    assert_eq!(day(600_000, 0), 575_000);
    assert_eq!(day(998_000, 1000), FULL);
    let mut condition = Condition::default();
    assert!(condition.feed(10, 1001, 7_680_101).is_err());
}

#[test]
fn ck886_the_weak_starve_by_parts_of_a_head_and_give_nothing() {
    let mut herd = Lot::new(100, 260_000, 0);
    herd.fleece.insert("sheep".into(), 100_000);
    let mut condition = herd.condition();
    // To 250 points nobody dies. At 225 points a hundred animals owe one head a day.
    assert_eq!(condition.feed(100, 500, 7_680_101).unwrap(), 0);
    assert_eq!((condition.points, condition.starving), (250_000, 0));
    let dead = condition.feed(100, 0, 7_680_102).unwrap();
    assert_eq!(
        (dead, condition.points, condition.starving),
        (1, 225_000, 0)
    );
    herd.conditions.set(0, condition);
    herd.group().starve(dead).unwrap();
    assert_eq!((herd.heads, herd.fleece["sheep"]), (99, 99_000));
    assert_eq!(herd.condition().starved, 1);
    // Half fed from there: 99 heads that lack 35 points owe 1.386 of a head.
    let mut condition = herd.condition();
    assert_eq!(condition.feed(99, 500, 7_680_103).unwrap(), 1);
    assert_eq!(condition.starving, 965_000);
    // Without any condition the whole group is lost.
    condition.points = 20_000;
    assert_eq!(condition.feed(98, 0, 7_680_104).unwrap(), 98);
}

#[test]
fn ck886_other_deaths_take_what_their_animals_owed() {
    let mut herd = Lot::new(10, 200_000, 1_000_000);
    retire(&mut herd.conditions, 0, 12, 3, 9);
    assert_eq!(herd.condition().starving, 750_000);
    retire(&mut herd.conditions, 0, 9, 9, 0);
    assert!(herd.conditions.is_empty());
}

#[test]
fn ck886_a_carcass_gives_meat_and_tallow_by_condition_and_the_rest_whole() {
    let rules = crate::fixtures::shipped();
    let healthy = ["beef", "tallow", "hides", "bone", "wool"]
        .into_iter()
        .zip([220_000, 12_000, 1000, 100_000, 2000])
        .map(|(good, amount)| (good.to_owned(), amount))
        .collect::<BTreeMap<_, _>>();
    let at = |points| {
        carcass_milli(&rules, &healthy, points)
            .into_values()
            .collect::<Vec<_>>()
    };
    // In the order of their names: beef, bone, hides, tallow, wool.
    assert_eq!(at(FULL), [220_000, 100_000, 1000, 12_000, 2000]);
    assert_eq!(at(500_000), [165_000, 100_000, 1000, 6000, 2000]);
    assert_eq!(carcass_units(&rules, "beef", 220, 3, 500_000), Some(495));
}

#[test]
fn ck886_only_possible_groups_are_accepted_and_kept_through_a_save() {
    let today = 7_680_110;
    let mut lot = Lot::new(5, 200_000, 2_499_999);
    let mut condition = lot.condition();
    (condition.fed_on, condition.fed_pm, condition.starved) = (today, 640, 2);
    lot.conditions.set(0, condition);
    assert!(lot.conditions.valid(&[5], Fed::Home(today)));
    let bytes = lot.conditions.to_bytes().unwrap();
    assert_eq!(Conditions::from_bytes(&bytes).unwrap(), lot.conditions);
    assert!(!lot.conditions.valid(&[0], Fed::Home(today)));
    assert!(!lot.conditions.valid(&[5], Fed::Home(today - 1)));
    for wrong in [
        Condition {
            points: 0,
            ..condition
        },
        Condition {
            points: FULL + 1,
            ..condition
        },
        Condition {
            starving: 2_500_000,
            ..condition
        },
        Condition {
            fed_pm: 1001,
            ..condition
        },
        Condition {
            fed_on: 7_680_100,
            ..condition
        },
    ] {
        assert!(!wrong.valid(5, today), "{wrong:?}");
    }
}

#[test]
fn ck886_wool_is_paid_by_the_fleece_alone_and_the_starved_pay_none() {
    let rules = crate::fixtures::shipped();
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    let given = |points, fleece| {
        let animals = HerdTransfer::standing(3, fleece, points, 0);
        let goods = carcasses(&rules, sheep, &animals).unwrap();
        ["mutton", "sheepskins", "wool"].map(|id| {
            let good = rules.good_index_by_id(id).unwrap();
            goods
                .iter()
                .filter(|(given, _)| *given == good)
                .map(|(_, units)| units)
                .sum::<u64>()
        })
    };
    // A full year's fleece gives a pound and a half.
    assert_eq!(given(FULL, 36_000), [102, 3, 4]);
    assert_eq!(given(500_000, 36_000), [76, 3, 4]);
    assert_eq!(given(500_000, 16_000), [76, 3, 2]);
    assert_eq!(given(FULL, 0), [102, 3, 0]);
}

#[test]
fn ck886_residents_keep_their_own_feeding_when_others_join_them() {
    let fed = |heads, fed_on, fed_pm| {
        let mut lot = Lot::new(heads, 600_000, 0);
        lot.conditions.set(
            0,
            Condition {
                fed_on,
                fed_pm,
                ..lot.condition()
            },
        );
        lot
    };
    let joined = |mut herd: Lot, on, pm| {
        let arriving = fed(1, on, pm).group().take(1).unwrap();
        herd.group().put(arriving).unwrap();
        let condition = herd.condition();
        (condition.fed_on, condition.fed_pm, condition.new_here)
    };
    let (yesterday, today) = (7_680_109, 7_680_110);
    assert_eq!(joined(fed(9, today, 0), today, 1000), (today, 0, false));
    assert_eq!(joined(fed(9, today, 0), yesterday, 1000), (today, 0, false));
    assert_eq!(
        joined(Lot::default(), yesterday, 700),
        (yesterday, 700, true)
    );
}

#[test]
fn ck881_an_animal_fetches_half_of_its_price_at_nothing_and_all_of_it_at_full_condition() {
    let points = [1_000_000, 750_000, 500_000, 250_000, 0];
    assert_eq!(points.map(price_pm), [1000, 875, 750, 625, 500]);
    // Interpolated from every saved point, and only then rounded down.
    assert_eq!([999_999, 833_333, 501_999].map(price_pm), [999, 916, 750]);
    assert_eq!(
        points.map(|points| worth(2400, points)),
        [2400, 2100, 1800, 1500, 1200]
    );
    // Each head is rounded down for itself: four at 2.25 cost 8. None with a price is free.
    assert_eq!(4 * worth(3, 500_000), 8);
    assert_eq!((worth(1, 0), worth(0, 0)), (1, 0));
    // Two at half and a healthy one cost 6,000. Averaged with three healthy ones they would cost more.
    let of = |building, points, heads| AnimalLot {
        from: Stand::Building(building),
        points,
        heads,
    };
    let lots = [of(0, 500_000, 2), of(1, FULL, 1)];
    assert_eq!(animal_lots::worth(&lots, 2400), 6000);
    let mut herd = Lot::new(4, FULL, 0);
    herd.group()
        .put(Lot::new(2, 500_000, 0).group().take(2).unwrap())
        .unwrap();
    assert_eq!(herd.condition().points, 833_333);
    let mut left = lots.to_vec();
    assert_eq!(animal_lots::take_first(&mut left, 1), [of(0, 500_000, 1)]);
    assert_eq!(left, [of(0, 500_000, 1), of(1, FULL, 1)]);
}
