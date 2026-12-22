//! Placement and generation of relatives of clergy.

use super::*;

/// The ids of the generated parents of the figures named `names`.
fn parents_of(s: &Started, names: &[&str]) -> Vec<Character> {
    names
        .iter()
        .map(|name| named(s, name))
        .flat_map(|c| [c.father, c.mother])
        .filter(|id| *id != UNKNOWN)
        .map(|id| support::record(&s.store, &s.env, id))
        .collect()
}

#[test]
fn a_living_parent_of_a_monk_lives_in_the_places_peasant_pop_or_at_the_nearest_place_with_one() {
    let s = go("relatives");
    // The church has peasants of the monk's culture; the isle has none, so the nearest place with some (the church, 20 km, not the farm,
    // 40 km) takes them.
    let church = parents_of(&s, &["Zzabbot"]);
    let isle = parents_of(&s, &["isle1", "isle2", "isle3", "isle4", "isle5", "isle6"]);
    let mut living = 0;
    for parent in church.iter().chain(&isle) {
        if let Some(c) = s.store.get(parent.id) {
            living += 1;
            assert!(
                c.pop.place == "church" || c.pop.place == "farm",
                "{:?}",
                c.pop
            );
            assert_ne!(c.pop, locator("isle", 0), "never in the clergy pop");
        }
    }
    assert!(living >= 3, "the monks' parents are mostly alive: {living}");
    for parent in &isle {
        if let Some(c) = s.store.get(parent.id) {
            assert_eq!(
                c.pop,
                locator("church", 1),
                "the nearest peasant pop of the culture"
            );
        }
    }
    // Its spouse and children, being relatives too, are outside the clergy pop as well.
    for monk in ["Zzabbot", "isle1", "isle2", "isle3"] {
        let c = live(&s, monk);
        assert!(c.pop.place == "church" || c.pop.place == "isle");
        for relative in c
            .spouses
            .iter()
            .chain(&c.children)
            .filter_map(|id| s.store.get(*id))
        {
            assert_ne!(
                relative.pop, c.pop,
                "{monk}'s relative is not in the clergy pop"
            );
        }
    }
}

#[test]
fn at_a_place_with_no_peasants_a_monks_living_parent_lives_at_the_nearest_peasant_pop_not_the_places_labourers()
 {
    let s = go("labourers");
    let parents = parents_of(&s, &["hermit1", "hermit2"]);
    let living: Vec<_> = parents.iter().filter_map(|p| s.store.get(p.id)).collect();
    assert!(!living.is_empty(), "a parent of a monk of 18 is alive");
    for c in living {
        assert_eq!(
            c.pop,
            locator("farm", 0),
            "the nearest peasant pop of the culture, not the hermitage's labourers"
        );
    }
    assert_eq!(
        s.store.pop_count(&locator("hermit", 0)),
        2,
        "the clergy pop holds its two monks and no relative"
    );
    assert_eq!(
        s.store.pop_count(&locator("hermit", 1)),
        0,
        "the labourer pop holds only whom the research put there"
    );
}

/// A lay slot at a place with no peasants (`crag`) and one at a place with them (`glen`).
const LAY_SLOTS: &str = r#"
[[slot]]
key = "crag_slot"
location = "crag"
[[slot.member]]
role = "craftsman"
count = 4
pop = "labourer"
sex = "m"
[[slot.member]]
role = "retainer"
count = 3
pop = "noble"
sex = "m"

[[slot]]
key = "hermit_slot"
location = "hermit"
[[slot.member]]
role = "craftsman"
count = 3
pop = "labourer"
sex = "m"
[[slot.member]]
role = "monk"
count = 2
pop = "clergy"
sex = "m"

[[slot]]
key = "glen_slot"
location = "glen"
[[slot.member]]
role = "retainer"
count = 6
pop = "noble"
sex = "m"
"#;

#[test]
fn at_a_monastic_place_every_relative_lives_at_the_nearest_peasant_pop_and_elsewhere_families_stay()
{
    let pops = pops(400);
    let mut env = Env::new("lay");
    let mut store = CharacterStore::default();
    {
        let mut w = world(shipped(), &mut env, &pops, 1);
        store
            .start_768(&mut w, &data_of(&[], &[], LAY_SLOTS), start_day())
            .expect("the start");
    }
    let s = Started {
        store,
        env,
        pops,
        report: StartReport::default(),
    };
    let members = |slot: &str| -> Vec<Character> {
        s.store
            .iter()
            .filter(|c| c.life.slot_key == slot)
            .cloned()
            .collect()
    };
    let living_parents = |c: &Character| -> Vec<Character> {
        [c.father, c.mother]
            .into_iter()
            .filter_map(|id| s.store.get(id))
            .cloned()
            .collect()
    };
    // `hermit` is monastic (a clergy pop and no peasant or noble pop): its craftsmen, lay members of the labourer pop, and its monks stay put, their
    // pops hold only them, and their living generated parents live at the nearest Mumu peasant pop, the farm.
    let hermit = members("hermit_slot");
    assert_eq!(hermit.len(), 5);
    assert_eq!(
        s.store.pop_count(&locator("hermit", 1)),
        3,
        "the labourer pop holds only its slot members"
    );
    assert_eq!(
        s.store.pop_count(&locator("hermit", 0)),
        2,
        "the clergy pop holds only its slot members"
    );
    let mut away = 0;
    for member in &hermit {
        for parent in living_parents(member) {
            away += 1;
            assert_eq!(parent.pop, locator("farm", 0), "{}", member.name);
        }
    }
    assert!(away > 0, "some parents are alive");
    // `crag` is a noble seat with no peasants: families stay in the character's pop, whatever it is.
    let crag = members("crag_slot");
    assert_eq!(crag.len(), 7);
    let mut stayed = 0;
    for member in &crag {
        for parent in living_parents(member) {
            stayed += 1;
            assert_eq!(
                parent.pop, member.pop,
                "{} at a noble seat keeps its family",
                member.name
            );
        }
    }
    assert!(stayed > 0);
    // At `glen`, which has a peasant pop, a lay member's relatives stay in his pop as well.
    let glen = members("glen_slot");
    assert_eq!(glen.len(), 6);
    for member in &glen {
        assert_eq!(member.pop, locator("glen", 0));
        for parent in living_parents(member) {
            assert_eq!(parent.pop, locator("glen", 0));
        }
    }
    assert_eq!(
        s.store.pop_count(&locator("glen", 1)),
        0,
        "none of them went to the peasants"
    );
}

#[test]
fn a_surviving_parent_of_a_monk_of_a_culture_with_no_other_pop_is_abroad() {
    let s = go("abroad");
    assert!(
        s.report.abroad >= 1,
        "the Northumbrian monks' parents are alive and abroad"
    );
    let monks = ["eng1", "eng2", "eng3", "eng4", "eng5", "eng6"];
    let mut abroad = Vec::new();
    for parent in parents_of(&s, &monks) {
        assert!(
            s.store.get(parent.id).is_none(),
            "no live relative of a Northumbrian monk: {parent:?}"
        );
        if parent.life.departure == Departure::Abroad {
            abroad.push(parent);
        } else {
            assert!(
                parent.death.is_some(),
                "a parent not abroad is dead, with a date"
            );
        }
    }
    assert_eq!(abroad.len(), s.report.abroad);
    for parent in &abroad {
        // Archived with the state, alive or dead unknown to the game: no death, no head, no simulation.
        assert_eq!(parent.death, None);
        assert!(parent.archivable());
        assert!(!parent.children.is_empty());
    }
    // It resolves as a parent through a real reopen of the archive and the canonical encoding.
    let reopened = Archive::open(s.env.archive_path()).expect("reopens");
    let child = named(&s, "eng1");
    let parent_id = [child.father, child.mother]
        .into_iter()
        .find(|id| abroad.iter().any(|p| p.id == *id))
        .or_else(|| abroad.first().map(|p| p.id))
        .expect("a parent abroad");
    let held = reopened.get(parent_id).expect("readable").expect("held");
    assert_eq!(held.life.departure, Departure::Abroad);
    assert_eq!(
        Character::from_bytes(&held.to_bytes().expect("encodes")).expect("decodes"),
        held
    );
    // Abroad parents take no head: the Northumbrian clergy pop holds six monks and nobody else.
    assert_eq!(s.store.pop_count(&locator("mayo", 0)), 6);
}

#[test]
fn the_start_is_the_one_thing_that_places_relatives_beside_clergy() {
    // Outside the start, a generated parent of a monk is placed in the monk's own pop, as slice 7 made it.
    let pops = pops(400);
    let mut env = Env::new("play");
    let mut store = CharacterStore::default();
    let id = {
        let mut w = world(shipped(), &mut env, &pops, 5);
        let request = ck_characters::generator::GenerateRequest::new(
            locator("isle", 0),
            Sex::Male,
            ck_characters::generator::Birth::On(date(752, 1, 1)),
            "clergy",
            start_day(),
        );
        store.generate(&mut w, &request).expect("a generation").id
    };
    let monk = store.get(id).expect("live").clone();
    for parent in [monk.father, monk.mother] {
        if let Some(live) = store.get(parent) {
            assert_eq!(
                live.pop,
                locator("isle", 0),
                "in play the relatives are in the pop"
            );
        }
    }
}
