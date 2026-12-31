//! Registry identity, kind tokens, reference counting, retirement draining, and slot reuse tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// Identities, kinds
// ---------------------------------------------------------------------------------------------

#[test]
fn two_registries_differ_and_one_made_after_a_drop_has_a_new_identity() {
    let first = registry(1);
    let second = registry(1);
    assert_ne!(first.id(), second.id());
    let dropped = first.id();
    drop(first);
    let third = registry(1);
    assert_ne!(third.id(), dropped);
    assert_ne!(third.id(), second.id());
}

#[test]
fn a_registry_needs_a_slot_and_an_identity() {
    assert_eq!(
        TextureRegistry::<u32>::new(0, None).unwrap_err(),
        NewError::ZeroCapacity
    );
    let exhausted = TextureRegistry::<u32>::with_id(1, None, Err(RegistryIdsExhausted));
    assert_eq!(exhausted.unwrap_err(), NewError::Ids(RegistryIdsExhausted));
}

#[test]
fn a_key_of_another_registry_is_foreign_everywhere_and_the_zero_registry_always_is() {
    let (a, b) = (registry(2), registry(2));
    let key = a.create(1).unwrap();
    let foreign = HandleError::Foreign(key);
    assert_eq!(b.check(key), Err(foreign));
    assert_eq!(b.retain(key).unwrap_err(), foreign);
    assert_eq!(b.release(key), Err(foreign));
    assert_eq!(b.with_value(key, |v| *v), Err(foreign));
    assert_eq!(b.with_entry_value(key, |v| *v), Err(foreign));
    assert_eq!(b.finish_retirement(key).unwrap_err(), foreign);
    // The original is untouched by all of that.
    assert_eq!(a.check(key), Ok(()));
    let zero =
        TextureKey::from_token("ck1:tex:0000000000000000:00000000:0000000000000001").unwrap();
    assert_eq!(zero.registry().get(), 0);
    assert_eq!(a.check(zero), Err(HandleError::Foreign(zero)));
}

#[test]
fn a_quad_token_is_the_wrong_kind_and_a_key_round_trips_through_its_token() {
    let quad = "ck1:quad:0000000000000001:00000000:0000000000000001";
    assert_eq!(
        TextureKey::from_token(quad),
        Err(HandleError::WrongKind {
            expected: TokenKind::Texture,
            found: TokenKind::Quad
        })
    );
    assert!(matches!(
        TextureKey::from_token("nonsense"),
        Err(HandleError::Token(TokenError::FieldCount))
    ));
    let registry = registry(1);
    let key = registry.create(5).unwrap();
    let text = key.to_string();
    assert_eq!(text.len(), 50);
    assert_eq!(TextureKey::from_token(&text), Ok(key));
}

// ---------------------------------------------------------------------------------------------
// Stale handles, ownership
// ---------------------------------------------------------------------------------------------

#[test]
fn after_release_every_use_is_stale_and_the_slot_comes_back_with_the_next_generation() {
    let registry = registry(1);
    let old = registry.create(10).unwrap();
    assert_eq!(registry.release(old), Ok(()));
    let stale = HandleError::Stale(old);
    assert_eq!(registry.check(old), Err(stale));
    assert_eq!(registry.retain(old).unwrap_err(), stale);
    assert_eq!(registry.with_value(old, |v| *v), Err(stale));
    assert_eq!(registry.release(old), Err(stale));
    assert_eq!(drained(&registry), [old]);
    assert_eq!(registry.finish_retirement(old), Ok(10));
    let new = registry.create(20).unwrap();
    assert_eq!(
        (new.slot(), new.generation()),
        (old.slot(), old.generation() + 1)
    );
    assert_eq!(registry.check(old), Err(stale));
    assert_eq!(registry.with_value(new, |v| *v), Ok(20));
    assert_eq!(registry.check(new), Ok(()));
}

#[test]
fn a_reference_keeps_a_released_entry_live_and_it_retires_when_the_last_clone_drops() {
    let (registry, woken) = Woken::registry(1);
    let key = registry.create(7).unwrap();
    let first = registry.retain(key).unwrap();
    let second = first.clone();
    let third = second.clone();
    assert_eq!(first.key(), key);
    registry.release(key).unwrap();
    assert_eq!(registry.stats().live, 1);
    assert_eq!(registry.stats().retiring, 0);
    assert_eq!(registry.create(1), Err(CreateError::Full { capacity: 1 }));
    // The reference still reaches the value though the public token is gone.
    assert_eq!(first.with_value(|v| std::mem::replace(v, 8)), 7);
    assert_eq!(
        registry.with_value(key, |v| *v),
        Err(HandleError::Stale(key))
    );
    drop(first);
    drop(second);
    assert_eq!(
        (registry.stats().retiring, woken.calls()),
        (0, 0),
        "a clone is still held"
    );
    drop(third);
    assert_eq!((registry.stats().live, registry.stats().retiring), (0, 1));
    assert_eq!(woken.calls(), 1);
    assert_eq!(drained(&registry), [key]);
    assert_eq!(registry.finish_retirement(key), Ok(8));
}

#[test]
fn reference_count_follows_clone_and_drop() {
    let (registry, _woken) = Woken::registry(1);
    let key = registry.create(7).unwrap();
    let first = registry.retain(key).unwrap();
    assert_eq!(first.reference_count(), 1);
    let second = first.clone();
    assert_eq!(first.reference_count(), 2);
    assert_eq!(second.reference_count(), 2);
    drop(second);
    assert_eq!(first.reference_count(), 1);
}

#[test]
fn releasing_after_every_reference_dropped_retires_at_once() {
    let (registry, woken) = Woken::registry(2);
    let key = registry.create(1).unwrap();
    let reference = registry.retain(key).unwrap();
    drop(reference);
    // Public ownership keeps it live though no reference is left.
    assert_eq!(
        (
            registry.stats().live,
            registry.stats().retiring,
            woken.calls()
        ),
        (1, 0, 0)
    );
    registry.release(key).unwrap();
    assert_eq!(
        (
            registry.stats().live,
            registry.stats().retiring,
            woken.calls()
        ),
        (0, 1, 1)
    );
}

// ---------------------------------------------------------------------------------------------
// Capacity and retirement order
// ---------------------------------------------------------------------------------------------

#[test]
fn retiring_entries_count_as_used_until_their_retirement_finishes() {
    let registry = registry(1);
    let key = registry.create(1).unwrap();
    registry.release(key).unwrap();
    assert_eq!(registry.create(2), Err(CreateError::Full { capacity: 1 }));
    assert_eq!(registry.stats().free, 0);
    drained(&registry);
    registry.finish_retirement(key).unwrap();
    assert_eq!(registry.stats().free, 1);
    assert!(registry.create(2).is_ok());
}

#[test]
fn drain_returns_at_most_the_limit_oldest_first_and_never_the_same_key_twice() {
    let registry = registry(4);
    let keys: Vec<_> = (0..3).map(|n| registry.create(n).unwrap()).collect();
    for index in [1, 0, 2] {
        registry.release(keys[index]).unwrap();
    }
    let mut out = Vec::new();
    assert_eq!(registry.drain_retiring(&mut out, 2), 2);
    assert_eq!(out, [keys[1], keys[0]]);
    assert_eq!(registry.drain_retiring(&mut out, 0), 0);
    assert_eq!(registry.drain_retiring(&mut out, 5), 1);
    assert_eq!(out, [keys[1], keys[0], keys[2]]);
    assert_eq!(registry.drain_retiring(&mut out, 5), 0);
    assert_eq!(out.len(), 3);
}

#[test]
fn finish_refuses_a_live_entry_a_stale_generation_and_a_key_already_finished() {
    let registry = registry(1);
    let key = registry.create(1).unwrap();
    assert_eq!(
        registry.finish_retirement(key),
        Err(HandleError::Stale(key))
    );
    registry.release(key).unwrap();
    drained(&registry);
    let wrong = TextureKey {
        generation: key.generation() + 1,
        ..key
    };
    assert_eq!(
        registry.finish_retirement(wrong),
        Err(HandleError::Stale(wrong))
    );
    assert_eq!(registry.finish_retirement(key), Ok(1));
    assert_eq!(
        registry.finish_retirement(key),
        Err(HandleError::Stale(key))
    );
    let beyond = TextureKey { slot: 5, ..key };
    assert_eq!(
        registry.finish_retirement(beyond),
        Err(HandleError::Stale(beyond))
    );
}

#[test]
fn finish_refuses_a_retiring_key_that_was_not_drained_and_changes_nothing() {
    let registry = registry(1);
    let key = registry.create(9).unwrap();
    registry.release(key).unwrap();
    for _ in 0..3 {
        assert_eq!(
            registry.finish_retirement(key),
            Err(HandleError::NotDrained(key))
        );
        assert_eq!(registry.queued(), [key], "still queued");
        assert_eq!(registry.stats().retiring, 1);
        assert_eq!(
            registry.with_entry_value(key, |v| *v),
            Ok(9),
            "still the same entry"
        );
    }
    assert_eq!(drained(&registry), [key]);
    assert_eq!(registry.finish_retirement(key), Ok(9));
}

#[test]
fn a_slot_whose_generation_is_used_up_is_never_reused() {
    let registry = registry(1);
    let first = registry.create(1).unwrap();
    let last = registry.force_generation(first, u64::MAX);
    assert_eq!(last.generation(), u64::MAX);
    registry.release(last).unwrap();
    drained(&registry);
    assert_eq!(registry.finish_retirement(last), Ok(1));
    let stats = registry.stats();
    assert_eq!(
        (stats.exhausted, stats.free, stats.live, stats.retiring),
        (1, 0, 0, 0)
    );
    for _ in 0..3 {
        assert_eq!(registry.create(2), Err(CreateError::Full { capacity: 1 }));
    }
    // The generation did not wrap to a value an old token could match.
    assert_eq!(registry.check(last), Err(HandleError::Stale(last)));
    let wrapped = TextureKey {
        generation: 0,
        ..last
    };
    assert_eq!(registry.check(wrapped), Err(HandleError::Stale(wrapped)));
    assert_eq!(
        registry.finish_retirement(last),
        Err(HandleError::Stale(last))
    );
}

#[test]
fn an_exhausted_slot_leaves_the_others_working() {
    let registry = registry(2);
    let burnt = registry.create(1).unwrap();
    let burnt = registry.force_generation(burnt, u64::MAX);
    registry.release(burnt).unwrap();
    drained(&registry);
    registry.finish_retirement(burnt).unwrap();
    let key = registry.create(2).unwrap();
    assert_ne!(key.slot(), burnt.slot());
    assert_eq!(registry.create(3), Err(CreateError::Full { capacity: 2 }));
    assert_eq!(retire(&registry, key), 2);
    let again = registry.create(4).unwrap();
    assert_eq!(
        (again.slot(), again.generation()),
        (key.slot(), key.generation() + 1)
    );
}

#[test]
fn the_oldest_freed_slot_is_taken_first_then_never_used_ones() {
    let registry = registry(3);
    let a = registry.create(0).unwrap();
    let b = registry.create(1).unwrap();
    registry.release(b).unwrap();
    registry.release(a).unwrap();
    drained(&registry);
    registry.finish_retirement(b).unwrap();
    registry.finish_retirement(a).unwrap();
    assert_eq!(
        registry.create(5).unwrap().slot(),
        b.slot(),
        "oldest freed first"
    );
    assert_eq!(registry.create(6).unwrap().slot(), a.slot());
    assert_eq!(
        registry.create(7).unwrap().slot(),
        2,
        "then the next never-used slot"
    );
}
