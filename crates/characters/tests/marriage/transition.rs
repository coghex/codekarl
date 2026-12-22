//! Marriage transitions, head transfers and commit boundaries.

use super::*;

// --- The transition ---------------------------------------------------------------------------------------------------------

fn marry(
    store: &mut CharacterStore,
    pops: &Pops,
    husband: u64,
    wife: u64,
) -> Result<ck_characters::marriage::Wedding, EventError> {
    let mut env = Env::new("marry");
    store.arrange_marriage(
        &mut world(&rules().events, &rules().lifecycle, &mut env, pops, 7),
        husband,
        wife,
        today(),
    )
}

#[test]
fn a_marriage_links_the_spouses_gives_the_wife_her_husbands_house_and_moves_her_head_to_his_pop() {
    let pops = Pops::new().with_heads("a", 10).with_heads("b", 10);
    let mut store = store_of(vec![
        housed(man(1, 25, "a"), "ui_neill"),
        housed(woman(2, 20, "b"), "dal_riata"),
    ]);
    let wedding = marry(&mut store, &pops, 1, 2).expect("marriage");
    assert_eq!((wedding.husband, wedding.wife), (1, 2));
    assert!(wedding.output.is_none());
    assert!(married(&store, 1, 2));
    let wife = get(&store, 2);
    assert_eq!(
        (wife.life.house.as_str(), wife.life.house_of_birth.as_str()),
        ("ui_neill", "dal_riata")
    );
    assert_eq!(wife.pop, locator("a"));
    assert_eq!(get(&store, 1).pop, locator("a"));
    assert_eq!(get(&store, 1).life.house, "ui_neill");
    // One head moved from `b` to `a`, an adult's.
    assert_eq!(pops.moves(), [("b".to_owned(), "a".to_owned(), false)]);
    assert_eq!((pops.heads_of("a"), pops.heads_of("b")), (11, 9));
}

#[test]
fn a_houseless_husband_marrying_into_a_house_takes_it_and_moves_instead_of_his_wife() {
    let pops = Pops::new();
    let mut store = store_of(vec![
        man(1, 25, "a"),
        housed(woman(2, 20, "b"), "dal_riata"),
    ]);
    marry(&mut store, &pops, 1, 2).expect("marriage");
    let husband = get(&store, 1);
    assert_eq!(husband.life.house, "dal_riata");
    // He keeps no house of birth to speak of: it stays what it was, none.
    assert_eq!(husband.life.house_of_birth, "");
    assert_eq!(husband.pop, locator("b"));
    assert_eq!(get(&store, 2).pop, locator("b"));
    assert_eq!(pops.moves(), [("a".to_owned(), "b".to_owned(), false)]);
    // Neither has a house: the wife moves, and neither gains one.
    let mut commoners = store_of(vec![man(1, 25, "a"), woman(2, 20, "b")]);
    marry(&mut commoners, &Pops::new(), 1, 2).expect("marriage");
    assert_eq!(get(&commoners, 2).pop, locator("a"));
    assert_eq!(get(&commoners, 2).life.house, "");
}

#[test]
fn spouses_already_in_one_pop_move_no_head() {
    let pops = Pops::new();
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 20, "a")]);
    marry(&mut store, &pops, 1, 2).expect("marriage");
    assert!(married(&store, 1, 2));
    assert!(pops.moves().is_empty());
}

#[test]
fn a_marriageable_bride_under_majority_moves_a_minors_head() {
    // A bride of 12 under the Gaelic majority of 14 moves a minor's head; one of 14 moves an adult's.
    let pops = Pops::new();
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 12, "b")]);
    marry(&mut store, &pops, 1, 2).expect("marriage");
    assert_eq!(pops.moves(), [("b".to_owned(), "a".to_owned(), true)]);
    let adult = Pops::new();
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 14, "b")]);
    marry(&mut store, &adult, 1, 2).expect("marriage");
    assert_eq!(adult.moves(), [("b".to_owned(), "a".to_owned(), false)]);
}

#[test]
fn two_pops_at_their_character_floors_marry_successfully() {
    // Each pop's heads are exactly its characters: after the move `b` holds none and `a` holds both.
    let pops = Pops::new().with_heads("a", 1).with_heads("b", 1);
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 20, "b")]);
    marry(&mut store, &pops, 1, 2).expect("marriage");
    assert_eq!((pops.heads_of("a"), pops.heads_of("b")), (2, 0));
    assert!(married(&store, 1, 2));
    assert_eq!(store.pop_count(&locator("a")), 2);
    assert_eq!(store.pop_count(&locator("b")), 0);
}

#[test]
fn a_destination_left_without_room_refuses_the_marriage_and_puts_the_head_back() {
    // `a` has 1 head for the husband and another character: the wife would make 3 characters of 2 heads.
    let pops = Pops::new().with_heads("a", 1).with_heads("b", 5);
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 20, "b"), man(3, 30, "a")]);
    let before = bytes(&store);
    let error = marry(&mut store, &pops, 1, 2).expect_err("refused");
    assert!(matches!(
        error,
        EventError::Rules(ck_characters::Error::PopFull)
    ));
    assert_eq!(bytes(&store), before);
    assert_eq!((pops.heads_of("a"), pops.heads_of("b")), (1, 5));
    assert_eq!(*pops.restored.borrow(), 1);
}

#[test]
fn a_refused_head_transfer_leaves_pops_links_and_houses_unchanged() {
    let mut pops = Pops::new().with_heads("a", 10).with_heads("b", 10);
    pops.refuse_move = true;
    let mut store = store_of(vec![
        housed(man(1, 25, "a"), "ui_neill"),
        housed(woman(2, 20, "b"), "dal_riata"),
    ]);
    let before = bytes(&store);
    let error = marry(&mut store, &pops, 1, 2).expect_err("refused");
    assert!(matches!(
        error,
        EventError::Rules(ck_characters::Error::MissingPop)
    ));
    assert_eq!(bytes(&store), before);
    assert!(get(&store, 1).spouses.is_empty() && get(&store, 2).spouses.is_empty());
    assert_eq!(get(&store, 2).life.house, "dal_riata");
    assert_eq!((pops.heads_of("a"), pops.heads_of("b")), (10, 10));
}

#[test]
fn a_marriage_between_the_wrong_people_is_refused_with_nothing_changed() {
    let pops = Pops::new();
    let mut taken = woman(3, 22, "a");
    taken.spouses = vec![4];
    let mut husband = man(4, 22, "a");
    husband.spouses = vec![3];
    let mut store = store_of(vec![
        man(1, 25, "a"),
        man(2, 25, "a"),
        taken,
        husband,
        woman(5, 20, "a"),
    ]);
    let before = bytes(&store);
    // Two men; a wife with a living husband; a missing character.
    for (a, b) in [(1, 2), (1, 3), (1, 99)] {
        assert!(marry(&mut store, &pops, a, b).is_err(), "{a} {b}");
        assert_eq!(bytes(&store), before);
    }
    assert!(pops.moves().is_empty());
}

#[test]
fn a_widow_marries_again_and_the_happening_fires_once_for_each_spouse() {
    let pops = Pops::new();
    let mut widow = woman(2, 30, "a");
    widow.spouses = vec![9];
    let mut store = store_of(vec![man(1, 25, "a"), widow]);
    let mut env = Env::new("widow");
    store
        .arrange_marriage(
            &mut world(&rules().events, &rules().lifecycle, &mut env, &pops, 7),
            1,
            2,
            today(),
        )
        .expect("marriage");
    assert_eq!(get(&store, 2).spouses, [9, 1]);
    assert_eq!(get(&store, 1).spouses, [2]);
    for id in [1, 2] {
        let lines = env.lines(id);
        assert_eq!(
            lines.iter().filter(|line| line.contains("married")).count(),
            1,
            "{id}: {lines:?}"
        );
    }
}

/// A log that can append nothing.
struct Failing;

impl LogSink for Failing {
    fn append(&mut self, _: u64, _: GameTime, _: &str) -> io::Result<()> {
        Err(io::Error::other("no log"))
    }
}

#[test]
fn a_marriage_whose_output_fails_stands_and_says_so() {
    let pops = Pops::new();
    let mut store = store_of(vec![man(1, 25, "a"), woman(2, 20, "b")]);
    let env = Env::new("failing");
    let mut archive = env.archive;
    let wedding = store
        .arrange_marriage(
            &mut World {
                rules: &rules().events,
                personality: &rules().personality,
                genetics: &rules().genetics,
                lifecycle: &rules().lifecycle,
                seed: 7,
                populations: &pops,
                archive: &mut archive,
                logs: &mut Failing,
            },
            1,
            2,
            today(),
        )
        .expect("committed");
    assert!(matches!(wedding.output, Some(EventError::Log(_))));
    assert!(married(&store, 1, 2));
    assert_eq!(get(&store, 2).pop, locator("a"));
}
