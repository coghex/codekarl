//! Domain-edge hit translation, far-quad placement, and readback scene placement tests.

use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// The point domain
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_hit_edge_translated_to_the_domains_edge_is_accepted_and_one_point_further_is_refused() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    let edge = POINT_DOMAIN;
    rig.writer.set_group_offset(group, 100.0, 0.0).unwrap();
    // As set: a rectangle whose right edge is the domain's edge. Translated by 100 it would leave it, so the key is refused.
    assert!(matches!(
        rig.writer.set_hit(
            "far",
            Some(vec![rect(edge - 10.0, 0.0, 10.0, 1.0)]),
            Some(group)
        ),
        Err(HitError::Group(GroupError::OutsideDomain {
            field: "left",
            ..
        }))
    ));
    // Translated by 100 the right edge is exactly the domain's edge: accepted.
    rig.writer
        .set_hit(
            "far",
            Some(vec![rect(edge - 110.0, 0.0, 10.0, 1.0)]),
            Some(group),
        )
        .unwrap();
    // One point further: refused.
    assert!(matches!(
        rig.writer.set_hit(
            "farther",
            Some(vec![rect(edge - 109.0, 0.0, 10.0, 1.0)]),
            Some(group)
        ),
        Err(HitError::Group(GroupError::OutsideDomain {
            field: "right",
            ..
        }))
    ));
    // As set, outside the domain, with no offset at all: refused.
    assert!(matches!(
        rig.writer
            .set_hit("huge", Some(vec![rect(-edge - 1.0, 0.0, 1.0, 1.0)]), None),
        Err(HitError::Group(GroupError::OutsideDomain {
            field: "left",
            ..
        }))
    ));
    // The accepted key publishes exact edges.
    assert!(rig.writer.publish());
    let regions = rig.bridge.hit_regions().unwrap();
    assert_eq!(regions.regions().len(), 1);
    assert!(regions.key_contains("far", position(edge - 0.01, 0.5)));
    assert!(!regions.key_contains("far", position(edge - 100.0 - 10.5, 0.5)));
}

#[test]
fn an_offset_that_would_push_a_hit_rectangle_out_of_the_domain_is_refused_and_everything_stays() {
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.writer
        .set_hit("pin", Some(vec![rect(0.0, 0.0, 10.0, 10.0)]), Some(group))
        .unwrap();
    rig.writer.set_group_offset(group, 50.0, 60.0).unwrap();
    assert!(rig.writer.publish());
    let before = rig.bridge.hit_regions().unwrap();
    let error = rig
        .writer
        .set_group_offset(group, POINT_DOMAIN, 0.0)
        .unwrap_err();
    assert_eq!(
        error,
        GroupError::HitOutsideDomain {
            key: "pin".to_owned(),
            edge: "right"
        }
    );
    assert!(error.to_string().contains("pin"), "{error}");
    // The old offset and regions stay: nothing to publish, and a publish after a change shows the old offset.
    assert!(!rig.writer.publish());
    rig.writer.set_group_visible(group, true).unwrap();
    assert!(rig.writer.publish());
    assert_eq!(*rig.bridge.hit_regions().unwrap(), *before);
    // Without the hit key the same offset is fine (the quads' own positions are unrestricted).
    rig.writer.set_hit("pin", None, None).unwrap();
    rig.writer
        .set_group_offset(group, POINT_DOMAIN, 0.0)
        .unwrap();
    // The offset at the negative boundary with a key whose left edge lands exactly on it.
    rig.writer
        .set_group_offset(group, -POINT_DOMAIN, 0.0)
        .unwrap();
    rig.writer
        .set_hit("edge", Some(vec![rect(0.0, 0.0, 10.0, 10.0)]), Some(group))
        .unwrap();
    assert!(rig.writer.publish());
    assert!(
        rig.bridge
            .hit_regions()
            .unwrap()
            .key_contains("edge", position(-POINT_DOMAIN + 5.0, 5.0))
    );
    assert_eq!(
        rig.writer.set_group_offset(group, -POINT_DOMAIN - 1.0, 0.0),
        Err(GroupError::OutsideDomain {
            field: "x",
            value: -POINT_DOMAIN - 1.0
        })
    );
}

#[test]
fn a_far_quad_is_accepted_and_simply_not_placed() {
    let service = service();
    let texture = texture(&service);
    let mut rig = Rig::new();
    let group = rig.writer.create_group().unwrap();
    rig.quad_at(Some(group), 0, 1e300, -1e300);
    rig.writer
        .set_group_offset(group, POINT_DOMAIN, POINT_DOMAIN)
        .unwrap();
    let frame = rig.frame();
    assert!(frame[0].x.is_finite() && frame[0].y.is_finite());
    assert!(frame[0].place(&metrics(1)).is_none());
    drop(texture);
}

// ---------------------------------------------------------------------------------------------------------------------
// The scenes the backends read back (shared with `tests/*_group_readback.rs`)
// ---------------------------------------------------------------------------------------------------------------------

/// The five frames the backends draw place to exactly these instances, and the CPU reference of each means what it should (which
/// group is on top, what a hidden group draws, where an offset moves a quad, where a clip cuts and how the texels are trimmed).
/// This is the windowless half of the readback: the backend targets draw the very same instances and must equal the reference.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the five frames' literal instances sit beside the checks that name them"
)]
fn the_readback_scenes_place_to_literal_instances_and_mean_what_they_say() {
    use super::super::group_readback::{Instance, Meaning, check, reference, scenes};
    let scenes = scenes();
    check(&scenes, &mut |pictures, size, instances| {
        reference(pictures, size, instances)
    });
    let instance = |image, destination, source| Instance {
        image,
        destination,
        source,
        tint: [255; 4],
    };
    let frames: Vec<(Meaning, &[Instance])> = scenes
        .frames
        .iter()
        .map(|frame| (frame.meaning, frame.instances.as_slice()))
        .collect();
    let whole = [0.0, 0.0, 1.0, 1.0];
    assert_eq!(
        frames[0],
        (
            Meaning::GreenOnTop,
            &[
                instance(0, [0, 0, 40, 40], whole),
                instance(1, [20, 20, 60, 60], whole)
            ][..]
        )
    );
    assert_eq!(
        frames[1],
        (
            Meaning::RedOnTop,
            &[
                instance(1, [20, 20, 60, 60], whole),
                instance(0, [0, 0, 40, 40], whole)
            ][..]
        )
    );
    assert_eq!(
        frames[2],
        (
            Meaning::GreenHidden,
            &[instance(0, [0, 0, 40, 40], whole)][..]
        )
    );
    assert_eq!(
        frames[3],
        (
            Meaning::RedMoved,
            &[instance(0, [12, 8, 52, 48], whole)][..]
        )
    );
    // The content strip is cut at the clip: its destination is the clip's pixels and its source the two middle texels of four; the
    // chrome bar is above it.
    assert_eq!(
        frames[4],
        (
            Meaning::ChromeAndContent,
            &[
                instance(2, [24, 20, 56, 36], [0.25, 0.0, 0.75, 1.0]),
                instance(0, [0, 4, 80, 16], whole)
            ][..]
        )
    );
    // The list's rows group, scrolled two whole rows (5 rows of 10 points, rows 3 to 7, exactly filling the view at pixels 10..110)
    // and then half a row (rows 1 to 6: row 1 trimmed to its lower half at the top edge, row 6 to its upper half at the bottom edge).
    // The rows do not overlap, so the group's painter order (creation order: after a scroll, the rows that entered the view were
    // created last) does not matter; the instances are compared by position.
    let mut by_position: Vec<(Meaning, Vec<Instance>)> = frames[5..]
        .iter()
        .map(|(meaning, instances)| {
            let mut sorted = instances.to_vec();
            sorted.sort_by_key(|instance| instance.destination);
            (*meaning, sorted)
        })
        .collect();
    let frames: Vec<(Meaning, &[Instance])> = frames[..5]
        .iter()
        .copied()
        .chain(
            by_position
                .iter_mut()
                .map(|(meaning, instances)| (*meaning, &instances[..])),
        )
        .collect();
    assert_eq!(
        frames[5],
        (
            Meaning::ListScrolledTwoRows,
            &[
                instance(3, [10, 10, 90, 30], whole),
                instance(3, [10, 30, 90, 50], whole),
                instance(3, [10, 50, 90, 70], whole),
                instance(3, [10, 70, 90, 90], whole),
                instance(3, [10, 90, 90, 110], whole),
            ][..]
        )
    );
    assert_eq!(
        frames[6],
        (
            Meaning::ListScrolledHalfRow,
            &[
                instance(3, [10, 10, 90, 20], [0.0, 0.5, 1.0, 1.0]),
                instance(3, [10, 20, 90, 40], whole),
                instance(3, [10, 40, 90, 60], whole),
                instance(3, [10, 60, 90, 80], whole),
                instance(3, [10, 80, 90, 100], whole),
                instance(3, [10, 100, 90, 110], [0.0, 0.0, 1.0, 0.5]),
            ][..]
        )
    );
    // The theme's frames: the place window at one and two points per UI pixel (80 by 60 and 160 by 120 target pixels) and the tinted
    // glyphs; the quads' literals are the library's (`scripts/ui/lib/frame.lua`, pinned in `apps/codekarl`), and the checks above compare
    // the pixels with the design's rule.
    assert_eq!(scenes.frames[7].meaning, Meaning::PlaceWindow { scale: 1 });
    assert_eq!(scenes.frames[7].size, (80, 60));
    assert_eq!(scenes.frames[7].instances.len(), 11 + 8 + 1);
    assert_eq!(scenes.frames[8].meaning, Meaning::PlaceWindow { scale: 2 });
    assert_eq!(scenes.frames[8].size, (160, 120));
    assert_eq!(scenes.frames[9].meaning, Meaning::TintedGlyphs);
    assert_eq!(scenes.frames[9].instances.len(), 2);
    assert_eq!(scenes.frames[5].size, (100, 120));
    assert_eq!(scenes.frames[0].size, (80, 60));
}
