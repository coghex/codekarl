//! Creation transactions, parent links, genetic persistence and source constraints.

use super::*;

// --- the creation path -----------------------------------------------------------------------------------------------

#[test]
fn a_child_of_a_live_ruler_and_mother_is_linked_both_ways_and_full_at_once() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 51);
    let mut store = CharacterStore::default();
    let none = archive("ruler");
    let father = founder(&mut store, &ctx, Sex::Male, &state);
    let mother = founder(&mut store, &ctx, Sex::Female, &state);
    store
        .set_office(father, Some(Office::Ruler), date(768, 1, 1))
        .expect("office");
    let id = child(
        &mut store,
        &ctx,
        Sex::Female,
        (father, mother),
        &state,
        &none,
    )
    .expect("child");
    let record = store.get(id).expect("live");
    assert_eq!((record.father, record.mother), (father, mother));
    assert_eq!(store.get(father).expect("live").children, [id]);
    assert_eq!(store.get(mother).expect("live").children, [id]);
    assert_eq!(store.tier(id, date(768, 1, 1)), Some(Tier::Full));
    assert_eq!(store.tier(mother, date(900, 1, 1)), Some(Tier::Coarse));
    assert_eq!(id, 3, "identifiers are assigned in creation order");
}

#[test]
fn a_child_of_an_archived_parent_links_to_it_and_the_archive_is_unchanged() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 52);
    let mut store = CharacterStore::default();
    let mut dead = archive("archived-parent");
    let father = founder(&mut store, &ctx, Sex::Male, &state);
    let mother = founder(&mut store, &ctx, Sex::Female, &state);
    let before = store.get(father).expect("live").clone();
    store
        .state_die(father, date(768, 6, 1), &mut dead)
        .expect("dies");
    let id = child(&mut store, &ctx, Sex::Male, (father, mother), &state, &dead).expect("child");
    assert_eq!(store.get(id).expect("live").father, father);
    assert_eq!(store.get(mother).expect("live").children, [id]);
    let archived = dead.get(father).expect("read").expect("archived");
    assert_eq!(
        archived.children, before.children,
        "the archive is append-only"
    );
    assert_eq!(archived.genetics, before.genetics);
    assert_eq!(
        store
            .lookup(father, &dead)
            .expect("lookup")
            .expect("resolves")
            .id,
        father
    );
}

#[test]
fn a_refused_creation_changes_nothing() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 53);
    let mut store = CharacterStore::default();
    let none = archive("refusals");
    let man = founder(&mut store, &ctx, Sex::Male, &state);
    let woman = founder(&mut store, &ctx, Sex::Female, &state);
    let before = store.clone();
    let bytes = store.to_bytes().expect("encode");
    for (parents, error) in [
        ((woman, woman), Error::WrongSex),
        ((man, man), Error::WrongSex),
        ((woman, man), Error::WrongSex),
        ((999, woman), Error::MissingCharacter),
        ((man, 999), Error::MissingCharacter),
    ] {
        assert_eq!(
            child(&mut store, &ctx, Sex::Male, parents, &state, &none),
            Err(error)
        );
        assert_eq!(store, before, "no id, record or link for {parents:?}");
        assert_eq!(store.to_bytes().expect("encode"), bytes);
    }
    let lineage = Lineage {
        father: man,
        mother: woman,
        archive: &none,
    };
    for heads in [None, Some(2)] {
        let result = store.state_create_child(
            &ctx,
            new(Sex::Male),
            &state,
            &lineage,
            &Pops(|_: &PopLocator| heads),
        );
        assert_eq!(
            result,
            Err(if heads.is_none() {
                Error::MissingPop
            } else {
                Error::PopFull
            })
        );
        assert_eq!(store, before);
    }
    let result = store.create_founder(
        &ctx,
        new(Sex::Male),
        &state,
        &Pops(|_: &PopLocator| Some(2)),
    );
    assert_eq!(result, Err(Error::PopFull));
    assert_eq!(
        store.create_founder(&ctx, new(Sex::Male), &PopGenetics::default(), &Pops(roomy)),
        Err(Error::Genetics),
        "an unseeded pop cannot make genetics"
    );
    assert_eq!(store, before);
    // The next creation still gets the next identifier.
    assert_eq!(
        child(&mut store, &ctx, Sex::Male, (man, woman), &state, &none),
        Ok(3)
    );
}

#[test]
fn an_unknown_parent_is_a_synthetic_founder_of_the_childs_pop_and_is_not_stored() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 54);
    let mut store = CharacterStore::default();
    let none = archive("unknown");
    let mother = founder(&mut store, &ctx, Sex::Female, &state);
    let id = child(
        &mut store,
        &ctx,
        Sex::Male,
        (UNKNOWN, mother),
        &state,
        &none,
    )
    .expect("child");
    let record = store.get(id).expect("live");
    assert_eq!((record.father, record.mother), (UNKNOWN, mother));
    assert!(state.paternal.contains_key(&record.genetics.paternal));
    assert_eq!(
        store.iter().count(),
        2,
        "the synthetic parent is not stored"
    );
    assert_eq!(store.get(mother).expect("live").children, [id]);
    // Both parents unknown, through the normal entry point; and the result is reproducible.
    let both = child(
        &mut store,
        &ctx,
        Sex::Female,
        (UNKNOWN, UNKNOWN),
        &state,
        &none,
    )
    .expect("child");
    let mut again = CharacterStore::default();
    let first = founder(&mut again, &ctx, Sex::Female, &state);
    assert_eq!(first, mother);
    assert_eq!(
        child(&mut again, &ctx, Sex::Male, (UNKNOWN, first), &state, &none),
        Ok(id)
    );
    assert_eq!(
        again.get(id).expect("live").genetics,
        store.get(id).expect("live").genetics
    );
    assert!(store.get(both).is_some());
}

#[test]
fn the_genetic_record_survives_save_load_death_and_set_parents() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 55);
    let mut store = CharacterStore::default();
    let mut dead = archive("roundtrip");
    let father = founder(&mut store, &ctx, Sex::Male, &state);
    let mother = founder(&mut store, &ctx, Sex::Female, &state);
    let id = child(
        &mut store,
        &ctx,
        Sex::Female,
        (father, mother),
        &state,
        &dead,
    )
    .expect("child");
    let genes = record(&store, id).clone();
    let loaded = CharacterStore::from_bytes(&store.to_bytes().expect("encode")).expect("decode");
    assert_eq!(loaded, store);
    assert_eq!(record(&loaded, id), &genes);
    // Re-pointing the relationship later does not touch genetics.
    store
        .set_parents(id, mother, father, date(768, 2, 1))
        .expect("parents");
    assert_eq!(record(&store, id), &genes);
    // Death archives the record with its genetics.
    store
        .state_die(id, date(769, 1, 1), &mut dead)
        .expect("dies");
    let archived: Character = dead.get(id).expect("read").expect("archived");
    assert_eq!(*archived.genetics, genes);
    let reopened = Archive::open(
        std::env::temp_dir().join(format!("ck-genetics-{}-roundtrip", std::process::id())),
    )
    .expect("reopen");
    assert_eq!(
        *reopened.get(id).expect("read").expect("archived").genetics,
        genes
    );
}

#[test]
fn creations_are_deterministic_and_a_later_creation_leaves_earlier_ones_alone() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 56);
    let make = |extra: bool| {
        let mut store = CharacterStore::default();
        let none = archive("determinism");
        let father = founder(&mut store, &ctx, Sex::Male, &state);
        let mother = founder(&mut store, &ctx, Sex::Female, &state);
        let first =
            child(&mut store, &ctx, Sex::Male, (father, mother), &state, &none).expect("child");
        if extra {
            child(
                &mut store,
                &ctx,
                Sex::Female,
                (mother, father),
                &state,
                &none,
            )
            .expect_err("a woman is not a father");
            child(
                &mut store,
                &ctx,
                Sex::Female,
                (father, mother),
                &state,
                &none,
            )
            .expect("appended");
        }
        (store, first)
    };
    let (plain, a) = make(false);
    let (again, _) = make(false);
    let (appended, b) = make(true);
    assert_eq!(
        plain, again,
        "the same sequence and seed give the same genetics"
    );
    assert_eq!(a, b);
    assert_eq!(
        record(&plain, a),
        record(&appended, b),
        "an appended creation leaves A unchanged"
    );
    let other = context(genetics, 57);
    let mut elsewhere = CharacterStore::default();
    let id = founder(&mut elsewhere, &other, Sex::Male, &state);
    assert_ne!(
        record(&elsewhere, id),
        record(&plain, 1),
        "a different seed gives different genetics"
    );
}

#[test]
fn no_floating_point_type_appears_in_the_genetic_state_or_its_arithmetic() {
    let float32 = concat!("f", "32");
    let float64 = concat!("f", "64");
    for (name, source) in [
        ("characters genetics", include_str!("../../src/genetics.rs")),
        (
            "economy genetics",
            include_str!("../../../economy/src/genetics.rs"),
        ),
        (
            "economy genetics parsing",
            include_str!("../../../economy/src/genetics/parsing.rs"),
        ),
    ] {
        assert!(!source.contains(float32), "{name} uses a 32-bit float");
        assert!(!source.contains(float64), "{name} uses a 64-bit float");
    }
}
