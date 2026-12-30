use super::*;

// ---------------------------------------------------------------------------------------------------------------------
// Parking at the bounds of the point domain
// ---------------------------------------------------------------------------------------------------------------------

/// The window of the rig in pixels, for the independent placement.
const PIXELS: (i64, i64) = (800, 640);

/// Where a rectangle (in points, at 2 pixels per point) shows, computed from first principles: each edge is the rounded product of
/// its coordinate and the scale (halves away from zero), then it is cut to the window and to the clip.
fn expected_destination(
    rect: (f64, f64, f64, f64),
    clip: Option<(f64, f64, f64, f64)>,
) -> Option<(i64, i64, i64, i64)> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "edges in this test are far inside i64"
    )]
    let edge = |value: f64| (value * 2.0).round() as i64;
    let (mut left, mut top) = (edge(rect.0).max(0), edge(rect.1).max(0));
    let (mut right, mut bottom) = (
        edge(rect.0 + rect.2).min(PIXELS.0),
        edge(rect.1 + rect.3).min(PIXELS.1),
    );
    if let Some(clip) = clip {
        left = left.max(edge(clip.0));
        top = top.max(edge(clip.1));
        right = right.min(edge(clip.0 + clip.2));
        bottom = bottom.min(edge(clip.1 + clip.3));
    }
    (left < right && top < bottom).then_some((left, top, right, bottom))
}

fn metrics() -> Metrics {
    Metrics {
        points_width: 400,
        points_height: 320,
        pixels: PixelSize {
            width: 800,
            height: 640,
        },
        ui_scale_k: None,
    }
}

fn placed(quad: &FrameQuad) -> Option<(i64, i64, i64, i64)> {
    quad.place(&metrics()).map(|placed| {
        let d = placed.destination;
        (
            i64::from(d.left),
            i64::from(d.top),
            i64::from(d.right),
            i64::from(d.bottom),
        )
    })
}

/// A button "Go" (32 by 30 points) at `local` in a group offset by `offset`, in the state `state`: the eleven quads of its frame.
fn frame_quads(offset: (f64, f64), local: (f64, f64), state: &str) -> Vec<FrameQuad> {
    let drive = match state {
        "normal" => "",
        "hover" => "pointer.dispatch({over = a.key, overflow = false, held = false, events = {}})",
        "pressed" => {
            "pointer.dispatch({over = a.key, overflow = false, held = true, events = {{kind = 'down', key = a.key, x = 1, y = 1, inside = true}}})"
        }
        other => panic!("{other}"),
    };
    let script = format!(
        r#"
local button = require("lib.button")
g = render.create_group()
render.set_group_offset(g, {}, {})
a = button.new{{x = {}, y = {}, text = "Go", on_click = click, group = g}}
window.on_opened(function() {drive} end)
"#,
        offset.0, offset.1, local.0, local.1
    );
    let mut rig = Rig::new(&script);
    rig.opened();
    rig.sink.quads()[..11].to_vec()
}

/// The rectangle of a quad, in points.
fn rect_of(quad: &FrameQuad) -> (f64, f64, f64, f64) {
    (quad.x, quad.y, quad.width, quad.height)
}

/// The bounding box of the quads' rectangles: `(x, y, width, height)`.
fn bounds(quads: &[FrameQuad]) -> (f64, f64, f64, f64) {
    let left = quads.iter().map(|quad| quad.x).fold(f64::MAX, f64::min);
    let top = quads.iter().map(|quad| quad.y).fold(f64::MAX, f64::min);
    let right = quads
        .iter()
        .map(|quad| quad.x + quad.width)
        .fold(f64::MIN, f64::max);
    let bottom = quads
        .iter()
        .map(|quad| quad.y + quad.height)
        .fold(f64::MIN, f64::max);
    (left, top, right - left, bottom - top)
}

#[test]
fn a_frame_is_placed_by_the_ordinary_rule_at_the_domains_bounds_and_nothing_of_it_is_parked() {
    let edge = POINT_DOMAIN;
    // The button is laid out so that its hit rectangle stays inside the domain under the group's offset.
    let cases = [
        ((edge, edge), (-60.0, -60.0)),
        ((-edge, -edge), (60.0, 60.0)),
        ((0.0, 0.0), (10.0, 10.0)),
    ];
    for (offset, local) in cases {
        for state in ["normal", "hover", "pressed"] {
            let quads = frame_quads(offset, local, state);
            assert_eq!(quads.len(), 11);
            // The frame's quads cover the button's rectangle exactly, translated by the group's offset.
            assert_eq!(
                bounds(&quads),
                (offset.0 + local.0, offset.1 + local.1, 32.0, 30.0),
                "{offset:?} {state}"
            );
            for quad in &quads {
                assert_eq!(
                    placed(quad),
                    expected_destination(rect_of(quad), None),
                    "{offset:?} {state}: a quad of the frame by the ordinary rule"
                );
            }
        }
    }
}

#[test]
fn at_a_normal_position_the_whole_frame_shows_in_each_state_with_the_look_of_the_state() {
    let tint =
        |red: u8, green: u8, blue: u8| ck_render_2d::Tint::from_straight(red, green, blue, 255);
    for (state, fill, line) in [
        ("normal", tint(0x15, 0x11, 0x0a), tint(0x6e, 0x13, 0x0f)),
        ("hover", tint(0x15, 0x11, 0x0a), tint(0xa7, 0x1d, 0x17)),
        ("pressed", tint(0xa7, 0x1d, 0x17), tint(0xa7, 0x1d, 0x17)),
    ] {
        let quads = frame_quads((100.0, 50.0), (20.0, 10.0), state);
        assert!(
            quads.iter().all(|quad| placed(quad).is_some()),
            "{state}: every quad of the frame is drawn"
        );
        assert_eq!(bounds(&quads), (120.0, 60.0, 32.0, 30.0), "{state}");
        // Five fill quads, then six line quads, in the colours of the state.
        for (index, quad) in quads.iter().enumerate() {
            let want = if index < 5 { fill } else { line };
            assert_eq!(quad.tint, want, "{state}: quad {index}");
        }
    }
}

#[test]
fn a_frame_follows_a_group_clip_quad_by_quad() {
    let script = r#"
local button = require("lib.button")
g = render.create_group()
render.set_group_offset(g, 100, 50)
a = button.new{x = 10, y = 10, text = "Go", on_click = click, group = g}
render.set_group_clip(g, {x = 110, y = 60, width = 16, height = 30})
window.on_opened(function() pointer.dispatch({over = a.key, overflow = false, held = false, events = {}}) end)
"#;
    let mut rig = Rig::new(script);
    rig.opened();
    let quads = rig.sink.quads()[..11].to_vec();
    let clip = Some((110.0, 60.0, 16.0, 30.0));
    assert_eq!(bounds(&quads), (110.0, 60.0, 32.0, 30.0));
    for quad in &quads {
        assert_eq!(
            placed(quad),
            expected_destination(rect_of(quad), clip),
            "{:?}",
            rect_of(quad)
        );
    }
    // The clip keeps the left half of the button: the quads wholly right of it are never drawn, the others are cut to it.
    let drawn = quads.iter().filter(|quad| placed(quad).is_some()).count();
    assert!(drawn > 0 && drawn < 11, "{drawn} of 11 quads are drawn");
    assert_eq!(placed(&quads[0]), Some((220, 120, 236, 136)));
    assert_eq!(placed(&quads[1]), None);
}

/// The metrics of a window opened in pixels at the UI scale 1.5: 1920 by 1200 pixels (the least that allows it), 960 by 600 points, drawn at
/// 1.5 pixels a UI unit (`k` = 3).
fn metrics_at_one_and_a_half() -> Metrics {
    Metrics {
        points_width: 960,
        points_height: 600,
        pixels: PixelSize {
            width: 1920,
            height: 1200,
        },
        ui_scale_k: Some(3),
    }
}

/// Where a quad is drawn at the UI scale 1.5: each edge is the rounded product of its unit coordinate and 1.5 (the existing `edges` rule),
/// then cut to the window.
fn placed_at_one_and_a_half(quad: &FrameQuad) -> Option<(i64, i64, i64, i64)> {
    quad.place(&metrics_at_one_and_a_half()).map(|placed| {
        let d = placed.destination;
        (
            i64::from(d.left),
            i64::from(d.top),
            i64::from(d.right),
            i64::from(d.bottom),
        )
    })
}

/// The go button (32 by 30 units at (10, 20), as at 2 units a UI pixel) in a window opened in pixels at the UI scale 1.5 is drawn with its
/// top-left at pixels (15, 30) and each of its sizes 1.5 times its unit size: 48 by 45 pixels. (The accepted 3-points-a-pixel rectangle,
/// snapped to (9, 21), is not reproduced: that scale no longer exists.)
#[test]
fn a_button_at_the_ui_scale_one_and_a_half_is_drawn_at_one_and_a_half_pixels_a_unit() {
    let quads = frame_quads((0.0, 0.0), (10.0, 20.0), "normal");
    let drawn: Vec<_> = quads.iter().filter_map(placed_at_one_and_a_half).collect();
    assert_eq!(drawn.len(), quads.len(), "every quad of the frame shows");
    let left = drawn.iter().map(|rect| rect.0).min().expect("quads");
    let top = drawn.iter().map(|rect| rect.1).min().expect("quads");
    let right = drawn.iter().map(|rect| rect.2).max().expect("quads");
    let bottom = drawn.iter().map(|rect| rect.3).max().expect("quads");
    assert_eq!((left, top), (15, 30), "the top-left is 1.5 times (10, 20)");
    assert_eq!(
        (right - left, bottom - top),
        (48, 45),
        "32 by 30 units, 1.5 pixels each"
    );
}

/// Every drawn edge of a widget on the UI-pixel grid (two units) is a multiple of 3 pixels at the UI scale 1.5: the old "multiple of the
/// pixel scale" check, now over drawn pixels.
#[test]
fn every_drawn_edge_of_a_ui_pixel_aligned_widget_is_a_multiple_of_three_pixels_at_scale_one_and_a_half()
 {
    let script = r#"
local button = require("lib.button")
local label = require("lib.label")
local panel = require("lib.panel")
local ui = require("lib.ui")
local b = button.new{x = 14, y = 18, text = "Hi", on_click = function() end}
b:move(30, 30)
b:set_text("Hello")
panel.new{x = 6, y = 10, width = 56, height = 56}:set_rect(12, 14, 48, 50)
local l = label.new{x = 2, y = 2, text = "ab"}
l:move(24, 42)
local x, y = ui.anchor("bottom_right", 48, 46, -8, -8, 800, 600)
panel.new{x = x, y = y, width = 48, height = 46}
"#;
    let mut rig = Rig::new(script);
    rig.opened();
    let mut seen = 0;
    for quad in rig.sink.quads() {
        let Some((left, top, right, bottom)) = placed_at_one_and_a_half(&quad) else {
            continue;
        };
        for edge in [left, top, right, bottom] {
            assert_eq!(
                edge % 3,
                0,
                "{:?} placed at ({left}, {top}, {right}, {bottom})",
                rect_of(&quad)
            );
            seen += 1;
        }
    }
    assert!(seen > 40, "checked {seen} edges");
}
