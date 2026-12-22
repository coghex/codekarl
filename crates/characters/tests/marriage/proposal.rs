//! Candidate scoring, kinship, and acceptance.

use super::*;

// --- Scoring and the proposal -----------------------------------------------------------------------------------------------

fn score(store: &CharacterStore, pops: &Pops, env: &mut Env, seeker: u64, candidate: u64) -> i128 {
    store
        .marriage_score(
            &world(quiet(), &rules().lifecycle, env, pops, 7),
            seeker,
            candidate,
            today(),
        )
        .expect("score")
}

#[test]
fn a_candidate_is_scored_by_rank_age_opinion_fame_and_kinship() {
    let pops = Pops::new().kind("l", "labourer");
    let mut env = Env::new("score");
    // The seeker is a noble man of 30; the candidate a labourer's daughter of 15 with a fame of 10 points. They are first cousins
    // through a grandfather who died (archived), their fathers being brothers.
    let mut cousin = with_parents(woman(2, 15, "l"), 12, 90);
    cousin.personality.fame = 10_000;
    let store = store_of(vec![
        with_parents(seeker(1, 30, "a", Sex::Male), 11, 91),
        cousin,
        with_parents(man(11, 60, "a"), 20, 92),
        with_parents(man(12, 58, "a"), 20, 93),
    ]);
    env.bury(man(20, 90, "a"));
    let seeker_record = get(&store, 1);
    let candidate = get(&store, 2);
    // Rank 3 against 1: -15 x 2 = -30. Age: 15 years apart, 10 free: -2 x 5 = -10. Opinion: 0.5 x what the seeker thinks of her.
    // Fame: 0.2 x 10 points = 2. First cousins: -40.
    let thought = i128::from(
        personality_opinion(&rules().personality, seeker_record, candidate).expect("opinion"),
    );
    let expected = (-30 - 10 - 40) * POINT + thought * 500_000 + 2 * POINT;
    assert_eq!(score(&store, &pops, &mut env, 1, 2), expected);
}

#[test]
fn a_first_cousin_through_a_dead_grandparent_counts_even_when_the_parents_are_dead_too() {
    let pops = Pops::new();
    let mut env = Env::new("dead-line");
    // Their fathers 11 and 12 and the grandfather 20 are all dead: only the archive knows them.
    let store = store_of(vec![
        with_parents(seeker(1, 30, "a", Sex::Male), 11, 91),
        with_parents(woman(2, 30, "a"), 12, 90),
        woman(3, 30, "a"),
    ]);
    env.bury(with_parents(man(11, 60, "a"), 20, 92));
    env.bury(with_parents(man(12, 58, "a"), 20, 93));
    env.bury(man(20, 90, "a"));
    let cousin = score(&store, &pops, &mut env, 1, 2);
    let stranger = score(&store, &pops, &mut env, 1, 3);
    assert_eq!(stranger - cousin, 40 * POINT);
}

#[test]
fn second_cousins_share_a_great_grandparent_and_no_grandparent_and_the_unknown_matches_no_one() {
    let pops = Pops::new();
    let mut env = Env::new("second");
    // Fathers' fathers 21 and 22 are sons of the great-grandfather 30: the seeker's father 11 and her father 12 are first cousins.
    let store = store_of(vec![
        with_parents(seeker(1, 30, "a", Sex::Male), 11, 91),
        with_parents(woman(2, 30, "a"), 12, 90),
        // Two people with no known ancestry at all: the unknown character is nobody's relative.
        seeker(5, 30, "a", Sex::Male),
        woman(6, 30, "a"),
    ]);
    env.bury(with_parents(man(11, 60, "a"), 21, 92));
    env.bury(with_parents(man(12, 58, "a"), 22, 93));
    env.bury(with_parents(man(21, 80, "a"), 30, 94));
    env.bury(with_parents(man(22, 80, "a"), 30, 95));
    env.bury(man(30, 100, "a"));
    let second = score(&store, &pops, &mut env, 1, 2);
    let stranger = score(&store, &pops, &mut env, 5, 6);
    assert_eq!(stranger - second, 15 * POINT);
}

#[test]
fn in_laws_are_the_kin_of_a_spouse_living_or_dead_and_the_spouses_of_ones_siblings_and_children() {
    let pops = Pops::new();
    // The seeker 1 (father 70, mother 71) was married to 50, whose father is 51 and mother 3. Her sister is 2 and her daughter by an
    // earlier marriage is 65. The seeker's brother 62 is married to 64 and his son 61 to 5. Candidate 6 is a stranger, and 66 the wife
    // of a man who is nobody's relation. Every candidate is 30, like the seeker, so only kinship tells them apart.
    let relations = |wife_alive: bool| {
        let mut seeker_record = with_parents(seeker(1, 30, "a", Sex::Male), 70, 71);
        seeker_record.spouses = vec![50];
        seeker_record.children = vec![61];
        let mut wife = with_parents(woman(50, 30, "a"), 51, 3);
        wife.spouses = vec![1];
        let mut son = with_parents(man(61, 12, "a"), 1, 72);
        son.spouses = vec![5];
        let mut brother = with_parents(man(62, 28, "a"), 70, 71);
        brother.spouses = vec![64];
        let mut brothers_wife = woman(64, 30, "a");
        brothers_wife.spouses = vec![62];
        let mut sons_wife = woman(5, 30, "a");
        sons_wife.spouses = vec![61];
        let mut unrelated_wife = woman(66, 30, "a");
        unrelated_wife.spouses = vec![67];
        let mut people = vec![
            seeker_record,
            with_parents(woman(2, 30, "a"), 51, 3),
            with_parents(woman(65, 30, "a"), 99, 50),
            woman(3, 30, "a"),
            woman(6, 30, "a"),
            son,
            brother,
            brothers_wife,
            sons_wife,
            unrelated_wife,
            man(67, 30, "a"),
        ];
        let mut env = Env::new("in-laws");
        if wife_alive {
            people.push(wife);
        } else {
            env.bury(wife);
        }
        (store_of(people), env)
    };
    for alive in [false, true] {
        let (store, mut env) = relations(alive);
        let stranger = score(&store, &pops, &mut env, 1, 6);
        // A spouse's sister (2), mother (3) and child (65); the wife of the seeker's brother (64) and of his son (5): -10 each. The
        // wife of a man who is nobody's relation (66) costs nothing.
        for kin in [2, 3, 65, 64, 5] {
            let kin_score = score(&store, &pops, &mut env, 1, kin);
            assert_eq!(
                stranger - kin_score,
                10 * POINT,
                "{kin} (wife alive: {alive})"
            );
        }
        assert_eq!(
            score(&store, &pops, &mut env, 1, 66),
            stranger,
            "wife alive: {alive}"
        );
    }
}

#[test]
fn kinship_reads_recorded_parentage_not_a_parents_stale_list_of_children() {
    let pops = Pops::new();
    let mut env = Env::new("stale");
    // The seeker's wife 50 died (archived) and her saved list of children still names 2. Candidate 2's record names 50 as her
    // mother: her stepdaughter, an in-law. Then 2 is given two living parents, 70 and 71, by `set_parents`: the archived list of
    // 50 is not changed, and she is no relation.
    let mut hero = seeker(1, 30, "a", Sex::Male);
    hero.spouses = vec![50];
    let mut wife = woman(50, 30, "a");
    wife.spouses = vec![1];
    wife.children = vec![2];
    env.bury(wife);
    let mut store = store_of(vec![
        hero,
        with_parents(woman(2, 30, "a"), 99, 50),
        woman(3, 30, "a"),
        man(70, 60, "a"),
        woman(71, 55, "a"),
    ]);
    let stranger = score(&store, &pops, &mut env, 1, 3);
    assert_eq!(stranger - score(&store, &pops, &mut env, 1, 2), 10 * POINT);
    store.set_parents(2, 70, 71, today()).expect("parents");
    assert_eq!(score(&store, &pops, &mut env, 1, 2), stranger);
    // Nor does a list that names a child the child's record does not name make a parent or a child in the pool.
    let mut father = man(10, 55, "a");
    father.children = vec![1];
    let store = store_of(vec![
        seeker(1, 25, "a", Sex::Male),
        father,
        woman(2, 22, "a"),
    ]);
    assert_eq!(pool(&store, &pops, 1), [2]);
}

#[test]
fn only_the_most_severe_kinship_counts_and_stacking_would_choose_another_candidate() {
    let pops = Pops::new();
    let mut env = Env::new("stack");
    // Candidate 2 is a first cousin of the seeker (their fathers 11 and 12 are brothers) and also the sister of his dead wife 50 (they
    // share both parents): first cousin -40 and in-law -10 count -40, not -50. Candidate 3 is 62: 32 years apart is 22 over the 10
    // free, -2 each, -44. Counted once the cousin is the better match; stacked (-50) the old woman would be.
    let mut hero = with_parents(seeker(1, 30, "a", Sex::Male), 11, 91);
    hero.spouses = vec![50];
    let store = store_of(vec![
        hero,
        with_parents(woman(2, 30, "a"), 12, 80),
        woman(3, 62, "a"),
    ]);
    env.bury(with_parents(man(11, 60, "a"), 20, 92));
    env.bury(with_parents(man(12, 58, "a"), 20, 93));
    env.bury(man(20, 90, "a"));
    let mut wife = with_parents(woman(50, 30, "a"), 12, 80);
    wife.spouses = vec![1];
    env.bury(wife);
    // What each would score with no kinship at all: the same age and rank, neutral personalities.
    let stranger = {
        let alone = store_of(vec![seeker(1, 30, "a", Sex::Male), woman(2, 30, "a")]);
        score(&alone, &pops, &mut env, 1, 2)
    };
    let cousin = score(&store, &pops, &mut env, 1, 2);
    let old = score(&store, &pops, &mut env, 1, 3);
    assert_eq!(stranger - cousin, 40 * POINT);
    assert_eq!(stranger - old, 44 * POINT);
    let proposed = store
        .marriage_proposal(
            &world(quiet(), &rules().lifecycle, &mut env, &pops, 7),
            1,
            today(),
        )
        .expect("proposal")
        .expect("a candidate");
    assert_eq!(proposed, (2, cousin));
    // Had the two kinships stacked, the cousin's -50 would lose to -44.
    assert!(cousin - 10 * POINT < old);
}

#[test]
fn the_best_score_is_proposed_and_a_tie_goes_to_the_first_of_the_pool() {
    let pops = Pops::new().kind("l", "labourer").apart("a", "l", 10_000);
    let mut env = Env::new("best");
    // Women 20 and 21 are the same noble age mates and tie; 22 is a labourer's daughter (rank 1: -30) and 23 is 20 years older (-20).
    let store = store_of(vec![
        seeker(1, 30, "a", Sex::Male),
        woman(21, 30, "a"),
        woman(20, 30, "a"),
        woman(22, 30, "l"),
        woman(23, 50, "a"),
    ]);
    let best = store
        .marriage_proposal(
            &world(quiet(), &rules().lifecycle, &mut env, &pops, 7),
            1,
            today(),
        )
        .expect("proposal")
        .expect("a candidate");
    // The pool is 20, 21, 23 (the same place), then 22 (10 km): 20 and 21 tie on the best score and 20 comes first.
    assert_eq!(best.0, 20);
    assert!(best.1 > score(&store, &pops, &mut env, 1, 22));
    assert!(best.1 > score(&store, &pops, &mut env, 1, 23));
    assert_eq!(best.1, score(&store, &pops, &mut env, 1, 21));
}

// --- Acceptance -------------------------------------------------------------------------------------------------------------

#[test]
fn the_acceptance_chance_is_the_base_plus_the_score_clamped_to_five_and_ninety_five_percent() {
    let accept = &rules().lifecycle.marriage.accept;
    let at =
        |points: i128| CharacterStore::acceptance_ppb(accept, points * POINT).expect("a chance");
    assert_eq!(at(0), 500_000_000);
    assert_eq!(at(20), 700_000_000);
    assert_eq!(at(-20), 300_000_000);
    // The clamps, at both ends and far past them.
    assert_eq!(at(45), 950_000_000);
    assert_eq!(at(46), 950_000_000);
    assert_eq!(at(1_000_000), 950_000_000);
    assert_eq!(at(-45), 50_000_000);
    assert_eq!(at(-46), 50_000_000);
    assert_eq!(at(-1_000_000), 50_000_000);
    // A fraction of a point counts: 1.5 points is 0.5 + 0.015.
    assert_eq!(
        CharacterStore::acceptance_ppb(accept, 1_500_000_000).expect("a chance"),
        515_000_000
    );
}

/// A game of one seeker and its candidate: the seeker's birthday is [`today`], every wish is certain and the candidate's answer is
/// the roll `purpose` names, so the outcome is the roll's.
fn courted(
    seeker_id: u64,
    candidate: Character,
    others: Vec<Character>,
    pops: &Pops,
    seed: u64,
) -> CharacterStore {
    let lifecycle = &eager();
    let mut start = vec![seeker(seeker_id, 25, "a", Sex::Male), candidate];
    start.extend(others);
    let mut store = store_of(start);
    let mut env = Env::new("courted");
    store
        .run_birthdays(
            &mut world(quiet(), lifecycle, &mut env, pops, seed),
            today(),
        )
        .expect("birthdays");
    store
}

/// The chance the candidate's side accepts a proposal of the seeker 1 to `candidate`, as the engine works it out.
fn answer_chance(store: &CharacterStore, pops: &Pops, candidate: u64) -> u32 {
    let mut env = Env::new("answer");
    let lifecycle = eager();
    let w = world(quiet(), &lifecycle, &mut env, pops, 7);
    let (chosen, points) = store
        .marriage_proposal(&w, 1, today())
        .expect("proposal")
        .expect("a candidate");
    assert_eq!(chosen, candidate);
    CharacterStore::acceptance_ppb(&rules().lifecycle.marriage.accept, points).expect("chance")
}

#[test]
fn an_ordinary_candidate_answers_on_its_own_stream_for_the_seeker_alone() {
    let pops = Pops::new().with_heads("a", 100);
    let start = store_of(vec![seeker(1, 25, "a", Sex::Male), woman(2, 20, "a")]);
    let chance = answer_chance(&start, &pops, 2);
    let (mut yes, mut no) = (0, 0);
    for seed in 0..40 {
        let store = courted(1, woman(2, 20, "a"), Vec::new(), &pops, seed);
        let expected = rolls(seed, 2, "marriage.accept.1", chance);
        assert_eq!(married(&store, 1, 2), expected, "seed {seed}");
        if expected {
            yes += 1;
        } else {
            no += 1;
        }
    }
    // Both answers occur, so the test sees the roll and not a constant.
    assert!(yes > 0 && no > 0, "{yes} {no}");
}

#[test]
fn a_candidate_of_a_ruling_house_is_decided_by_the_lowest_id_ruler_on_the_heads_stream() {
    let pops = Pops::new().with_heads("a", 100);
    // Candidate 2 is of the house `ui_neill`, whose rulers are 9 and 5: the head is 5.
    let house = |n: u64| ruler(housed(man(n, 50, "a"), "ui_neill"));
    let others = || vec![house(9), house(5)];
    let start = store_of({
        let mut all = vec![
            seeker(1, 25, "a", Sex::Male),
            housed(woman(2, 20, "a"), "ui_neill"),
        ];
        all.extend(others());
        all
    });
    let chance = answer_chance(&start, &pops, 2);
    let mut told_apart = false;
    for seed in 0..40 {
        let store = courted(
            1,
            housed(woman(2, 20, "a"), "ui_neill"),
            others(),
            &pops,
            seed,
        );
        let head = rolls(seed, 5, "marriage.accept.1.2", chance);
        assert_eq!(married(&store, 1, 2), head, "seed {seed}");
        // Neither the other ruler's stream nor the candidate's own decides it.
        told_apart |= head != rolls(seed, 2, "marriage.accept.1", chance)
            || head != rolls(seed, 9, "marriage.accept.1.2", chance);
    }
    assert!(told_apart);
}

#[test]
fn two_seekers_proposing_to_one_house_on_one_day_roll_independently_and_a_replay_repeats() {
    let pops = Pops::new().with_heads("a", 100);
    let lifecycle = &eager();
    // Seekers 1 and 3 (both born on 3 March) each have one candidate of the house `ui_neill`: women 2 and 4. The head is 5.
    let start = || {
        store_of(vec![
            seeker(1, 25, "a", Sex::Male),
            seeker(3, 26, "e", Sex::Male),
            housed(woman(2, 20, "a"), "ui_neill"),
            housed(woman(4, 20, "e"), "ui_neill"),
            ruler(housed(man(5, 50, "a"), "ui_neill")),
        ])
    };
    let pops = pops.apart("a", "e", 400_000);
    let chances = {
        let store = start();
        (answer_chance(&store, &pops, 2), {
            let mut env = Env::new("chance-3");
            let w = world(quiet(), lifecycle, &mut env, &pops, 7);
            let (_, points) = store
                .marriage_proposal(&w, 3, today())
                .expect("proposal")
                .expect("a candidate");
            CharacterStore::acceptance_ppb(&rules().lifecycle.marriage.accept, points)
                .expect("chance")
        })
    };
    let mut differ = false;
    for seed in 0..40 {
        let run = || {
            let mut store = start();
            let mut env = Env::new("two-seekers");
            store
                .run_birthdays(
                    &mut world(quiet(), lifecycle, &mut env, &pops, seed),
                    today(),
                )
                .expect("birthdays");
            store
        };
        let (first, again) = (run(), run());
        // The same pair and the same day: the same roll.
        assert_eq!(bytes(&first), bytes(&again), "seed {seed}");
        // Each seeker's own roll: the head's stream with that pair's purpose.
        let (one, two) = (
            rolls(seed, 5, "marriage.accept.1.2", chances.0),
            rolls(seed, 5, "marriage.accept.3.4", chances.1),
        );
        assert_eq!(married(&first, 1, 2), one, "seed {seed}");
        // Seeker 3 proposes after seeker 1 acted: it still has no wife and no candidate has been taken.
        assert_eq!(married(&first, 3, 4), two, "seed {seed}");
        differ |= one != two;
    }
    assert!(differ, "the two proposals never rolled differently");
}
