//! Hit-region ordering, group ownership, rectangle caps, and hit-tag validation tests.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// Destroying
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn destroying_a_group_removes_its_quads_and_hit_keys_and_makes_its_token_stale() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    let other = rig.writer.create_group().unwrap();
    rig.quad(None, 0);
    let inside_a = rig.quad(Some(group), 1);
    let inside_b = rig.quad(Some(group), 2);
    rig.quad(Some(other), 3);
    rig.writer
        .set_hit(
            "doomed",
            Some(vec![rect(0.0, 0.0, 10.0, 10.0)]),
            Some(group),
        )
        .unwrap();
    rig.writer
        .set_hit("kept", Some(vec![rect(20.0, 0.0, 10.0, 10.0)]), Some(other))
        .unwrap();
    assert_eq!(rig.order(), [0, 1, 2, 3]);
    assert_eq!(rig.writer.quad_count(), 4);
    rig.writer.destroy_group(group).unwrap();
    assert_eq!(rig.order(), [0, 3]);
    assert_eq!(rig.writer.quad_count(), 2);
    assert_eq!(rig.writer.group_count(), 1);
    assert_eq!(hit_keys_at(&rig, 5.0, 5.0), None);
    assert_eq!(hit_keys_at(&rig, 25.0, 5.0).as_deref(), Some("kept"));
    // Every token of the group is stale: the group, and the quads that were in it.
    assert_eq!(
        rig.writer.destroy_group(group),
        Err(GroupError::Stale(group))
    );
    assert_eq!(
        rig.writer.set_group_visible(group, false),
        Err(GroupError::Stale(group))
    );
    assert!(matches!(
        rig.writer.destroy_quad(inside_a),
        Err(QuadError::Stale(_))
    ));
    assert!(matches!(
        rig.writer.destroy_quad(inside_b),
        Err(QuadError::Stale(_))
    ));
    assert!(matches!(
        rig.writer
            .create_quad_in(Some(group), rig.texture.clone(), 0.0, 0.0, 1.0, 1.0),
        Err(QuadError::Group(GroupError::Stale(_)))
    ));
    // The key can be set again, in any group, now that its owner is gone; the slot's reuse does not revive the old token.
    let reused = rig.writer.create_group().unwrap();
    assert_eq!(reused.slot(), group.slot());
    assert_ne!(reused.generation(), group.generation());
    assert_eq!(rig.writer.raise_group(group), Err(GroupError::Stale(group)));
    rig.writer
        .set_hit(
            "doomed",
            Some(vec![rect(0.0, 0.0, 10.0, 10.0)]),
            Some(reused),
        )
        .unwrap();
}

#[test]
fn a_foreign_group_token_is_refused() {
    let mut rig = Rig::new();
    let mut other = Rig::new();
    let foreign = other.writer.create_group().unwrap();
    assert_eq!(
        rig.writer.raise_group(foreign),
        Err(GroupError::Foreign(foreign))
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// Frame building
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn building_a_frame_visits_each_quad_once_across_groups() {
    let service = service();
    let texture = texture(&service);
    let registry = ck_resources::RegistryId::allocate().unwrap();
    let mut scene = EditScene::new(registry, 1_000, 8);
    let groups: Vec<GroupKey> = (0..3).map(|_| scene.create_group().unwrap()).collect();
    let mut expected = 0;
    for count in [7_usize, 11, 13, 17] {
        let group = match count {
            7 => None,
            11 => Some(groups[0]),
            13 => Some(groups[1]),
            _ => Some(groups[2]),
        };
        for _ in 0..count {
            scene
                .create(texture.clone(), 0.0, 0.0, 1.0, 1.0, group)
                .unwrap();
            expected += 1;
        }
    }
    scene.set_group_visible(groups[1], false).unwrap();
    let mut visits = 0;
    let mut target = Vec::new();
    scene.build_from(scene.visible_quads().inspect(|_| visits += 1), &mut target);
    assert_eq!(
        visits,
        expected - 13,
        "each visible quad once, hidden skipped"
    );
    assert_eq!(target.len(), visits);
}

// ---------------------------------------------------------------------------------------------------------------------
// Hit regions
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn hit_regions_follow_the_groups_offset_and_clip() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.writer
        .set_hit(
            "button",
            Some(vec![rect(10.0, 10.0, 20.0, 20.0)]),
            Some(group),
        )
        .unwrap();
    rig.writer
        .set_hit("plain", Some(vec![rect(60.0, 60.0, 10.0, 10.0)]), None)
        .unwrap();
    assert!(rig.writer.publish());
    assert_eq!(hit_keys_at(&rig, 15.0, 15.0).as_deref(), Some("button"));
    // The offset moves the region.
    rig.writer.set_group_offset(group, 20.0, 5.0).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(hit_keys_at(&rig, 15.0, 15.0), None);
    assert_eq!(hit_keys_at(&rig, 35.0, 20.0).as_deref(), Some("button"));
    // The edges are exact: half-open, in pointer units.
    assert_eq!(hit_keys_at(&rig, 30.0, 15.0).as_deref(), Some("button"));
    assert_eq!(hit_keys_at(&rig, 49.99, 34.99).as_deref(), Some("button"));
    assert_eq!(hit_keys_at(&rig, 50.0, 20.0), None);
    // The clip is absolute and cuts the region: only x 40..45 survives.
    rig.writer
        .set_group_clip(group, Some(rect(40.0, 0.0, 5.0, 80.0)))
        .unwrap();
    assert!(rig.writer.publish());
    assert_eq!(hit_keys_at(&rig, 35.0, 20.0), None);
    assert_eq!(hit_keys_at(&rig, 41.0, 20.0).as_deref(), Some("button"));
    assert_eq!(hit_keys_at(&rig, 45.0, 20.0), None);
    let regions = rig.bridge.hit_regions().unwrap();
    assert_eq!(regions.regions().len(), 2);
    // A clip that leaves nothing of a rectangle drops it.
    rig.writer
        .set_group_clip(group, Some(rect(0.0, 0.0, 5.0, 5.0)))
        .unwrap();
    assert!(rig.writer.publish());
    assert_eq!(rig.bridge.hit_regions().unwrap().regions().len(), 1);
    assert_eq!(hit_keys_at(&rig, 65.0, 65.0).as_deref(), Some("plain"));
}

#[test]
fn hidden_groups_publish_no_regions_and_come_back_with_them() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.writer
        .set_hit(
            "button",
            Some(vec![rect(0.0, 0.0, 10.0, 10.0)]),
            Some(group),
        )
        .unwrap();
    assert!(rig.writer.publish());
    assert!(rig.bridge.hit_regions().unwrap().contains_key("button"));
    rig.writer.set_group_visible(group, false).unwrap();
    assert!(rig.writer.publish());
    assert!(!rig.bridge.hit_regions().unwrap().contains_key("button"));
    // Hidden regions still count against the caps, and the key stays the group's.
    assert_eq!(
        rig.writer
            .set_hit("button", Some(vec![rect(0.0, 0.0, 10.0, 10.0)]), None),
        Err(HitError::GroupMismatch)
    );
    rig.writer.set_group_visible(group, true).unwrap();
    assert!(rig.writer.publish());
    assert!(rig.bridge.hit_regions().unwrap().contains_key("button"));
}

#[test]
fn regions_are_ordered_by_group_then_by_first_set_and_the_topmost_wins() {
    let mut rig = Rig::new();
    let low = rig.writer.create_group().unwrap();
    let high = rig.writer.create_group().unwrap();
    let all = rect(0.0, 0.0, 50.0, 50.0);
    // Set in an order that is not the final order: base, high, low, base again, low second key.
    rig.writer.set_hit("base_a", Some(vec![all]), None).unwrap();
    rig.writer
        .set_hit("high_a", Some(vec![all]), Some(high))
        .unwrap();
    rig.writer
        .set_hit("low_a", Some(vec![all]), Some(low))
        .unwrap();
    rig.writer.set_hit("base_b", Some(vec![all]), None).unwrap();
    rig.writer
        .set_hit("low_b", Some(vec![all]), Some(low))
        .unwrap();
    // Replacing a key keeps its place.
    rig.writer.set_hit("base_a", Some(vec![all]), None).unwrap();
    assert!(rig.writer.publish());
    let keys = |rig: &Rig| -> Vec<String> {
        rig.bridge
            .hit_regions()
            .unwrap()
            .regions()
            .iter()
            .map(|region| region.key().to_owned())
            .collect()
    };
    assert_eq!(keys(&rig), ["base_a", "base_b", "low_a", "low_b", "high_a"]);
    assert_eq!(hit_keys_at(&rig, 5.0, 5.0).as_deref(), Some("high_a"));
    rig.writer.raise_group(low).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(keys(&rig), ["base_a", "base_b", "high_a", "low_a", "low_b"]);
    assert_eq!(hit_keys_at(&rig, 5.0, 5.0).as_deref(), Some("low_b"));
    // A removed key that is set again goes on top of its group.
    rig.writer.set_hit("low_a", None, None).unwrap();
    rig.writer
        .set_hit("low_a", Some(vec![all]), Some(low))
        .unwrap();
    assert!(rig.writer.publish());
    assert_eq!(keys(&rig), ["base_a", "base_b", "high_a", "low_b", "low_a"]);
}

#[test]
fn a_key_keeps_the_group_it_was_first_set_in() {
    let mut rig = Rig::new();
    let a = rig.writer.create_group().unwrap();
    let b = rig.writer.create_group().unwrap();
    let all = rect(0.0, 0.0, 10.0, 10.0);
    rig.writer.set_hit("key", Some(vec![all]), Some(a)).unwrap();
    assert_eq!(
        rig.writer.set_hit("key", Some(vec![all]), Some(b)),
        Err(HitError::GroupMismatch)
    );
    assert_eq!(
        rig.writer.set_hit("key", Some(vec![all]), None),
        Err(HitError::GroupMismatch)
    );
    rig.writer.set_hit("plain", Some(vec![all]), None).unwrap();
    assert_eq!(
        rig.writer.set_hit("plain", Some(vec![all]), Some(a)),
        Err(HitError::GroupMismatch)
    );
    // Removing needs no group; a named group must be the key's own.
    assert_eq!(
        rig.writer.set_hit("key", None, Some(b)),
        Err(HitError::GroupMismatch)
    );
    rig.writer.set_hit("key", None, None).unwrap();
    // Gone: it can now be set in another group.
    rig.writer.set_hit("key", Some(vec![all]), Some(b)).unwrap();
    // A stale group is refused by name.
    rig.writer.destroy_group(a).unwrap();
    assert!(matches!(
        rig.writer.set_hit("other", Some(vec![all]), Some(a)),
        Err(HitError::Group(GroupError::Stale(_)))
    ));
    // Nothing of the refusals reached the published regions.
    assert!(rig.writer.publish());
    let regions = rig.bridge.hit_regions().unwrap();
    assert_eq!(regions.regions().len(), 2);
}

#[test]
fn the_caps_count_rectangles_as_set_across_groups_and_before_clipping() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.writer
        .set_group_clip(group, Some(rect(0.0, 0.0, 1.0, 1.0)))
        .unwrap();
    let one = rect(500.0, 500.0, 1.0, 1.0);
    for index in 0..crate::HIT_RECTS_PER_SCENE / crate::HIT_RECTS_PER_KEY {
        let owner = if index % 2 == 0 { Some(group) } else { None };
        rig.writer
            .set_hit(
                &format!("key_{index:03}"),
                Some(vec![one; crate::HIT_RECTS_PER_KEY]),
                owner,
            )
            .unwrap();
    }
    // Every one is clipped away, but all count.
    assert!(matches!(
        rig.writer.set_hit("extra", Some(vec![one]), Some(group)),
        Err(HitError::SceneFull { .. })
    ));
    assert_eq!(
        rig.writer
            .set_hit("key_000", Some(vec![one; 17]), Some(group)),
        Err(HitError::BadRectCount { count: 17 })
    );
    rig.writer.set_hit("key_000", None, None).unwrap();
    rig.writer
        .set_hit("extra", Some(vec![one]), Some(group))
        .unwrap();
}

#[test]
fn a_hit_key_must_match_the_pattern_and_a_rectangle_must_have_an_extent() {
    let mut rig = Rig::new();
    let all = rect(0.0, 0.0, 10.0, 10.0);
    for bad in ["", "Bad", "a b", &"k".repeat(49)] {
        assert_eq!(
            rig.writer.set_hit(bad, Some(vec![all]), None),
            Err(HitError::BadKey),
            "{bad:?}"
        );
    }
    assert_eq!(
        rig.writer
            .set_hit("ok", Some(vec![rect(0.0, 0.0, 0.001, 1.0)]), None),
        Err(HitError::Empty)
    );
    assert_eq!(
        rig.writer.set_hit("ok", Some(Vec::new()), None),
        Err(HitError::BadRectCount { count: 0 })
    );
    assert!(matches!(
        rig.writer
            .set_hit("ok", Some(vec![rect(0.0, 0.0, -1.0, 1.0)]), None),
        Err(HitError::Group(GroupError::BadSize { field: "width", .. }))
    ));
    assert!(!rig.writer.publish(), "nothing changed");
}

#[test]
fn a_hit_tag_is_published_with_the_keys_regions_and_goes_with_the_key() {
    let mut rig = Rig::new();
    let all = rect(0.0, 0.0, 10.0, 10.0);
    let tag_at = |rig: &Rig, x: f64, y: f64| {
        rig.bridge
            .hit_regions()
            .expect("published regions")
            .tag_at(position(x, y))
            .map(str::to_owned)
    };
    rig.writer.set_hit("row", Some(vec![all]), None).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(
        tag_at(&rig, 5.0, 5.0),
        None,
        "a key has no tag until it is given one"
    );
    rig.writer.set_hit_tag("row", Some("g1")).unwrap();
    assert!(rig.writer.publish(), "a new tag is a change to publish");
    assert_eq!(tag_at(&rig, 5.0, 5.0).as_deref(), Some("g1"));
    assert_eq!(hit_keys_at(&rig, 5.0, 5.0).as_deref(), Some("row"));
    // The same tag again changes nothing; another tag does, and the key and its rectangles are as they were.
    rig.writer.set_hit_tag("row", Some("g1")).unwrap();
    assert!(!rig.writer.publish(), "the same tag is no change");
    rig.writer.set_hit_tag("row", Some("g2")).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(tag_at(&rig, 5.0, 5.0).as_deref(), Some("g2"));
    // The topmost region's tag is the one found, and an untagged key over it has none.
    rig.writer.set_hit("top", Some(vec![all]), None).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(hit_keys_at(&rig, 5.0, 5.0).as_deref(), Some("top"));
    assert_eq!(tag_at(&rig, 5.0, 5.0), None);
    // Taking the tag away, or the key, takes it from the regions; a key set again starts untagged.
    rig.writer.set_hit_tag("row", None).unwrap();
    rig.writer.set_hit("top", None, None).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(tag_at(&rig, 5.0, 5.0), None);
    rig.writer.set_hit_tag("row", Some("g3")).unwrap();
    rig.writer.set_hit("row", None, None).unwrap();
    rig.writer.set_hit("row", Some(vec![all]), None).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(
        tag_at(&rig, 5.0, 5.0),
        None,
        "a removed key's tag does not come back"
    );
}

#[test]
fn a_hit_tag_must_match_the_pattern_and_belong_to_a_key_that_has_regions() {
    let mut rig = Rig::new();
    rig.writer
        .set_hit("row", Some(vec![rect(0.0, 0.0, 10.0, 10.0)]), None)
        .unwrap();
    assert!(rig.writer.publish());
    for bad in ["", "a b", "caf\u{e9}", &"t".repeat(129)] {
        assert_eq!(
            rig.writer.set_hit_tag("row", Some(bad)),
            Err(HitError::BadTag),
            "{bad:?}"
        );
    }
    // A tag may name a thing by its id: capitals, punctuation and up to 128 characters are fine.
    rig.writer
        .set_hit_tag("row", Some(&format!("go:pop:Fada#1:{}:0", "7".repeat(100))))
        .unwrap();
    assert!(rig.writer.publish());
    assert_eq!(
        rig.writer.set_hit_tag("nothing", Some("g1")),
        Err(HitError::UnknownKey)
    );
    assert!(!rig.writer.publish(), "nothing changed");
}

#[test]
fn destroying_a_group_takes_its_keys_tags_with_it() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.writer
        .set_hit("row", Some(vec![rect(0.0, 0.0, 10.0, 10.0)]), Some(group))
        .unwrap();
    rig.writer.set_hit_tag("row", Some("g1")).unwrap();
    rig.writer.destroy_group(group).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(
        rig.writer.set_hit_tag("row", Some("g2")),
        Err(HitError::UnknownKey),
        "the key is gone with its group"
    );
    // A new key of the same name does not inherit the old tag.
    rig.writer
        .set_hit("row", Some(vec![rect(0.0, 0.0, 10.0, 10.0)]), None)
        .unwrap();
    assert!(rig.writer.publish());
    assert_eq!(
        rig.bridge
            .hit_regions()
            .expect("published regions")
            .tag_at(position(5.0, 5.0)),
        None
    );
}
