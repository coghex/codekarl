//! Opinions, compatibility, standing and graded traits.

use super::*;

// --- Opinion ------------------------------------------------------------------------------------------------------

fn bare(id: u64) -> Character {
    person(id, date(750, 1, 1), BALANCED, mind())
}

/// Opinion of `b` by `a` less the opinion of two bare characters (manner 10 + humour 5 = 15 points).
fn extra(a: &Character, b: &Character) -> i64 {
    let base = ck_characters::personality_opinion(shipped(), &bare(1), &bare(2)).expect("opinion");
    assert_eq!(base, 15_000);
    ck_characters::personality_opinion(shipped(), a, b).expect("opinion") - base
}

#[test]
fn opinion_manner_and_humour_compatibility_are_clamped_to_their_maxima() {
    let rules = shipped();
    let apart = |gap: i64| PersonalityRecord {
        manner: [gap; 9],
        ..mind()
    };
    let a = bare(1);
    let manner = |gap: i64| {
        let b = person(2, date(750, 1, 1), BALANCED, apart(gap));
        ck_characters::personality_opinion(rules, &a, &b).unwrap() - 5000
    };
    assert_eq!(manner(0), 10_000);
    assert_eq!(manner(9000), 1000);
    assert_eq!(manner(10_000), 0);
    assert_eq!(manner(30_000), -10_000, "-20 is clamped to -10");
    assert_eq!(manner(-7000), 3000, "distance, not difference");
    let humour = |gap: i64| {
        let b = person(
            2,
            date(750, 1, 1),
            [5000 + gap, 5000 - gap, 5000 + gap, 5000 - gap],
            mind(),
        );
        ck_characters::personality_opinion(rules, &a, &b).unwrap() - 10_000
    };
    assert_eq!(humour(0), 5000);
    assert_eq!(humour(2000), 3000);
    assert_eq!(humour(5000), 0);
    assert_eq!(humour(-5000), 0);
    // a gap beyond the humour range cannot be built (values are held to 0..10), so check the clamp on the record directly.
    let far = person(2, date(750, 1, 1), [0, 10_000, 0, 10_000], mind());
    let mid = person(3, date(750, 1, 1), [10_000, 0, 10_000, 0], mind());
    assert_eq!(
        ck_characters::personality_opinion(rules, &far, &mid).unwrap(),
        10_000 - 5000
    );
    // manner is a mean over nine pairs, rounded to the nearest thousandth: (90 - 1) / 9 = 9.889.
    let one = person(
        2,
        date(750, 1, 1),
        BALANCED,
        PersonalityRecord {
            manner: [1000, 0, 0, 0, 0, 0, 0, 0, 0],
            ..mind()
        },
    );
    assert_eq!(
        ck_characters::personality_opinion(rules, &a, &one).unwrap(),
        10_000 - 111 + 5000
    );
}

#[test]
fn opinion_counts_the_others_standing_up_to_a_cap() {
    let standing = |honour, fame, popularity| {
        person(
            2,
            date(750, 1, 1),
            BALANCED,
            PersonalityRecord {
                honour,
                fame,
                popularity,
                ..mind()
            },
        )
    };
    // 0.10 x 10 + 0.05 x 20 + 0.05 x 40 = 4 points.
    assert_eq!(extra(&bare(1), &standing(10_000, 20_000, 40_000)), 4000);
    assert_eq!(extra(&bare(1), &standing(-10_000, 0, 0)), -1000);
    assert_eq!(
        extra(&bare(1), &standing(0, 1, 0)),
        0,
        "0.05 thousandths rounds to nothing"
    );
    assert_eq!(
        extra(&bare(1), &standing(0, 10, 0)),
        1,
        "a half rounds away from zero"
    );
    assert_eq!(extra(&bare(1), &standing(0, -10, 0)), -1);
    // the three together are clamped to plus or minus 20, near the representation bound too.
    assert_eq!(extra(&bare(1), &standing(1_000_000, 0, 0)), 20_000);
    assert_eq!(
        extra(&bare(1), &standing(i64::MAX, i64::MAX, i64::MAX)),
        20_000
    );
    assert_eq!(
        extra(&bare(1), &standing(i64::MIN, i64::MIN, i64::MIN)),
        -20_000
    );
    assert_eq!(
        extra(&bare(1), &standing(0, i64::MAX, i64::MIN)),
        0,
        "equal weights offset before the clamp"
    );
    // it is the other's standing that counts.
    assert_eq!(extra(&standing(10_000, 20_000, 40_000), &bare(2)), 0);
}

#[test]
fn opinion_adds_a_term_for_each_of_the_others_graded_traits() {
    let with = |name: &str, level: u8| {
        let mut b = bare(2);
        b.genetics.level.insert(name.to_owned(), level);
        b
    };
    let beauty = [0, 5000, 10_000, 15_000, 20_000, 25_000];
    let ill = [0, -5000, -10_000, -15_000, -20_000, -25_000];
    let fool = [5000, 5000, 10_000, 10_000, 15_000, 20_000];
    let madness = [-2000, -4000, -6000, -8000, -10_000, -12_000];
    for level in 1..=6_u8 {
        let index = usize::from(level) - 1;
        assert_eq!(
            extra(&bare(1), &with("beauty", level)),
            beauty[index],
            "beauty {level}"
        );
        assert_eq!(
            extra(&bare(1), &with("ill_favoured", level)),
            ill[index],
            "ill_favoured {level}"
        );
        assert_eq!(
            extra(&bare(1), &with("fool", level)),
            fool[index],
            "fool {level}"
        );
        assert_eq!(
            extra(&bare(1), &with("madness", level)),
            madness[index],
            "madness {level}"
        );
    }
    assert_eq!(
        extra(&bare(1), &with("beauty", 0)),
        0,
        "level 0 adds nothing"
    );
    assert_eq!(extra(&bare(1), &with("fool", 0)), 0);
    // rage fits and drunkard are the character's own levels.
    let rage = [-2000, -5000, -8000, -10_000, -15_000, -20_000];
    let drunk = [10_000, 5000, 0, -5000, -10_000, -20_000];
    for level in 1..=6_u8 {
        let index = usize::from(level) - 1;
        let mut b = bare(2);
        b.personality.rage_fits = level;
        assert_eq!(extra(&bare(1), &b), rage[index], "rage fits {level}");
        let mut b = bare(2);
        b.personality.drunkard = level;
        assert_eq!(extra(&bare(1), &b), drunk[index], "drunkard {level}");
    }
    // melancholy is not an opinion term.
    let mut b = bare(2);
    b.personality.melancholy = 6;
    assert_eq!(extra(&bare(1), &b), 0);
}

#[test]
fn a_fool_in_power_counts_by_the_office_marker_until_titles() {
    let mut ruler = bare(2);
    ruler.genetics.level.insert("fool".to_owned(), 6);
    assert_eq!(
        extra(&bare(1), &ruler),
        20_000,
        "an ordinary fool of level 6"
    );
    ruler.office = Some(Office::Ruler);
    // 20 + (-15 x power 2) = -10
    assert_eq!(extra(&bare(1), &ruler), -10_000);
    ruler.genetics.level.insert("fool".to_owned(), 1);
    assert_eq!(extra(&bare(1), &ruler), 5000 + -3000 * 2);
    // any other office counts 0.
    ruler.office = Some(Office::Heir);
    assert_eq!(extra(&bare(1), &ruler), 5000);
    ruler.office = Some(Office::HighCleric);
    assert_eq!(extra(&bare(1), &ruler), 5000);
}

#[test]
fn two_drunkards_add_the_kinship_by_the_lower_level() {
    let drunk = |id, level| {
        let mut c = bare(id);
        c.personality.drunkard = level;
        c
    };
    // two SSS: -20 + 40 = +20.
    assert_eq!(extra(&drunk(1, 6), &drunk(2, 6)), 20_000);
    // a SSS opinion of a C: the C's term 10 plus the kinship of the lower level (C) 5; and the other way round -20 + 5.
    assert_eq!(extra(&drunk(1, 6), &drunk(2, 1)), 15_000);
    assert_eq!(extra(&drunk(1, 1), &drunk(2, 6)), -15_000);
    // only one drunkard: no kinship.
    assert_eq!(extra(&drunk(1, 6), &bare(2)), 0);
    assert_eq!(extra(&bare(1), &drunk(2, 6)), -20_000);
    assert_eq!(extra(&drunk(1, 3), &drunk(2, 3)), 15_000);
}

#[test]
fn reading_opinion_changes_nothing() {
    let mut a = bare(1);
    a.personality.honour = 5;
    let mut b = bare(2);
    b.personality.drunkard = 2;
    let store = store_of(vec![a, b]);
    let before = bytes(&store);
    let first = store.personality_opinion(shipped(), 1, 2).unwrap();
    assert_eq!(store.personality_opinion(shipped(), 1, 2), Ok(first));
    assert_ne!(store.personality_opinion(shipped(), 2, 1), Ok(first + 1));
    assert_eq!(bytes(&store), before);
    assert_eq!(
        store.personality_opinion(shipped(), 1, 9),
        Err(Error::MissingCharacter)
    );
    assert_eq!(
        store.personality_opinion(shipped(), 9, 1),
        Err(Error::MissingCharacter)
    );
}

#[test]
fn opinion_standing_with_extreme_weights_is_held_to_the_cap_without_overflow() {
    let weighted = |weights: [i64; 3], standing: [i64; 3]| {
        let data = fixture(|data| {
            data.opinion.honour_weight = weights[0];
            data.opinion.fame_weight = weights[1];
            data.opinion.popularity_weight = weights[2];
        });
        let b = person(
            2,
            date(750, 1, 1),
            BALANCED,
            PersonalityRecord {
                honour: standing[0],
                fame: standing[1],
                popularity: standing[2],
                ..mind()
            },
        );
        ck_characters::personality_opinion(&data, &bare(1), &b).expect("a valid case never fails")
            - 15_000
    };
    // three products of 2^126: their sum overflows 128 bits, the cap decides.
    assert_eq!(weighted([i64::MIN; 3], [i64::MIN; 3]), 20_000);
    assert_eq!(weighted([i64::MAX; 3], [i64::MIN; 3]), -20_000);
    // two positive terms that overflow together, then a negative one: the sum is still far past the cap.
    assert_eq!(
        weighted([i64::MIN; 3], [i64::MIN, i64::MIN, i64::MAX]),
        20_000
    );
    // exact cancellation is kept: equal and opposite terms give nothing.
    assert_eq!(
        weighted([i64::MAX, i64::MAX, 0], [i64::MAX, i64::MIN + 1, 0]),
        0
    );
}
