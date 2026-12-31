//! Bridge map/camera publication, refusals, backend conversions, and resize behavior tests.

use super::*;

#[test]
fn with_no_map_input_the_snapshots_carry_no_map_even_when_a_camera_was_published() {
    let (bridge, sink) = attached();
    assert_eq!(bridge.metrics_generation(), 1);
    assert_eq!(
        bridge.publish_camera(camera([3, 2], 1)),
        MapPublication::Published
    );
    bridge.set_metrics((100, 60), pixels(100, 60));
    for snapshot in sink.snapshots() {
        assert!(snapshot.map.is_none(), "generation {}", snapshot.generation);
    }
}

#[test]
fn an_input_and_a_camera_for_the_current_metrics_make_a_map_with_its_placement() {
    let (bridge, sink) = attached();
    let loaded = input(1, 7, 5);
    assert_eq!(
        bridge.publish_map(Arc::clone(&loaded)),
        MapPublication::Published
    );
    // The input alone is not a map: a camera is needed to place it.
    assert!(sink.last().expect("published").map.is_none());
    let view = camera([5, 3], bridge.metrics_generation());
    assert_eq!(
        bridge.publish_camera(Arc::clone(&view)),
        MapPublication::Published
    );
    let snapshot = sink.last().expect("published");
    let map = snapshot.map.expect("a map");
    assert!(Arc::ptr_eq(&map.input, &loaded));
    assert!(Arc::ptr_eq(&map.camera, &view));
    let placement = map.placement.expect("placed");
    assert_eq!(placement.destination.right, 20);
    assert_eq!(placement.destination.bottom, 12);
    // The generations only grow, in publication order.
    let generations = sink.generations();
    assert!(generations.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn a_stale_input_never_overwrites_a_newer_one_and_nothing_is_published_for_it() {
    let (bridge, sink) = attached();
    assert_eq!(
        bridge.publish_map(input(5, 4, 4)),
        MapPublication::Published
    );
    bridge.publish_camera(camera([2, 2], 1));
    let before = sink.count();
    for generation in [5, 4, 0] {
        let stale = input(generation, 9, 9);
        assert_eq!(
            bridge.publish_map(Arc::clone(&stale)),
            MapPublication::Stale,
            "generation {generation} is not newer than 5"
        );
        // The refused input was dropped by the call: only the caller holds it.
        assert_eq!(Arc::strong_count(&stale), 1);
    }
    assert_eq!(sink.count(), before, "a refusal publishes nothing");
    let map = sink.last().expect("published").map.expect("a map");
    assert_eq!(map.input.generation(), 5);
    assert_eq!(map.input.size(), [4, 4]);
    // A newer one replaces it.
    assert_eq!(
        bridge.publish_map(input(6, 8, 8)),
        MapPublication::Published
    );
    let map = sink.last().expect("published").map.expect("a map");
    assert_eq!((map.input.generation(), map.input.size()), (6, [8, 8]));
}

#[test]
fn a_camera_is_for_one_metrics_generation_and_a_resize_retires_it() {
    let (bridge, sink) = attached();
    bridge.publish_map(input(1, 4, 4));
    let first = bridge.metrics_generation();
    assert_eq!(
        bridge.publish_camera(camera([2, 2], first)),
        MapPublication::Published
    );
    assert!(sink.last().expect("published").map.is_some());
    // A resize: the bridge has new metrics, and the snapshot made with them cannot pair them with the old view.
    bridge.set_metrics((100, 60), pixels(200, 120));
    assert_eq!(bridge.metrics_generation(), first + 1);
    assert!(
        sink.last().expect("published").map.is_none(),
        "the old camera was not computed for the new metrics"
    );
    // A camera computed for the old metrics is refused; one for the new metrics is drawn.
    let before = sink.count();
    assert_eq!(
        bridge.publish_camera(camera([2, 2], first)),
        MapPublication::Stale
    );
    assert_eq!(sink.count(), before);
    assert_eq!(
        bridge.publish_camera(camera([3, 2], first + 1)),
        MapPublication::Published
    );
    let map = sink.last().expect("published").map.expect("a map");
    assert_eq!(map.camera.view(), [3, 2]);
    // The placement uses the snapshot's own metrics (scale 2 here).
    assert_eq!(map.placement.expect("placed").destination.right, 24);
}

#[test]
fn nothing_is_published_to_a_detached_bridge_and_the_sink_is_left_without_the_map() {
    let (bridge, sink) = attached();
    bridge.publish_map(input(1, 4, 4));
    bridge.publish_camera(camera([2, 2], bridge.metrics_generation()));
    assert!(sink.last().expect("published").map.is_some());
    bridge.detach();
    // The detach replaced the consumer's latest snapshot, so an idle sink does not pin the map.
    assert!(sink.last().expect("published").map.is_none());
    let after = sink.count();
    let late = input(9, 4, 4);
    assert_eq!(
        bridge.publish_map(Arc::clone(&late)),
        MapPublication::Detached
    );
    assert_eq!(
        bridge.publish_camera(camera([2, 2], bridge.metrics_generation())),
        MapPublication::Detached
    );
    assert_eq!(sink.count(), after, "a detached bridge publishes nothing");
    assert_eq!(Arc::strong_count(&late), 1, "and keeps nothing");
}

#[test]
fn an_input_published_before_the_sink_attaches_goes_out_at_attach_without_a_camera() {
    let bridge = SceneBridge::new(Filter::Nearest);
    assert_eq!(bridge.metrics_generation(), 0);
    assert_eq!(
        bridge.publish_map(input(1, 4, 4)),
        MapPublication::Published
    );
    // A stale rule applies before the attach too.
    assert_eq!(bridge.publish_map(input(1, 9, 9)), MapPublication::Stale);
    let sink = RecordingSink::new();
    bridge
        .attach(
            &desc(100, 60),
            pixels(100, 60),
            Arc::clone(&sink) as Arc<dyn QuadSink>,
        )
        .expect("attached");
    // The attach's snapshot has the metrics of generation 1 and no camera for them: no map yet.
    assert_eq!(sink.count(), 1);
    assert!(sink.last().expect("published").map.is_none());
    assert_eq!(
        bridge.publish_camera(camera([2, 2], 1)),
        MapPublication::Published
    );
    assert_eq!(
        sink.last()
            .expect("published")
            .map
            .expect("a map")
            .input
            .generation(),
        1
    );
}

#[test]
fn a_staged_initial_camera_makes_the_first_attached_map_snapshot_complete() {
    let bridge = SceneBridge::new(Filter::Nearest);
    assert_eq!(
        bridge.publish_map(input(1, 4, 4)),
        MapPublication::Published
    );
    assert_eq!(
        bridge.stage_initial_camera(camera([2, 2], 1)),
        MapPublication::Published
    );
    let sink = RecordingSink::new();
    bridge
        .attach(
            &desc(100, 60),
            pixels(100, 60),
            Arc::clone(&sink) as Arc<dyn QuadSink>,
        )
        .expect("attached");
    let first = sink.last().expect("first publication");
    let map = first.map.expect("the first frame contains the map camera");
    assert_eq!(map.camera.step(), 40);
    assert_eq!(map.input.generation(), 1);
    assert!(
        map.placement.is_some(),
        "the first camera is bound to attach metrics"
    );
}

#[test]
fn a_refusal_is_reported_once_per_episode_and_a_success_ends_the_episode() {
    let (bridge, sink) = attached();
    bridge.publish_map(input(1, 4, 4));
    bridge.publish_camera(camera([2, 2], bridge.metrics_generation()));
    let refusals = Arc::clone(&sink.last().expect("published").map.expect("a map").refusals);
    assert_eq!(bridge.take_map_refusal(), None, "nothing was refused");
    // The presenter asks again every frame: the first refusal of the episode is the one message.
    refusals.refused("the target could not be allocated");
    refusals.refused("again");
    refusals.refused("and again");
    assert_eq!(
        bridge.take_map_refusal().as_deref(),
        Some("the target could not be allocated")
    );
    assert_eq!(bridge.take_map_refusal(), None, "read once");
    refusals.refused("still refused");
    assert_eq!(bridge.take_map_refusal(), None, "the same episode");
    // A success ends the episode: the next refusal is a new message.
    refusals.cleared();
    refusals.refused("a new episode");
    assert_eq!(bridge.take_map_refusal().as_deref(), Some("a new episode"));
    // A success also drops a message nobody read.
    refusals.cleared();
    refusals.refused("unread");
    refusals.cleared();
    assert_eq!(bridge.take_map_refusal(), None);
}

/// A snapshot with a map, from a bridge with a sink attached, and that bridge: what a backend's conversion starts from.
fn snapshot_with_a_map() -> (Arc<SceneBridge>, crate::Snapshot) {
    let (bridge, sink) = attached();
    bridge.publish_map(input(1, 4, 4));
    bridge.publish_camera(camera([2, 2], bridge.metrics_generation()));
    let snapshot = sink.last().expect("published");
    assert!(snapshot.map.is_some());
    (bridge, snapshot)
}

#[cfg(all(feature = "metal", target_os = "macos"))]
#[test]
fn the_metal_conversion_gives_the_presenter_a_sink_that_reaches_the_publisher() {
    let (bridge, snapshot) = snapshot_with_a_map();
    let map = crate::metal::metal_map(&snapshot)
        .expect("converted")
        .expect("a map");
    let sink = map.refusals().expect("the conversion attached a sink");
    sink.refused("the target could not be allocated");
    sink.refused("again");
    assert_eq!(
        bridge.take_map_refusal().as_deref(),
        Some("the target could not be allocated"),
        "one message for the episode"
    );
    assert_eq!(bridge.take_map_refusal(), None);
    sink.refused("and again");
    assert_eq!(bridge.take_map_refusal(), None, "the same episode");
    sink.cleared();
    sink.refused("a new episode");
    assert_eq!(bridge.take_map_refusal().as_deref(), Some("a new episode"));
}

#[cfg(feature = "vulkan")]
#[test]
fn the_vulkan_conversion_gives_the_presenter_a_sink_that_reaches_the_publisher() {
    let (bridge, snapshot) = snapshot_with_a_map();
    let map = crate::vulkan::vulkan_map(&snapshot)
        .expect("converted")
        .expect("a map");
    let sink = map.refusals().expect("the conversion attached a sink");
    sink.refused("the target could not be allocated");
    sink.refused("again");
    assert_eq!(
        bridge.take_map_refusal().as_deref(),
        Some("the target could not be allocated"),
        "one message for the episode"
    );
    assert_eq!(bridge.take_map_refusal(), None);
    sink.refused("and again");
    assert_eq!(bridge.take_map_refusal(), None, "the same episode");
    sink.cleared();
    sink.refused("a new episode");
    assert_eq!(bridge.take_map_refusal().as_deref(), Some("a new episode"));
}

#[cfg(all(feature = "metal", target_os = "macos"))]
#[test]
fn the_metal_conversion_shares_one_input_per_generation_and_retains_nothing() {
    let (bridge, snapshot) = snapshot_with_a_map();
    let mut cache = None;
    let first = crate::metal::metal_map_cached(&snapshot, &mut cache)
        .expect("converted")
        .expect("a map");
    let second = crate::metal::metal_map_cached(&snapshot, &mut cache)
        .expect("converted")
        .expect("a map");
    let weak = cache.as_ref().expect("the input is cached").clone();
    assert_eq!(
        weak.strong_count(),
        2,
        "both maps share the one input the cache refers to"
    );
    // A snapshot that shows no map forgets the cache; the maps going away let go of the input: nothing is retained.
    // A snapshot that shows no map forgets the cache, and the maps going away let go of the input: nothing is retained.
    let mut withdrawn = snapshot.clone();
    withdrawn.map = None;
    assert!(
        crate::metal::metal_map_cached(&withdrawn, &mut cache)
            .expect("converted")
            .is_none()
    );
    assert!(cache.is_none(), "a map-free snapshot clears the cache");
    drop((first, second));
    assert_eq!(weak.strong_count(), 0, "the cache held nothing alive");
    drop(bridge);
}

#[cfg(feature = "vulkan")]
#[test]
fn the_vulkan_conversion_shares_one_input_per_generation_and_retains_nothing() {
    let (bridge, snapshot) = snapshot_with_a_map();
    let mut cache = None;
    let first = crate::vulkan::vulkan_map_cached(&snapshot, &mut cache)
        .expect("converted")
        .expect("a map");
    let second = crate::vulkan::vulkan_map_cached(&snapshot, &mut cache)
        .expect("converted")
        .expect("a map");
    let weak = cache.as_ref().expect("the input is cached").clone();
    assert_eq!(
        weak.strong_count(),
        2,
        "both maps share the one input the cache refers to"
    );
    // A snapshot that shows no map forgets the cache, and the maps going away let go of the input: nothing is retained.
    let mut withdrawn = snapshot.clone();
    withdrawn.map = None;
    assert!(
        crate::vulkan::vulkan_map_cached(&withdrawn, &mut cache)
            .expect("converted")
            .is_none()
    );
    assert!(cache.is_none(), "a map-free snapshot clears the cache");
    drop((first, second));
    assert_eq!(weak.strong_count(), 0, "the cache held nothing alive");
    drop(bridge);
}

#[test]
fn a_resize_replaces_the_points_and_pixels_together_once_and_a_map_pixel_stays_four_points() {
    let (bridge, sink) = attached();
    bridge.publish_map(input(1, 40, 40));
    // The window opens at 100x60 points on a 2x display: 200x120 pixels. A view of 25x15 map pixels (four points each) covers it.
    bridge.set_metrics((100, 60), pixels(200, 120));
    let generation = bridge.metrics_generation();
    assert_eq!(generation, 2, "attach, then one change");
    let opening = camera([25, 15], generation);
    assert_eq!(
        bridge.publish_camera(Arc::clone(&opening)),
        MapPublication::Published
    );
    let placed = |sink: &RecordingSink| {
        let snapshot = sink.last().expect("published");
        (
            snapshot.metrics,
            snapshot.map.expect("a map").placement.expect("placed"),
        )
    };
    let (metrics_before, placement_before) = placed(&sink);
    assert_eq!(
        (metrics_before.points_width, metrics_before.points_height),
        (100, 60)
    );
    assert_eq!(
        (
            placement_before.destination.right,
            placement_before.destination.bottom
        ),
        (200, 120),
        "eight drawable pixels a map pixel"
    );
    // A resize at the same scale: 150x90 points, 300x180 pixels, in one call: the generation rises by exactly one, and both sizes
    // are the bridge's.
    bridge.set_metrics((150, 90), pixels(300, 180));
    assert_eq!(bridge.metrics_generation(), generation + 1);
    let resized = sink.last().expect("published");
    assert_eq!(
        (resized.metrics.points_width, resized.metrics.points_height),
        (150, 90)
    );
    assert_eq!(resized.metrics.pixels, pixels(300, 180));
    // The camera for the previous generation is refused as stale, and no map is drawn from it with the new metrics.
    assert_eq!(
        bridge.publish_camera(Arc::clone(&opening)),
        MapPublication::Stale
    );
    assert!(
        resized.map.is_none(),
        "the old camera is never placed with the new metrics"
    );
    // The camera for the new size is adopted, and a map pixel is still eight drawable pixels (four points at 2x).
    let fitted = camera([37, 22], bridge.metrics_generation());
    assert_eq!(bridge.publish_camera(fitted), MapPublication::Published);
    let (metrics_after, placement_after) = placed(&sink);
    assert_eq!(metrics_after.pixels, pixels(300, 180));
    assert_eq!(
        (
            placement_after.destination.right,
            placement_after.destination.bottom
        ),
        (296, 176),
        "37 and 22 map pixels of 8 drawable pixels each"
    );
    // A change of the display's scale alone (the points stay): the camera is stale again, and the map pixel is four drawable pixels.
    bridge.set_metrics((150, 90), pixels(150, 90));
    assert_eq!(bridge.metrics_generation(), generation + 2);
    let at_one = camera([37, 22], bridge.metrics_generation());
    assert_eq!(bridge.publish_camera(at_one), MapPublication::Published);
    let (_, placement_one) = placed(&sink);
    assert_eq!(
        (
            placement_one.destination.right,
            placement_one.destination.bottom
        ),
        (148, 88),
        "four drawable pixels a map pixel at 1x"
    );
}
