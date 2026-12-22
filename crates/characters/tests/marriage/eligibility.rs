//! Houses, wishes, and eligibility pools.

use super::*;

// --- Houses -----------------------------------------------------------------------------------------------------------------

fn context(lifecycle: &LifeCycle) -> Context<'_> {
    Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: &rules().events,
        lifecycle,
        seed: 7,
        tick: date(768, 1, 1),
    }
}

fn newborn(place: &str, house: &str) -> NewCharacter {
    NewCharacter {
        name: String::new(),
        sex: Sex::Female,
        birth: date(768, 1, 1),
        pop: locator(place),
        house: house.to_owned(),
    }
}

#[test]
fn a_founder_takes_the_house_its_caller_gives_as_its_house_and_its_house_of_birth() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut store = CharacterStore::default();
    let noble = store
        .create_founder(
            &context(lifecycle),
            newborn("a", "ui_neill"),
            &irish(),
            &pops,
        )
        .expect("founder");
    let commoner = store
        .create_founder(&context(lifecycle), newborn("a", ""), &irish(), &pops)
        .expect("founder");
    for (id, house) in [(noble, "ui_neill"), (commoner, "")] {
        assert_eq!(get(&store, id).life.house, house);
        assert_eq!(get(&store, id).life.house_of_birth, house);
    }
}

#[test]
fn a_child_is_born_into_its_fathers_house_else_its_mothers_and_keeps_it_for_life() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let env = Env::new("birth-house");
    let mut store = CharacterStore::default();
    let mut founder = |sex: Sex, house: &str| {
        let mut new = newborn("a", house);
        new.sex = sex;
        store
            .create_founder(&context(lifecycle), new, &irish(), &pops)
            .expect("founder")
    };
    let (father, mother) = (
        founder(Sex::Male, "ui_neill"),
        founder(Sex::Female, "dal_riata"),
    );
    let (poor_father, poor_mother) = (founder(Sex::Male, ""), founder(Sex::Female, ""));
    let mut born = |father: u64, mother: u64| {
        let id = store
            .state_create_child(
                &context(lifecycle),
                newborn("a", "ignored"),
                &irish(),
                &Lineage {
                    father,
                    mother,
                    archive: &env.archive,
                },
                &pops,
            )
            .expect("child");
        let c = get(&store, id).clone();
        (c.life.house, c.life.house_of_birth)
    };
    let own = |house: &str| (house.to_owned(), house.to_owned());
    // The father's house, whatever the mother's; the mother's when the father has none; none when neither does. The house a caller
    // gives a child is not read.
    assert_eq!(born(father, mother), own("ui_neill"));
    assert_eq!(born(poor_father, mother), own("dal_riata"));
    assert_eq!(born(poor_father, poor_mother), own(""));
    assert_eq!(born(father, poor_mother), own("ui_neill"));
}

#[test]
fn a_wife_keeps_her_house_of_birth_for_life_and_the_houses_survive_a_save_and_the_archive() {
    let lifecycle = &eager();
    let pops = Pops::new().with_heads("a", 10);
    let mut env = Env::new("kept");
    let mut store = store_of(vec![
        housed(man(1, 25, "a"), "ui_neill"),
        housed(woman(2, 20, "a"), "dal_riata"),
    ]);
    store
        .arrange_marriage(
            &mut world(quiet(), lifecycle, &mut env, &pops, 7),
            1,
            2,
            today(),
        )
        .expect("marriage");
    let wife = get(&store, 2).clone();
    assert_eq!(wife.life.house, "ui_neill");
    assert_eq!(wife.life.house_of_birth, "dal_riata");
    // Saved and loaded: the same bytes, the same houses.
    let loaded = CharacterStore::from_bytes(&bytes(&store)).expect("load");
    assert_eq!(bytes(&loaded), bytes(&store));
    assert_eq!(get(&loaded, 2).life.house_of_birth, "dal_riata");
    // Dead and archived: read back from the archive with both.
    store
        .state_die(2, date(769, 1, 1), &mut env.archive)
        .expect("die");
    let archived = env.archive.get(2).expect("read").expect("archived");
    assert_eq!(archived.life.house, "ui_neill");
    assert_eq!(archived.life.house_of_birth, "dal_riata");
}

#[test]
fn a_ruling_house_is_a_house_with_a_living_member_who_is_a_ruler_and_its_head_is_the_lowest_id() {
    let mut store = store_of(vec![
        housed(man(4, 30, "a"), "ui_neill"),
        ruler(housed(man(9, 50, "a"), "ui_neill")),
        ruler(housed(man(5, 40, "a"), "ui_neill")),
        ruler(man(6, 40, "a")),
        housed(man(7, 40, "a"), "dal_riata"),
    ]);
    assert!(store.ruling_house("ui_neill"));
    assert_eq!(store.house_head("ui_neill"), Some(5));
    // A house whose only ruler is a member of no house, a house with no ruler and the houseless are not ruling.
    assert!(!store.ruling_house("dal_riata"));
    assert_eq!(store.house_head("dal_riata"), None);
    assert!(!store.ruling_house(""));
    // When the rulers die the house is no longer ruling.
    let mut env = Env::new("ruling");
    for id in [5, 9] {
        store
            .state_die(id, date(769, 1, 1), &mut env.archive)
            .expect("die");
    }
    assert!(!store.ruling_house("ui_neill"));
}

// --- The wish ---------------------------------------------------------------------------------------------------------------

fn wish(c: &Character, pops: &Pops) -> u32 {
    let mut env = Env::new("wish");
    CharacterStore::wish_ppb(
        &world(quiet(), &rules().lifecycle, &mut env, pops, 7),
        c,
        today(),
    )
    .expect("a chance")
}

#[test]
fn the_wish_follows_the_age_curve_of_the_sex_linearly_between_points() {
    let pops = Pops::new();
    // Men: (14, 2%), (17, 15%), (20, 35%), (30, 35%), (45, 10%); women: (12, 5%), (15, 30%), (20, 40%).
    assert_eq!(wish(&man(1, 20, "a"), &pops), 350_000_000);
    assert_eq!(wish(&man(1, 15, "a"), &pops), 63_333_333);
    assert_eq!(wish(&woman(1, 16, "a"), &pops), 320_000_000);
    assert_eq!(wish(&woman(1, 12, "a"), &pops), 50_000_000);
    // The end values beyond the points: 0 from 70 for a man, 0 from 60 for a woman.
    assert_eq!(wish(&man(1, 90, "a"), &pops), 0);
    assert_eq!(wish(&woman(1, 60, "a"), &pops), 0);
}

#[test]
fn the_personality_scales_the_wish_and_is_floored_at_a_tenth() {
    let pops = Pops::new();
    // Lust 2 points (the sign of the data's per-point value is the chastity's): 1 + 0.05 x 2 = 1.1 for lust, here as -2 chastity;
    // gregarious 5 points: 1 + 0.02 x 5 = 1.1. Together 1.21 x 35% = 42.35%.
    let mut c = man(1, 20, "a");
    c.personality.vice[2] = -2000;
    c.personality.manner[6] = 5000;
    assert_eq!(wish(&c, &pops), 423_500_000);
    // Chastity 7 and solitary 45: 0.65 x 0.1 = 0.065, floored at 0.1: 3.5% of the 35%.
    let mut floored = man(1, 20, "a");
    floored.personality.vice[2] = 7000;
    floored.personality.manner[6] = -45_000;
    assert_eq!(wish(&floored, &pops), 35_000_000);
    // A factor below zero is floored too, not negative.
    floored.personality.manner[6] = -100_000;
    assert_eq!(wish(&floored, &pops), 35_000_000);
}

#[test]
fn the_wish_floors_the_signed_product_of_the_two_terms_not_each_term() {
    // With 0.5 of chastity per point (data edited so a term can pass below zero): chastity +7 gives -2.5 and solitary -100 gives -1;
    // the product is +2.5, so the wish is 0.35 x 2.5 = 87.5%, not the floor.
    let mut data = rules().lifecycle.clone();
    data.marriage.wish.lust_per_point = -500_000;
    let pops = Pops::new();
    let wish = |lust: i64, solitary: i64| {
        let mut c = man(1, 20, "a");
        c.personality.vice[2] = lust;
        c.personality.manner[6] = solitary;
        let mut env = Env::new("signed");
        CharacterStore::wish_ppb(&world(quiet(), &data, &mut env, &pops, 7), &c, today())
            .expect("a chance")
    };
    assert_eq!(wish(7000, -100_000), 875_000_000);
    // A positive product under a tenth is floored: -0.1 x -0.5 = 0.05, so 0.1 x 0.35.
    assert_eq!(wish(2200, -75_000), 35_000_000);
    // One negative term, or a zero term, makes a product that is not positive: floored.
    assert_eq!(wish(7000, 5000), 35_000_000);
    assert_eq!(wish(2000, 50_000), 35_000_000);
    // 2 points of chastity make the term exactly 0: a zero product.
    assert_eq!(wish(2000, -100_000), 35_000_000);
}

#[test]
fn the_wish_of_a_clergy_pop_is_a_third_of_the_base_and_a_missing_pop_type_is_one() {
    let pops = Pops::new().kind("m", "clergy").kind("l", "labourer");
    assert_eq!(wish(&man(1, 20, "m"), &pops), 105_000_000);
    assert_eq!(wish(&man(1, 20, "l"), &pops), 350_000_000);
    assert_eq!(wish(&man(1, 20, "a"), &pops), 350_000_000);
}

#[test]
fn a_chance_over_one_is_capped_at_one() {
    // A man of 20 with lust/chastity -7 and solitary/gregarious +100: 0.35 x 1.35 x 3 = 567/400, held to 1.
    let mut c = man(1, 20, "a");
    c.personality.vice[2] = -7000;
    c.personality.manner[6] = 100_000;
    let pops = Pops::new();
    let mut env = Env::new("cap");
    let w = world(quiet(), &rules().lifecycle, &mut env, &pops, 7);
    let ratios = CharacterStore::wish_ratios(&w, &c, today()).expect("ratios");
    let numerator: u128 = ratios.iter().map(|(n, _)| n).product();
    let denominator: u128 = ratios.iter().map(|(_, d)| d).product();
    assert_eq!(numerator * 400, 567 * denominator);
    assert_eq!(
        CharacterStore::wish_ppb(&w, &c, today()).expect("a chance"),
        PPB
    );
}

#[test]
fn a_widow_or_widower_qualifies_but_a_married_character_and_a_minor_do_not_seek() {
    let pops = Pops::new();
    let mut env = Env::new("qualify");
    // Character 1 is a widow (her husband 9 is not live); 2 is married to a live man; 3 is a bride of 11, below the age of 12.
    let mut widow = woman(1, 30, "a");
    widow.spouses = vec![9];
    let mut wife = woman(2, 30, "a");
    wife.spouses = vec![4];
    let mut husband = man(4, 30, "a");
    husband.spouses = vec![2];
    let store = store_of(vec![widow, wife, husband, woman(3, 11, "a")]);
    assert!(store.unmarried(get(&store, 1)));
    assert!(!store.unmarried(get(&store, 2)));
    assert!(!store.unmarried(get(&store, 4)));
    let w = world(quiet(), &rules().lifecycle, &mut env, &pops, 7);
    assert!(CharacterStore::marriageable(&w, get(&store, 1), today()).expect("age"));
    assert!(!CharacterStore::marriageable(&w, get(&store, 3), today()).expect("age"));
    // Of marriageable age by the pop's religion: a pop of a religion the data gives no age has no wish.
    let pagan = Pops::new().religion("a", "druidry");
    let w = world(quiet(), &rules().lifecycle, &mut env, &pagan, 7);
    assert!(!CharacterStore::marriageable(&w, get(&store, 1), today()).expect("age"));
}

#[test]
fn only_an_unmarried_character_of_marriageable_age_seeks_a_marriage_on_its_birthday() {
    let lifecycle = &eager();
    let pops = Pops::new();
    // Every wish is certain, and there are candidates. Seeker 1 is married, 7 is a girl of 11 and the others have another birthday:
    // nobody seeks, so nobody marries, whatever the seed. On the same day a man of 30 does.
    let mut wife = seeker(1, 30, "a", Sex::Female);
    wife.spouses = vec![4];
    let mut husband = man(4, 30, "a");
    husband.spouses = vec![1];
    let start = vec![
        wife,
        husband,
        man(5, 30, "a"),
        woman(6, 25, "a"),
        seeker(7, 11, "a", Sex::Female),
    ];
    for seed in [3, 8, 21] {
        let mut store = store_of(start.clone());
        let mut env = Env::new("quiet-day");
        store
            .run_birthdays(
                &mut world(quiet(), lifecycle, &mut env, &pops, seed),
                today(),
            )
            .expect("birthdays");
        for c in start.iter().map(|c| c.id) {
            assert_eq!(
                get(&store, c).spouses,
                start.iter().find(|r| r.id == c).unwrap().spouses
            );
        }
        assert!(pops.moves().is_empty());
    }
    // The same people with an unmarried man of 30 whose birthday it is: he seeks (the wish is certain) and the answer is the roll's.
    let mut seen = false;
    for seed in 0..40 {
        let mut all = start.clone();
        all.push(seeker(9, 30, "a", Sex::Male));
        let mut store = store_of(all);
        let mut env = Env::new("seeks");
        store
            .run_birthdays(
                &mut world(quiet(), lifecycle, &mut env, &pops, seed),
                today(),
            )
            .expect("birthdays");
        seen |= !get(&store, 9).spouses.is_empty();
    }
    assert!(seen, "an unmarried man of 30 never married in 40 seeds");
}

#[test]
fn the_pool_is_nearest_first_by_the_distance_between_places_and_then_by_id() {
    let store = store_of(vec![
        seeker(1, 25, "a", Sex::Male),
        woman(20, 20, "f"),
        woman(21, 20, "n"),
        woman(22, 20, "a"),
        woman(23, 20, "n2"),
        woman(24, 20, "a"),
        woman(25, 20, "n"),
        woman(26, 20, "z"),
        woman(27, 20, "u"),
    ]);
    // The same place (ids 22, 24), then 30 km (21, 23, 25: ties by id), then 120 km (20); 200 km and an unknown distance are out of
    // reach.
    assert_eq!(pool(&store, &map(), 1), [22, 24, 21, 23, 25, 20]);
}

#[test]
fn the_same_place_comes_first_even_when_another_place_is_no_distance_away() {
    // Place `co` is at 0 m from `a` (a second site at the same anchor): the women of `a` still come first, whatever their ids.
    let pops = Pops::new().apart("a", "co", 0).apart("a", "n", 30_000);
    let store = store_of(vec![
        seeker(1, 25, "a", Sex::Male),
        woman(20, 20, "co"),
        woman(21, 20, "n"),
        woman(22, 20, "a"),
        woman(23, 20, "co"),
    ]);
    assert_eq!(pool(&store, &pops, 1), [22, 20, 23, 21]);
}

#[test]
fn the_pool_never_holds_kin_the_married_the_underage_the_same_sex_or_another_religion() {
    let father = man(10, 55, "a");
    let mother = woman(11, 50, "a");
    let mut seeker_record = with_parents(seeker(1, 25, "a", Sex::Male), 10, 11);
    seeker_record.children = vec![30];
    let mut married = woman(31, 22, "a");
    married.spouses = vec![8];
    let mut her_husband = man(8, 30, "a");
    her_husband.spouses = vec![31];
    let mut widow = woman(32, 22, "a");
    widow.spouses = vec![9];
    let store = store_of(vec![
        seeker_record,
        father,
        mother,
        her_husband,
        // A full sister, a half-sister by the father and one by the mother: every sharing of a known parent is a sibling.
        with_parents(woman(40, 20, "a"), 10, 11),
        with_parents(woman(41, 20, "a"), 10, 99),
        with_parents(woman(42, 20, "a"), 98, 11),
        // His mother and his daughter (children by recorded parentage and by list).
        with_parents(woman(30, 14, "a"), 1, 97),
        // The married, a widow, a girl of 11 (under 12), a girl of 12, a man, a woman of another religion.
        married,
        widow,
        woman(33, 11, "a"),
        woman(34, 12, "a"),
        man(35, 25, "a"),
        woman(36, 22, "p"),
        // An ordinary candidate.
        woman(37, 22, "a"),
    ]);
    let pops = Pops::new().religion("p", "druidry");
    assert_eq!(pool(&store, &pops, 1), [32, 34, 37]);
}

#[test]
fn an_empty_pool_does_nothing_on_the_birthday() {
    let lifecycle = &eager();
    let pops = Pops::new();
    let mut store = store_of(vec![seeker(1, 25, "a", Sex::Male), man(2, 25, "a")]);
    let mut env = Env::new("empty");
    assert_eq!(pool(&store, &pops, 1), Vec::<u64>::new());
    store
        .run_birthdays(&mut world(quiet(), lifecycle, &mut env, &pops, 3), today())
        .expect("birthdays");
    assert!(get(&store, 1).spouses.is_empty());
    assert!(pops.moves().is_empty());
}
