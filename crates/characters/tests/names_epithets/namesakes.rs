//! Namesake eligibility, chance, and weighting.

use super::*;

#[test]
fn the_father_is_a_candidate_only_when_dead_and_for_sons_the_mother_is_never_dead_at_her_delivery()
{
    let family = family();
    let (sons, daughters) = trials(&kind("father"), &family, &[2]);
    assert!(all_are(&sons, FATHER), "{sons:?}");
    // A daughter's candidate would be her mother, who is delivering: none, so the pool.
    assert!(none_is_a_relative(&daughters), "{daughters:?}");
    // A living father: no candidate.
    let (sons, daughters) = trials(&kind("father"), &family, &[]);
    assert!(none_is_a_relative(&sons) && none_is_a_relative(&daughters));
}

#[test]
fn the_grandfather_is_the_fathers_father_for_a_son_and_the_mothers_mother_for_a_daughter_live_or_dead()
 {
    let family = family();
    for dead in [&[][..], &[20, 31][..]] {
        let (sons, daughters) = trials(&kind("grandfather"), &family, dead);
        assert!(all_are(&sons, GRAN), "{sons:?} (dead {dead:?})");
        assert!(all_are(&daughters, GRANNY), "{daughters:?} (dead {dead:?})");
    }
    // An unknown or unreadable grandparent is no candidate.
    let mut orphans = family.clone();
    orphans.get_mut(&2).unwrap().father = UNKNOWN;
    orphans.get_mut(&1).unwrap().mother = UNKNOWN;
    let (sons, daughters) = trials(&kind("grandfather"), &orphans, &[]);
    assert!(none_is_a_relative(&sons) && none_is_a_relative(&daughters));
}

#[test]
fn an_uncle_is_a_dead_brother_of_the_father_and_an_aunt_a_dead_sister_of_the_mother() {
    let family = family();
    // Dead: the father's brother (22) and sister (23), the mother's sister (32) and brother (33).
    let (sons, daughters) = trials(&kind("uncle"), &family, &[22, 23, 32, 33]);
    assert!(all_are(&sons, UNCLE), "{sons:?}");
    assert!(all_are(&daughters, MOTHERS_SISTER), "{daughters:?}");
    // Living ones are not candidates, and neither is anyone of the other side or sex.
    let (sons, daughters) = trials(&kind("uncle"), &family, &[]);
    assert!(none_is_a_relative(&sons) && none_is_a_relative(&daughters));
    let (sons, daughters) = trials(&kind("uncle"), &family, &[23, 33]);
    assert!(none_is_a_relative(&sons) && none_is_a_relative(&daughters));
}

#[test]
fn an_ancestor_is_a_dead_one_of_the_childs_sex_on_its_side_beyond_the_grandfather() {
    let family = family();
    // The great-grandfathers of a son (40 and 42) are candidates; the grandfather (20, dead) is not an ancestor, and neither is the
    // woman 41 or the mother's side. A daughter's is the mother's mother's mother (43).
    let (sons_of_the_grandfather, _) = trials(&kind("ancestor"), &family, &[20, 41, 30, 31]);
    assert!(
        none_is_a_relative(&sons_of_the_grandfather),
        "{sons_of_the_grandfather:?}"
    );
    let (sons, _) = trials(&kind("ancestor"), &family, &[40]);
    assert!(all_are(&sons, ANC_FF), "{sons:?}");
    let (sons, _) = trials(&kind("ancestor"), &family, &[42]);
    assert!(all_are(&sons, ANC_MF), "{sons:?}");
    let (sons, daughters) = trials(&kind("ancestor"), &family, &[40, 42, 43]);
    assert!(sons.iter().all(|n| n == ANC_FF || n == ANC_MF), "{sons:?}");
    assert!(
        sons.iter().any(|n| n == ANC_FF) && sons.iter().any(|n| n == ANC_MF),
        "both are drawn: {sons:?}"
    );
    assert!(all_are(&daughters, ANC_MMM), "{daughters:?}");
    // Live ancestors do not count.
    let (sons, daughters) = trials(&kind("ancestor"), &family, &[]);
    assert!(none_is_a_relative(&sons) && none_is_a_relative(&daughters));
}

#[test]
fn a_fathers_friend_is_no_candidate_until_slice_six() {
    let family = family();
    let (sons, daughters) = trials(&kind("fathers_friend"), &family, &[2, 20, 22, 40]);
    assert!(none_is_a_relative(&sons) && none_is_a_relative(&daughters));
}

#[test]
fn a_kind_without_a_candidate_passes_its_chance_on_added_to_the_next_kinds_base() {
    let family = family();
    let order = |order: &[(&str, u32)]| {
        lifecycle_with(|l| {
            l.namesakes.order = order.iter().map(|(k, c)| ((*k).to_owned(), *c)).collect();
        })
    };
    let half = PPB / 2;
    // The grandfather alone at one half: some sons are named for him and some are not.
    let (alone, _) = trials(&order(&[("grandfather", half)]), &family, &[]);
    assert!(
        alone.iter().any(|n| n == GRAN) && !all_are(&alone, GRAN),
        "{alone:?}"
    );
    // `fathers_friend` has no candidate: its half passes on, and half + half is certain (the sons are all named for him).
    let carried = order(&[("fathers_friend", half), ("grandfather", half)]);
    let (sons, _) = trials(&carried, &family, &[]);
    assert!(all_are(&sons, GRAN), "{sons:?}");
    // The carried chance is spent by the kind that has candidates, win or lose: `fathers_friend` carries 1/2 to `grandfather`
    // (chance 1/2, rolled), and `uncle` after it has only its own 1/2. Were the carry kept, `uncle` would be certain and no son
    // would be given a pool name.
    let spent = order(&[
        ("fathers_friend", half),
        ("grandfather", 0),
        ("uncle", half),
    ]);
    let (sons, _) = trials(&spent, &family, &[22]);
    assert!(sons.iter().any(|n| n == GRAN), "{sons:?}");
    assert!(sons.iter().any(|n| n == UNCLE), "{sons:?}");
    assert!(
        sons.iter().any(|n| !n.starts_with('Z')),
        "a pool name: {sons:?}"
    );
}

#[test]
fn a_rulers_importance_doubles_the_chance_after_the_carried_chance_is_added() {
    let mut family = family();
    let quarter = PPB / 4;
    let order = lifecycle_with(|l| {
        l.namesakes.order = vec![
            ("fathers_friend".to_owned(), quarter),
            ("grandfather".to_owned(), quarter),
        ];
    });
    // Not a ruler: (1/4 + 1/4) x 1 = 1/2, so some sons are not named for him.
    let (plain, _) = trials(&order, &family, &[]);
    assert!(
        !all_are(&plain, GRAN) && plain.iter().any(|n| n == GRAN),
        "{plain:?}"
    );
    // A ruler: (1/4 + 1/4) x 2 = 1, certain. (Were the factor applied to the base alone, 1/4 x 2 + 1/4 would be 3/4.)
    family.get_mut(&20).unwrap().office = Some(Office::Ruler);
    let (sons, _) = trials(&order, &family, &[]);
    assert!(all_are(&sons, GRAN), "{sons:?}");
    // Heir and high cleric count 0: the same as no office.
    for office in [Office::Heir, Office::HighCleric] {
        family.get_mut(&20).unwrap().office = Some(office);
        let (sons, _) = trials(&order, &family, &[]);
        assert!(!all_are(&sons, GRAN), "{office:?} {sons:?}");
    }
    // An archived ruler counts by the marker of its archived record.
    family.get_mut(&20).unwrap().office = Some(Office::Ruler);
    let (sons, _) = trials(&order, &family, &[20]);
    assert!(all_are(&sons, GRAN), "{sons:?}");
}

#[test]
fn a_member_of_a_ruling_house_adds_half_to_the_importance_through_a_living_ruler_of_its_house() {
    let mut family = family();
    // A chance of 2/3 is lifted to certain by the extra half (2/3 x 1.5) and not by nothing.
    let order =
        lifecycle_with(|l| l.namesakes.order = vec![("grandfather".to_owned(), 666_666_667)]);
    let (plain, _) = trials(&order, &family, &[]);
    assert!(
        !all_are(&plain, GRAN) && plain.iter().any(|n| n == GRAN),
        "{plain:?}"
    );
    // The grandfather (20) is of the house `ui_neill` whose living ruler is 60, another man: the grandfather himself is no ruler.
    "ui_neill".clone_into(&mut family.get_mut(&20).unwrap().life.house);
    let mut ruler = named(60, Sex::Male, "Zruler");
    ruler.office = Some(Office::Ruler);
    "ui_neill".clone_into(&mut ruler.life.house);
    family.insert(60, ruler);
    let (sons, _) = trials(&order, &family, &[]);
    assert!(all_are(&sons, GRAN), "{sons:?}");
    // The same with the grandfather dead and archived: the house of his record counts, the ruling being now.
    let (sons, _) = trials(&order, &family, &[20]);
    assert!(all_are(&sons, GRAN), "{sons:?}");
    // A house with no living ruler, and a member of another house, are plain.
    let mut lapsed = family.clone();
    lapsed.get_mut(&60).unwrap().office = None;
    let (sons, _) = trials(&order, &lapsed, &[]);
    assert!(!all_are(&sons, GRAN), "{sons:?}");
    let mut elsewhere = family.clone();
    "dal_riata".clone_into(&mut elsewhere.get_mut(&20).unwrap().life.house);
    let (sons, _) = trials(&order, &elsewhere, &[]);
    assert!(!all_are(&sons, GRAN), "{sons:?}");
    // A ruler of a ruling house counts both: 1 + 0.5. At 0.4 the chance is 0.4 x 2.5 = 1.
    let mut both = family.clone();
    both.get_mut(&20).unwrap().office = Some(Office::Ruler);
    let both_order =
        lifecycle_with(|l| l.namesakes.order = vec![("grandfather".to_owned(), 400_000_000)]);
    let (sons, _) = trials(&both_order, &both, &[]);
    assert!(all_are(&sons, GRAN), "{sons:?}");
}

#[test]
fn the_pick_is_weighted_by_one_plus_importance_over_a_large_sample() {
    // 400 couples with the same dead great-grandfathers 40 (the parents of the husband's father 20, a ruler or not) and 42 (a plain
    // man, the father of 21): a ruler weighs 2000 against 1000.
    let share = |ruler: bool| {
        let lifecycle = lifecycle_with(|l| {
            l.namesakes.order = vec![("ancestor".to_owned(), PPB)];
            l.conception.twins_ppb = 0;
            l.conception.triplets_ppb = 0;
        });
        let family = family();
        let mut env = Env::new("sample");
        let mut live = Vec::new();
        for id in [20, 21] {
            let mut c = family[&id].clone();
            c.children.clear();
            live.push(c);
        }
        for id in [40, 42] {
            let mut c = family[&id].clone();
            c.death = Some(date(760, 1, 1));
            if id == 40 && ruler {
                c.office = Some(Office::Ruler);
            }
            env.archive.append_record(&c);
        }
        for k in 0..400 {
            let mut wife = person(100 + 2 * k, date(743, 6, 1), "a", Sex::Female);
            wife.life.pregnant_by = Some(101 + 2 * k);
            wife.life.due = Some(date(768, 10, 1));
            let mut husband = person(101 + 2 * k, date(738, 6, 1), "a", Sex::Male);
            husband.father = 20;
            husband.mother = 21;
            live.push(wife);
            live.push(husband);
        }
        let mut store = store_with_next(live, 10_000);
        store
            .run_deliveries(&mut world(&lifecycle, &mut env, &PAGAN), date(768, 10, 1))
            .expect("delivery");
        let sons: Vec<&Character> = store
            .iter()
            .filter(|c| c.id >= 10_000 && c.sex == Sex::Male)
            .collect();
        assert!(sons.len() > 150, "{} sons", sons.len());
        let of_forty = sons.iter().filter(|c| c.name == ANC_FF).count();
        assert_eq!(
            of_forty + sons.iter().filter(|c| c.name == ANC_MF).count(),
            sons.len()
        );
        of_forty * 1000 / sons.len()
    };
    let with_ruler = share(true);
    let without = share(false);
    assert!(
        (560..770).contains(&with_ruler),
        "a ruler's share {with_ruler} per mille, about 2/3"
    );
    assert!(
        (400..600).contains(&without),
        "an equal share {without} per mille, about 1/2"
    );
}
