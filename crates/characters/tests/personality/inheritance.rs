//! Founder and child personality draws, culture and determinism.

use super::*;

// --- Birth --------------------------------------------------------------------------------------------------------

/// Mean and standard deviation (rounded to whole thousandths) of `values`, integer arithmetic only.
fn mean_and_sd(values: &[i64]) -> (i64, i64) {
    let n = i128::try_from(values.len()).expect("count");
    let mean = values.iter().map(|v| i128::from(*v)).sum::<i128>() / n;
    let variance = values
        .iter()
        .map(|v| (i128::from(*v) - mean).pow(2))
        .sum::<i128>()
        / n;
    (
        i64::try_from(mean).expect("fits"),
        i64::try_from(variance.isqrt()).expect("fits"),
    )
}

fn founders(data: &Personality, count: usize, place: &str, seed: u64) -> CharacterStore {
    let mut store = CharacterStore::default();
    let ctx = context(data, seed);
    for index in 0..count {
        let sex = if index % 2 == 0 {
            Sex::Male
        } else {
            Sex::Female
        };
        store
            .create_founder(&ctx, new(sex, place), &irish(), &Pops)
            .expect("founder");
    }
    store
}

fn column(store: &CharacterStore, pair: usize) -> Vec<i64> {
    store
        .iter()
        .map(|c| {
            if pair < 7 {
                c.personality.vice[pair]
            } else {
                c.personality.manner[pair - 7]
            }
        })
        .collect()
}

#[test]
fn a_founders_pairs_centre_on_the_culture_mean_with_the_spread() {
    let data = fixture(|data| {
        data.culture_means.get_mut("ulaid").unwrap()[1] = 1000; // greed_charity
        data.culture_means.get_mut("ulaid").unwrap()[7] = -8000; // guarded_open
    });
    let store = founders(&data, 3000, "a", 11);
    let (greed, greed_sd) = mean_and_sd(&column(&store, 1));
    let (open, open_sd) = mean_and_sd(&column(&store, 7));
    // standard error of the mean: 2400 / sqrt(3000) = 44, 6400 / sqrt(3000) = 117; tolerances are about four of them.
    assert!((greed - 1000).abs() <= 180, "vice mean {greed}");
    assert!((open + 8000).abs() <= 470, "manner mean {open}");
    // the spread: within 6% (the standard error of a standard deviation is about 1.3%; clamping trims the vice a little).
    assert!(
        (greed_sd - 2400).abs() <= 2400 * 6 / 100 + 60,
        "vice spread {greed_sd}"
    );
    assert!(
        (open_sd - 6400).abs() <= 6400 * 6 / 100,
        "manner spread {open_sd}"
    );
    // every pair has its own draw: the nine and seven columns are not copies of each other.
    assert_ne!(column(&store, 1), column(&store, 2));
}

#[test]
fn vice_virtue_is_held_to_seven_and_a_manner_beyond_twenty_is_kept() {
    let data = fixture(|data| {
        data.culture_means.get_mut("ulaid").unwrap()[0] = 6900;
        data.culture_means.get_mut("ulaid").unwrap()[7] = 20_000;
    });
    let store = founders(&data, 600, "a", 5);
    let vice = column(&store, 0);
    assert!(vice.iter().all(|v| (-7000..=7000).contains(v)));
    assert!(
        vice.contains(&7000),
        "clamped draws sit exactly on the bound"
    );
    let manner = column(&store, 7);
    assert!(
        manner.iter().any(|v| *v > 20_000),
        "manner is stored unbounded"
    );
    // a manner mean of +24 with no spread is kept as +24 and feeds opinion unclamped.
    let exact = fixture(|data| {
        data.manner_spread = 0;
        data.culture_means.get_mut("ulaid").unwrap()[7] = 24_000;
    });
    let kept = founders(&exact, 2, "a", 3);
    assert!(kept.iter().all(|c| c.personality.manner[0] == 24_000));
    let mut a = person(1, date(750, 1, 1), BALANCED, mind());
    let b = person(
        2,
        date(750, 1, 1),
        BALANCED,
        PersonalityRecord {
            manner: [24_000, 0, 0, 0, 0, 0, 0, 0, 0],
            ..mind()
        },
    );
    // (9 x 10 - 24) / 9 = 7.333 plus the humour compatibility 5: clamping the 24 to 20 would give 7.778.
    assert_eq!(
        ck_characters::personality_opinion(shipped(), &a, &b),
        Ok(7333 + 5000)
    );
    a.personality.manner[0] = 24_000;
    assert_eq!(
        ck_characters::personality_opinion(shipped(), &a, &b),
        Ok(10_000 + 5000)
    );
}

#[test]
fn birth_defaults_are_zero_for_stress_standing_and_the_trait_levels() {
    let data = shipped();
    let ctx = context(data, 9);
    let mut store = CharacterStore::default();
    let father = store
        .create_founder(&ctx, new(Sex::Male, "a"), &irish(), &Pops)
        .unwrap();
    let mother = store
        .create_founder(&ctx, new(Sex::Female, "a"), &irish(), &Pops)
        .unwrap();
    let none = archive("defaults");
    let child = store
        .state_create_child(
            &ctx,
            new(Sex::Male, "a"),
            &irish(),
            &Lineage {
                father,
                mother,
                archive: &none,
            },
            &Pops,
        )
        .unwrap();
    for id in [father, mother, child] {
        let c = mind_of(&store, id);
        assert_eq!(
            (
                c.stress,
                c.popularity,
                c.fame,
                c.honour,
                c.drunkard,
                c.rage_fits,
                c.melancholy
            ),
            (0, 0, 0, 0, 0, 0, 0)
        );
    }
}

#[test]
fn a_child_of_extreme_parents_regresses_halfway_toward_its_pops_culture_mean() {
    // The parents' pop is Irish (mean 0), the child's pop Pictish (mean +10 on guarded_open).
    let data = fixture(|data| {
        data.culture_means.get_mut("cruthin").unwrap()[7] = 10_000;
    });
    let ctx = context(&data, 21);
    let extreme = PersonalityRecord {
        manner: [-20_000, 0, 0, 0, 0, 0, 0, 0, 0],
        ..mind()
    };
    let mut father = person(1, date(730, 1, 1), BALANCED, extreme);
    let mut mother = person(2, date(731, 1, 1), BALANCED, extreme);
    mother.sex = Sex::Female;
    father.sex = Sex::Male;
    let none = archive("regress");
    let mut store = store_of(vec![father, mother]);
    let lineage = Lineage {
        father: 1,
        mother: 2,
        archive: &none,
    };
    let mut open = Vec::new();
    for _ in 0..1500 {
        let id = store
            .state_create_child(&ctx, new(Sex::Male, "b"), &irish(), &lineage, &Pops)
            .expect("child");
        open.push(mind_of(&store, id).manner[0]);
    }
    // 10 + 0.5 x (-20 - 10) = -5; the noise has spread 6.4 x 0.935 = 5.98 (standard error 154): within about five.
    let (mean, sd) = mean_and_sd(&open);
    assert!((mean + 5000).abs() <= 700, "child mean {mean}");
    assert!((sd - 5984).abs() <= 450, "child spread {sd}");
    // the culture of the *child's* pop is what counts: the same children born into the Irish pop centre on -10.
    let mut at_home = Vec::new();
    for _ in 0..1500 {
        let id = store
            .state_create_child(&ctx, new(Sex::Male, "a"), &irish(), &lineage, &Pops)
            .expect("child");
        at_home.push(mind_of(&store, id).manner[0]);
    }
    let (home_mean, _) = mean_and_sd(&at_home);
    assert!((home_mean + 10_000).abs() <= 700, "home mean {home_mean}");
}

#[test]
fn an_unknown_parent_is_a_founder_of_the_childs_pop_culture() {
    let data = fixture(|data| {
        data.culture_means.get_mut("cruthin").unwrap()[7] = 10_000;
    });
    let ctx = context(&data, 33);
    let mut father = person(
        1,
        date(730, 1, 1),
        BALANCED,
        PersonalityRecord {
            manner: [-20_000, 0, 0, 0, 0, 0, 0, 0, 0],
            ..mind()
        },
    );
    father.sex = Sex::Male;
    let none = archive("unknown-parent");
    let mut store = store_of(vec![father]);
    let lineage = Lineage {
        father: 1,
        mother: UNKNOWN,
        archive: &none,
    };
    let mut open = Vec::new();
    for _ in 0..1500 {
        let id = store
            .state_create_child(&ctx, new(Sex::Male, "b"), &irish(), &lineage, &Pops)
            .expect("child");
        open.push(mind_of(&store, id).manner[0]);
    }
    // The synthetic mother is Pictish (mean 10, spread 6.4): the parents' average is (-20 + 10) / 2 = -5 and the child
    // centres on 10 + 0.5 x (-5 - 10) = 2.5, with spread sqrt(5.98^2 + (0.5 x 3.2)^2) = 6.2 (standard error 160).
    let (mean, _) = mean_and_sd(&open);
    assert!((mean - 2500).abs() <= 750, "child mean {mean}");
}

#[test]
fn a_closed_population_keeps_each_pairs_spread_for_ten_generations() {
    let data = shipped();
    let ctx = context(data, 77);
    let none = archive("closed");
    let mut store = founders(data, 300, "a", 77);
    let spread_at = |store: &CharacterStore, ids: &[u64], pair: usize| {
        let values: Vec<i64> = ids
            .iter()
            .map(|id| {
                let c = store.get(*id).unwrap();
                if pair < 7 {
                    c.personality.vice[pair]
                } else {
                    c.personality.manner[pair - 7]
                }
            })
            .collect();
        mean_and_sd(&values).1
    };
    let mut generation: Vec<u64> = store.iter().map(|c| c.id).collect();
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut pick = |limit: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % limit
    };
    for _ in 0..10 {
        let men: Vec<u64> = generation
            .iter()
            .copied()
            .filter(|id| store.get(*id).unwrap().sex == Sex::Male)
            .collect();
        let women: Vec<u64> = generation
            .iter()
            .copied()
            .filter(|id| store.get(*id).unwrap().sex == Sex::Female)
            .collect();
        let mut next = Vec::new();
        for index in 0..300 {
            let sex = if index % 2 == 0 {
                Sex::Male
            } else {
                Sex::Female
            };
            let lineage = Lineage {
                father: men[pick(men.len())],
                mother: women[pick(women.len())],
                archive: &none,
            };
            next.push(
                store
                    .state_create_child(&ctx, new(sex, "a"), &irish(), &lineage, &Pops)
                    .expect("child"),
            );
        }
        generation = next;
    }
    // Every pair, after ten generations of 300: within 15% of the data's spread (the sampling error of a
    // standard deviation of 300 is 4%; the vice pairs are trimmed a little by their bounds).
    for pair in 0..16 {
        let spread = if pair < 7 { 2400 } else { 6400 };
        let found = spread_at(&store, &generation, pair);
        assert!(
            (found - spread).abs() <= spread * 15 / 100,
            "pair {pair}: spread {found} against {spread}"
        );
    }
}

#[test]
fn the_child_formula_rounds_its_exact_sum_once() {
    // culture mean 0, parents' average 0.001, weight 0.5, spread 0.001 and z = -0.5: the exact terms +0.5 and -0.4675 sum to
    // 0.0325 thousandths, which rounds to 0 (rounding the noise first would give 1).
    assert_eq!(child_value(0, 1, 1, 500, 1, -500_000), Ok(0));
    assert_eq!(
        child_value(0, 1, 1, 500, 1, 0),
        Ok(1),
        "without noise the half rounds away from zero"
    );
    assert_eq!(child_value(0, -1, -1, 500, 1, 0), Ok(-1));
    // with the shipped weight and a mean away from zero, no noise: mean + w (average - mean).
    assert_eq!(
        child_value(10_000, -20_000, -20_000, 500, 6400, 0),
        Ok(-5000)
    );
    // a weight beyond 1 is refused.
    assert_eq!(child_value(0, 0, 0, -1, 1, 0), Err(Error::Arithmetic));
}

#[test]
fn a_creation_into_an_unresolvable_culture_is_refused_with_nothing_changed() {
    let data = shipped();
    let ctx = context(data, 1);
    let mut store = founders(data, 2, "a", 1);
    let none = archive("culture");
    let before = bytes(&store);
    // no pop at all, a pop whose culture is not in the data, and a pop with no culture.
    for place in ["x", "n"] {
        assert_eq!(
            store.create_founder(&ctx, new(Sex::Male, place), &irish(), &Pops),
            Err(Error::Culture),
            "founder into `{place}`"
        );
        let lineage = Lineage {
            father: UNKNOWN,
            mother: UNKNOWN,
            archive: &none,
        };
        assert_eq!(
            store.state_create_child(&ctx, new(Sex::Male, place), &irish(), &lineage, &Pops),
            Err(Error::Culture),
            "child into `{place}`"
        );
        assert_eq!(bytes(&store), before);
    }
    // a bare head-count function knows no culture.
    assert_eq!(
        store.create_founder(&ctx, new(Sex::Male, "a"), &irish(), &|_: &PopLocator| Some(
            9
        )),
        Err(Error::Culture)
    );
    assert_eq!(bytes(&store), before);
    // and the next creation still gets the next identifier.
    assert_eq!(
        store.create_founder(&ctx, new(Sex::Male, "a"), &irish(), &Pops),
        Ok(3)
    );
}

#[test]
fn the_same_seed_and_creation_sequence_give_the_same_personalities() {
    let first = founders(shipped(), 200, "a", 4);
    let second = founders(shipped(), 200, "a", 4);
    assert_eq!(bytes(&first), bytes(&second));
    let other = founders(shipped(), 200, "a", 5);
    assert_ne!(bytes(&first), bytes(&other));
    // a creation appended after another leaves the earlier personalities alone.
    let mut longer = founders(shipped(), 200, "a", 4);
    let ctx = context(shipped(), 4);
    longer
        .create_founder(&ctx, new(Sex::Male, "a"), &irish(), &Pops)
        .unwrap();
    for (a, b) in first.iter().zip(longer.iter()) {
        assert_eq!(a.personality, b.personality);
    }
}

#[test]
fn a_vice_draw_near_the_64_bit_limit_is_held_to_seven_before_it_narrows() {
    let edge = |mean: i64| {
        fixture(|data| {
            data.vice_spread = 1;
            data.parents_weight = 0;
            data.culture_means.get_mut("ulaid").unwrap()[0] = mean;
            data.culture_means.get_mut("ulaid").unwrap()[7] = mean;
            data.manner_spread = 1000;
        })
    };
    for (mean, bound) in [(i64::MAX, 7000), (i64::MIN, -7000)] {
        let data = edge(mean);
        let none = archive("edge");
        let mut made = 0;
        for seed in 0..40 {
            // the manner pair at this magnitude may not fit; the vice pair must always be held to its bound. A refused
            // creation allocates no identifier, so each attempt uses its own seed.
            let ctx = context(&data, seed);
            let mut store = CharacterStore::default();
            match store.create_founder(&ctx, new(Sex::Male, "a"), &irish(), &Pops) {
                Ok(id) => {
                    made += 1;
                    assert_eq!(mind_of(&store, id).vice[0], bound);
                }
                Err(error) => {
                    assert_eq!(error, Error::Arithmetic);
                    assert_eq!(bytes(&store), bytes(&CharacterStore::default()));
                }
            }
        }
        assert!(
            made > 0 && made < 40,
            "some manner draws fit and some do not: {made}"
        );
        // a child of two known parents with no parental weight draws the same way. A refused creation allocates no
        // identifier, so a retry would draw the same variate: each attempt uses its own seed.
        let mut children = 0;
        for seed in 0..40 {
            let ctx = context(&data, seed);
            let mut mother = person(2, date(730, 1, 1), BALANCED, mind());
            mother.sex = Sex::Female;
            let mut parents = store_of(vec![person(1, date(730, 1, 1), BALANCED, mind()), mother]);
            let lineage = Lineage {
                father: 1,
                mother: 2,
                archive: &none,
            };
            match parents.state_create_child(&ctx, new(Sex::Male, "a"), &irish(), &lineage, &Pops) {
                Ok(id) => {
                    children += 1;
                    assert_eq!(mind_of(&parents, id).vice[0], bound);
                }
                Err(error) => assert_eq!(error, Error::Arithmetic, "mean {mean}"),
            }
        }
        assert!(children > 0 && children < 40, "{children}");
    }
    // the unbounded wide value is not narrowed or bounded by the formula itself.
    assert_eq!(
        child_value(i64::MAX, i64::MAX, i64::MAX, 0, 1, 500_000),
        Ok(i128::from(i64::MAX) + 1)
    );
}
