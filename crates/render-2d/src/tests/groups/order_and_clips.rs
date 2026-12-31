//! Group tokens/limits, top-layer caps, painter ordering, visibility, offsets, and clip tests.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// Tokens, limits
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn group_tokens_round_trip_and_are_refused_by_kind() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    let quad = rig.quad(None, 0);
    assert_eq!(GroupKey::from_token(&group.to_string()).unwrap(), group);
    assert_eq!(group.token().kind, TokenKind::Group);
    assert_eq!(
        GroupKey::from_token(&quad.to_string()),
        Err(HandleError::WrongKind {
            expected: TokenKind::Group,
            found: TokenKind::Quad
        })
    );
    assert_eq!(
        QuadKey::from_token(&group.to_string()),
        Err(HandleError::WrongKind {
            expected: TokenKind::Quad,
            found: TokenKind::Group
        })
    );
    assert!(GroupKey::from_token("ck1:group:zz").is_err());
}

#[test]
fn max_groups_is_validated_and_refuses_the_group_beyond_it_naming_the_limit() {
    assert_eq!(SceneLimits::default().max_groups, 4_096);
    for good in [1, 4_096, 65_536] {
        assert!(
            SceneLimits {
                max_groups: good,
                ..SceneLimits::DEFAULT
            }
            .validate()
            .is_ok(),
            "{good}"
        );
    }
    for bad in [0, 65_537] {
        let error = SceneLimits {
            max_groups: bad,
            ..SceneLimits::DEFAULT
        }
        .validate()
        .unwrap_err();
        assert_eq!(
            error,
            SceneLimitsError {
                field: "max_groups",
                value: u64::from(bad),
                min: 1,
                max: 65_536
            }
        );
    }
    let mut rig = Rig::with(SceneLimits {
        max_groups: 2,
        ..SceneLimits::DEFAULT
    });
    let first = rig.writer.create_group().unwrap();
    rig.writer.create_group().unwrap();
    let refused = rig.writer.create_group().unwrap_err();
    assert_eq!(refused, GroupError::Full { capacity: 2 });
    assert!(refused.to_string().contains("max_groups"), "{refused}");
    assert_eq!(rig.writer.group_count(), 2);
    // A destroyed group frees its place.
    rig.writer.destroy_group(first).unwrap();
    rig.writer.create_group().unwrap();
}

#[test]
fn max_quads_counts_the_quads_of_every_group() {
    let mut rig = Rig::with(SceneLimits {
        max_quads: 3,
        ..SceneLimits::DEFAULT
    });
    let a = rig.writer.create_group().unwrap();
    let b = rig.writer.create_group().unwrap();
    rig.quad(None, 0);
    rig.quad(Some(a), 1);
    rig.quad(Some(b), 2);
    let refused = rig
        .writer
        .create_quad_in(Some(a), rig.texture.clone(), 0.0, 0.0, 1.0, 1.0)
        .unwrap_err();
    assert_eq!(refused, QuadError::Full { capacity: 3 });
    assert_eq!(rig.writer.quad_count(), 3);
}

#[test]
fn top_layer_quad_over_scene_hit_region_leaves_hit_region_unchanged() {
    let mut rig = Rig::new();
    rig.writer
        .set_hit(
            "panel",
            Some(vec![PointRect::new(1.0, 2.0, 3.0, 4.0)]),
            None,
        )
        .unwrap();
    rig.frame();
    let before = rig.bridge.hit_regions().expect("scene hit region");
    let mut top = rig.bridge.take_top_writer().expect("top writer");
    top.create_quad_in(None, rig.texture.clone(), 1.0, 2.0, 3.0, 4.0)
        .expect("a top quad over the region");
    assert!(top.publish());
    let after = rig.bridge.hit_regions().expect("scene hit region remains");
    assert!(Arc::ptr_eq(&before, &after));
    assert_eq!(
        after.key_at(PointerPosition { x: 512, y: 768 }),
        Some("panel")
    );
}

#[test]
fn top_layer_has_its_own_fixed_quad_and_group_limits() {
    let bridge = SceneBridge::new(Filter::Nearest);
    let mut top = bridge.take_top_writer().expect("top writer");
    let service = service();
    let image = texture(&service);
    for _ in 0..1_024 {
        top.create_quad(image.clone(), 0.0, 0.0, 1.0, 1.0)
            .expect("within top quad limit");
    }
    assert_eq!(top.quad_count(), 1_024);
    assert_eq!(
        top.create_quad(image, 0.0, 0.0, 1.0, 1.0).unwrap_err(),
        QuadError::Full { capacity: 1_024 }
    );

    for _ in 0..16 {
        top.create_group().expect("within top group limit");
    }
    assert_eq!(top.group_count(), 16);
    assert_eq!(
        top.create_group().unwrap_err(),
        GroupError::Full { capacity: 16 }
    );
}

// ---------------------------------------------------------------------------------------------------------------------
// Painter order
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_quad_without_a_group_is_below_every_group_and_a_new_group_goes_on_top() {
    let mut rig = Rig::new();
    let base_first = rig.quad(None, 0);
    let first = rig.writer.create_group().unwrap();
    rig.quad(Some(first), 1);
    // Created later, but in the base group: still below every group.
    rig.quad(None, 2);
    let second = rig.writer.create_group().unwrap();
    rig.quad(Some(second), 3);
    rig.quad(Some(first), 4);
    assert_eq!(rig.order(), [0, 2, 1, 4, 3]);
    // The base quads keep their own creation order after the others change.
    rig.writer.destroy_quad(base_first).unwrap();
    assert_eq!(rig.order(), [2, 1, 4, 3]);
}

#[test]
fn raise_lower_and_raise_groups_give_literal_painter_orders() {
    let mut rig = Rig::new();
    rig.quad(None, 0);
    let groups: Vec<GroupKey> = (1..=3)
        .map(|id| {
            let group = rig.writer.create_group().unwrap();
            rig.quad(Some(group), id);
            group
        })
        .collect();
    let (g1, g2, g3) = (groups[0], groups[1], groups[2]);
    assert_eq!(rig.order(), [0, 1, 2, 3]);
    rig.writer.raise_group(g1).unwrap();
    assert_eq!(rig.order(), [0, 2, 3, 1]);
    rig.writer.lower_group(g1).unwrap();
    assert_eq!(rig.order(), [0, 1, 2, 3]);
    rig.writer.lower_group(g3).unwrap();
    assert_eq!(rig.order(), [0, 3, 1, 2]);
    // One edit: g3 and g1 go on top in that order, g1 topmost.
    rig.writer.raise_groups(&[g3, g1]).unwrap();
    assert_eq!(rig.order(), [0, 2, 3, 1]);
    // Raising the topmost group again changes nothing.
    rig.writer.raise_group(g1).unwrap();
    assert_eq!(rig.order(), [0, 2, 3, 1]);
    rig.writer.raise_groups(&[g1, g2]).unwrap();
    assert_eq!(rig.order(), [0, 3, 1, 2]);
}

#[test]
fn raise_groups_refuses_a_repeat_an_empty_list_and_a_stale_key_and_changes_nothing() {
    let mut rig = Rig::new();
    let a = rig.writer.create_group().unwrap();
    let b = rig.writer.create_group().unwrap();
    let dead = rig.writer.create_group().unwrap();
    rig.quad(Some(a), 0);
    rig.quad(Some(b), 1);
    rig.writer.destroy_group(dead).unwrap();
    assert_eq!(rig.order(), [0, 1]);
    assert_eq!(
        rig.writer.raise_groups(&[a, b, a]),
        Err(GroupError::BadList {
            reason: "names a group twice"
        })
    );
    assert_eq!(
        rig.writer.raise_groups(&[]),
        Err(GroupError::BadList { reason: "is empty" })
    );
    assert_eq!(
        rig.writer.raise_groups(&[a, dead]),
        Err(GroupError::Stale(dead))
    );
    // The scene did not change: nothing to publish, and the order is the same.
    assert!(!rig.writer.publish());
    rig.writer.raise_groups(&[b, a]).unwrap();
    assert_eq!(rig.order(), [1, 0]);
}

#[test]
fn a_hidden_group_is_absent_from_the_frame_and_returns_in_its_place() {
    let mut rig = Rig::new();
    let a = rig.writer.create_group().unwrap();
    let b = rig.writer.create_group().unwrap();
    rig.quad(Some(a), 0);
    rig.quad(Some(b), 1);
    rig.quad(Some(a), 2);
    assert_eq!(rig.order(), [0, 2, 1]);
    rig.writer.set_group_visible(a, false).unwrap();
    assert_eq!(rig.order(), [1]);
    // It keeps its order, offset and clip while hidden.
    rig.writer.set_group_offset(a, 5.0, 6.0).unwrap();
    rig.writer
        .set_group_clip(a, Some(rect(1.0, 2.0, 3.0, 4.0)))
        .unwrap();
    rig.writer.set_group_visible(a, true).unwrap();
    let frame = rig.frame();
    assert_eq!(frame.iter().map(identity).collect::<Vec<_>>(), [0, 2, 1]);
    assert_eq!((frame[0].x, frame[0].y), (5.0, 6.0));
    assert_eq!(frame[0].clip, Some(rect(1.0, 2.0, 3.0, 4.0)));
    assert_eq!(frame[2].clip, None);
}

// ---------------------------------------------------------------------------------------------------------------------
// Offset and clip
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn an_offset_translates_every_quad_of_the_group_and_only_that_group() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.quad_at(None, 0, 1.0, 2.0);
    rig.quad_at(Some(group), 1, 10.0, 20.0);
    rig.quad_at(Some(group), 2, -3.0, 0.5);
    rig.writer.set_group_offset(group, 100.0, -50.0).unwrap();
    let frame = rig.frame();
    assert_eq!(
        frame.iter().map(|q| (q.x, q.y)).collect::<Vec<_>>(),
        [(1.0, 2.0), (110.0, -30.0), (97.0, -49.5)]
    );
    // The quads' own positions are unchanged by the offset: a move is relative to the group.
    rig.writer.set_group_offset(group, 0.0, 0.0).unwrap();
    assert_eq!(rig.frame()[1].x.to_bits(), 10.0_f64.to_bits());
}

#[test]
fn an_offset_that_is_not_whole_finite_and_inside_the_domain_is_refused_and_changes_nothing() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.quad(Some(group), 0);
    rig.writer.set_group_offset(group, 4.0, 5.0).unwrap();
    let _ = rig.frame();
    assert_eq!(
        rig.writer.set_group_offset(group, 1.5, 0.0),
        Err(GroupError::NotIntegral { field: "x" })
    );
    assert_eq!(
        rig.writer.set_group_offset(group, 0.0, 0.25),
        Err(GroupError::NotIntegral { field: "y" })
    );
    assert_eq!(
        rig.writer.set_group_offset(group, f64::NAN, 0.0),
        Err(GroupError::NotFinite { field: "x" })
    );
    assert_eq!(
        rig.writer.set_group_offset(group, 0.0, f64::INFINITY),
        Err(GroupError::NotFinite { field: "y" })
    );
    // The domain: ±8,388,607 is accepted, one more point is refused.
    assert!(
        rig.writer
            .set_group_offset(group, POINT_DOMAIN, -POINT_DOMAIN)
            .is_ok()
    );
    assert_eq!(
        rig.writer.set_group_offset(group, POINT_DOMAIN + 1.0, 0.0),
        Err(GroupError::OutsideDomain {
            field: "x",
            value: POINT_DOMAIN + 1.0
        })
    );
    assert_eq!(
        rig.writer.set_group_offset(group, 0.0, -POINT_DOMAIN - 1.0),
        Err(GroupError::OutsideDomain {
            field: "y",
            value: -POINT_DOMAIN - 1.0
        })
    );
    assert_eq!(POINT_DOMAIN.to_bits(), 8_388_607.0_f64.to_bits());
    let frame = rig.frame();
    assert_eq!((frame[0].x, frame[0].y), (POINT_DOMAIN, -POINT_DOMAIN));
}

#[test]
fn the_clip_is_absolute_and_the_offset_does_not_move_it() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.quad(Some(group), 0);
    let clip = rect(10.0, 20.0, 30.0, 40.0);
    rig.writer.set_group_clip(group, Some(clip)).unwrap();
    rig.writer.set_group_offset(group, 7.0, 9.0).unwrap();
    assert_eq!(rig.frame()[0].clip, Some(clip));
    rig.writer.set_group_clip(group, None).unwrap();
    assert_eq!(rig.frame()[0].clip, None);
}

#[test]
fn a_clip_is_validated_before_it_is_stored() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.quad(Some(group), 0);
    let good = rect(1.0, 2.0, 3.0, 4.0);
    rig.writer.set_group_clip(group, Some(good)).unwrap();
    let _ = rig.frame();
    let edge = POINT_DOMAIN;
    for (bad, expected) in [
        (
            rect(f64::NAN, 0.0, 1.0, 1.0),
            GroupError::NotFinite { field: "x" },
        ),
        (
            rect(0.0, f64::INFINITY, 1.0, 1.0),
            GroupError::NotFinite { field: "y" },
        ),
        (
            rect(0.0, 0.0, f64::NAN, 1.0),
            GroupError::NotFinite { field: "width" },
        ),
        (
            rect(0.0, 0.0, 0.0, 1.0),
            GroupError::BadSize {
                field: "width",
                value: 0.0,
            },
        ),
        (
            rect(0.0, 0.0, 1.0, -2.0),
            GroupError::BadSize {
                field: "height",
                value: -2.0,
            },
        ),
        (
            rect(-edge - 1.0, 0.0, 1.0, 1.0),
            GroupError::OutsideDomain {
                field: "left",
                value: -edge - 1.0,
            },
        ),
        (
            rect(edge, 0.0, 1.0, 1.0),
            GroupError::OutsideDomain {
                field: "right",
                value: edge + 1.0,
            },
        ),
        (
            rect(0.0, edge, 1.0, 1.0),
            GroupError::OutsideDomain {
                field: "bottom",
                value: edge + 1.0,
            },
        ),
    ] {
        assert_eq!(
            rig.writer.set_group_clip(group, Some(bad)),
            Err(expected),
            "{bad:?}"
        );
    }
    // The right edge exactly at the domain's edge is accepted.
    rig.writer
        .set_group_clip(group, Some(rect(edge - 10.0, 0.0, 10.0, 1.0)))
        .unwrap();
    // The refusals changed nothing: the accepted clip is the only change since the last frame.
    assert_eq!(rig.frame()[0].clip, Some(rect(edge - 10.0, 0.0, 10.0, 1.0)));
}

fn placed_quad(
    texture: &TextureRef<ResourceState>,
    quad: (f64, f64, f64, f64),
    clip: Option<PointRect>,
    scale: u32,
) -> Option<crate::scene::Placement> {
    FrameQuad {
        texture: texture.clone(),
        x: quad.0,
        y: quad.1,
        width: quad.2,
        height: quad.3,
        clip,
        tint: crate::Tint::WHITE,
    }
    .placement(&metrics(scale))
}

fn destination(placement: &crate::scene::Placement) -> (i32, i32, i32, i32) {
    let d = placement.destination;
    (d.left, d.top, d.right, d.bottom)
}

fn source(placement: &crate::scene::Placement) -> (f32, f32, f32, f32) {
    let s = placement.source;
    (s.left, s.top, s.right, s.bottom)
}

#[test]
fn placement_against_a_clip_at_exact_pixel_edges_at_scale_one_and_two() {
    let service = service();
    let texture = texture(&service);
    let quad = (10.0, 10.0, 20.0, 20.0);
    let clip = rect(15.0, 12.0, 10.0, 30.0);
    // Scale 1: the visible part is x 15..25, y 12..30 (the quad ends at 30).
    let one = placed_quad(&texture, quad, Some(clip), 1).unwrap();
    assert_eq!(destination(&one), (15, 12, 25, 30));
    assert_eq!(source(&one), (0.25, 0.1, 0.75, 1.0));
    // Scale 2: every edge doubles, and the trimmed fractions are the same.
    let two = placed_quad(&texture, quad, Some(clip), 2).unwrap();
    assert_eq!(destination(&two), (30, 24, 50, 60));
    assert_eq!(source(&two), (0.25, 0.1, 0.75, 1.0));
    // No clip: the whole quad.
    let whole = placed_quad(&texture, quad, None, 1).unwrap();
    assert_eq!(destination(&whole), (10, 10, 30, 30));
    assert_eq!(source(&whole), (0.0, 0.0, 1.0, 1.0));
}

#[test]
fn a_clip_edge_is_rounded_by_the_rule_quads_use() {
    let service = service();
    let texture = texture(&service);
    let quad = (0.0, 0.0, 40.0, 40.0);
    // At scale 1 a half rounds away from zero: 10.5 -> 11 and 20.5 -> 21.
    let one = placed_quad(&texture, quad, Some(rect(10.5, 10.5, 10.0, 10.0)), 1).unwrap();
    assert_eq!(destination(&one), (11, 11, 21, 21));
    // At scale 2 the same clip is 21..41 (10.5 * 2 and 20.5 * 2 are whole).
    let two = placed_quad(&texture, quad, Some(rect(10.5, 10.5, 10.0, 10.0)), 2).unwrap();
    assert_eq!(destination(&two), (21, 21, 41, 41));
}

#[test]
fn a_clip_trims_the_source_exactly_as_the_window_edge_does() {
    let service = service();
    let texture = texture(&service);
    // The quad sticks out of the window on the left by 5 of 20 points: the window trims a quarter.
    let quad = (-5.0, 10.0, 20.0, 20.0);
    let by_window = placed_quad(&texture, quad, None, 1).unwrap();
    // The same cut made by a clip at x = 0 gives the same destination and the same source.
    let by_clip = placed_quad(
        &texture,
        (quad.0, quad.1, quad.2, quad.3),
        Some(rect(0.0, 0.0, 50.0, 80.0)),
        1,
    )
    .unwrap();
    assert_eq!(destination(&by_window), destination(&by_clip));
    assert_eq!(source(&by_window), source(&by_clip));
    assert_eq!(source(&by_window).0.to_bits(), 0.25_f32.to_bits());
    // Cut on the other side too: the quad is trimmed, not squashed (the span of the source matches the span of the destination).
    let both = placed_quad(
        &texture,
        (0.0, 0.0, 40.0, 40.0),
        Some(rect(10.0, 10.0, 20.0, 20.0)),
        1,
    )
    .unwrap();
    assert_eq!(destination(&both), (10, 10, 30, 30));
    assert_eq!(source(&both), (0.25, 0.25, 0.75, 0.75));
}

#[test]
fn a_quad_wholly_outside_its_clip_or_with_an_empty_overlap_is_not_placed() {
    let service = service();
    let texture = texture(&service);
    let quad = (10.0, 10.0, 20.0, 20.0);
    assert!(placed_quad(&texture, quad, Some(rect(50.0, 50.0, 5.0, 5.0)), 1).is_none());
    // Touching edges is no overlap.
    assert!(placed_quad(&texture, quad, Some(rect(30.0, 10.0, 10.0, 20.0)), 1).is_none());
    assert!(placed_quad(&texture, quad, Some(rect(0.0, 0.0, 10.0, 80.0)), 1).is_none());
    // A clip that rounds to no pixels at the window's scale clips everything.
    assert!(placed_quad(&texture, quad, Some(rect(15.0, 15.0, 0.25, 10.0)), 1).is_none());
    // The window still clips when the clip is larger than the window.
    let big = placed_quad(
        &texture,
        (90.0, 70.0, 20.0, 20.0),
        Some(rect(-1000.0, -1000.0, 5000.0, 5000.0)),
        1,
    )
    .unwrap();
    assert_eq!(destination(&big), (90, 70, 100, 80));
}
