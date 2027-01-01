use super::theme::place_window_rule;
use super::{
    AMBER, BLUE, BODY, CYAN, Draw, GREEN, Instance, MAGENTA, Meaning, Picture, RED, Scenes, YELLOW,
    clear_pixel,
};

/// The reference: the clear, then each instance in painter order, nearest sampled at the target pixel's centre, tinted and composited
/// source-over (the pictures' texels are opaque or clear, so that is a replacement or nothing).
#[must_use]
pub(super) fn render(pictures: &[Picture], size: (u32, u32), instances: &[Instance]) -> Vec<u8> {
    let (width, height) = size;
    let mut frame = Vec::with_capacity(width as usize * height as usize * 4);
    for _ in 0..width * height {
        frame.extend_from_slice(&clear_pixel());
    }
    for instance in instances {
        let picture = &pictures[instance.image];
        let [left, top, right, bottom] = instance.destination;
        let [source_left, source_top, source_right, source_bottom] = instance.source;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            clippy::cast_possible_wrap,
            reason = "pixel coordinates in this target are tiny"
        )]
        for y in top.max(0)..bottom.min(height as i32) {
            for x in left.max(0)..right.min(width as i32) {
                let u = source_left
                    + ((x - left) as f32 + 0.5) / (right - left) as f32
                        * (source_right - source_left);
                let v = source_top
                    + ((y - top) as f32 + 0.5) / (bottom - top) as f32
                        * (source_bottom - source_top);
                let column = ((u * picture.width as f32).floor() as i64)
                    .clamp(0, i64::from(picture.width) - 1);
                let row = ((v * picture.height as f32).floor() as i64)
                    .clamp(0, i64::from(picture.height) - 1);
                let at = ((row * i64::from(picture.width) + column) * 4) as usize;
                let to = (y as usize * width as usize + x as usize) * 4;
                // The tint multiplies the premultiplied texel channel by channel (exact for the opaque white and clear texels the
                // theme's art is made of, with an opaque tint).
                let mut texel = [0_u8; 4];
                for (channel, out) in texel.iter_mut().enumerate() {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "a product over 255, rounded, is at most 255"
                    )]
                    {
                        *out = ((u16::from(picture.bytes[at + channel])
                            * u16::from(instance.tint[channel])
                            + 127)
                            / 255) as u8;
                    }
                }
                // Source-over of the premultiplied texel (the theme's art has only opaque and clear texels, so this is a replacement
                // or nothing).
                let alpha = u16::from(texel[3]);
                for channel in 0..4 {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "source plus the attenuated destination is at most 255"
                    )]
                    {
                        frame[to + channel] = (u16::from(texel[channel])
                            + (u16::from(frame[to + channel]) * (255 - alpha) + 127) / 255)
                            as u8;
                    }
                }
            }
        }
    }
    frame
}

fn pixel(frame: &[u8], size: (u32, u32), x: u32, y: u32) -> [u8; 4] {
    let at = (y * size.0 + x) as usize * 4;
    [frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]
}

/// The bounding box `(left, top, right, bottom)`, right and bottom exclusive, of the pixels equal to `colour`, and how many there are.
fn bounds(
    frame: &[u8],
    size: (u32, u32),
    colour: [u8; 4],
) -> (Option<(u32, u32, u32, u32)>, usize) {
    let mut found: Option<(u32, u32, u32, u32)> = None;
    let mut count = 0;
    for y in 0..size.1 {
        for x in 0..size.0 {
            if pixel(frame, size, x, y) == colour {
                count += 1;
                found = Some(found.map_or((x, y, x + 1, y + 1), |(l, t, r, b)| {
                    (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1))
                }));
            }
        }
    }
    (found, count)
}

/// Checks every frame: the backend's pixels equal the reference exactly, and mean what the frame is meant to say. `draw` gives a
/// backend's pixels for one frame's instances.
#[expect(
    clippy::too_many_lines,
    reason = "the checks of one frame run in the order the frame is described: pixels, then each meaning"
)]
pub(crate) fn check(scenes: &Scenes, draw: &mut Draw<'_>) {
    let clear = clear_pixel();
    for frame in &scenes.frames {
        let meaning = frame.meaning;
        let size = frame.size;
        let pixels = draw(&scenes.pictures, size, &frame.instances);
        let expected = super::reference(&scenes.pictures, size, &frame.instances);
        assert_eq!(pixels.len(), expected.len(), "{meaning:?}: the size");
        let differing = pixels
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(seen, wanted)| seen != wanted)
            .count();
        assert_eq!(
            differing, 0,
            "{meaning:?}: pixels differ from the reference"
        );
        // Scene 1 has the red quad at (0, 0)-(20, 20) points and the green one at (10, 10)-(30, 30): in pixels (0, 0)-(40, 40) and
        // (20, 20)-(60, 60), overlapping at (20, 20)-(40, 40).
        match meaning {
            Meaning::GreenOnTop => {
                assert_eq!(
                    pixel(&pixels, size, 30, 30),
                    GREEN,
                    "the later group is on top in the overlap"
                );
                assert_eq!(pixel(&pixels, size, 10, 10), RED);
                assert_eq!(pixel(&pixels, size, 50, 50), GREEN);
                assert_eq!(pixel(&pixels, size, 70, 10), clear);
            }
            Meaning::RedOnTop => {
                assert_eq!(
                    pixel(&pixels, size, 30, 30),
                    RED,
                    "raising the lower group changes the top pixel"
                );
                assert_eq!(pixel(&pixels, size, 50, 50), GREEN);
                assert_eq!(pixel(&pixels, size, 10, 10), RED);
            }
            Meaning::GreenHidden => {
                assert_eq!(pixel(&pixels, size, 30, 30), RED);
                assert_eq!(
                    pixel(&pixels, size, 50, 50),
                    clear,
                    "a hidden group draws nothing"
                );
                assert_eq!(bounds(&pixels, size, GREEN).1, 0);
                assert_eq!(bounds(&pixels, size, RED).0, Some((0, 0, 40, 40)));
            }
            Meaning::RedMoved => {
                // Moved by (6, 4) points, which is exactly (12, 8) pixels at 2 pixels per point.
                assert_eq!(bounds(&pixels, size, RED).0, Some((12, 8, 52, 48)));
                assert_eq!(pixel(&pixels, size, 11, 8), clear);
                assert_eq!(pixel(&pixels, size, 12, 8), RED);
                assert_eq!(pixel(&pixels, size, 51, 47), RED);
                assert_eq!(pixel(&pixels, size, 52, 47), clear);
                assert_eq!(bounds(&pixels, size, GREEN).1, 0);
            }
            Meaning::ListScrolledTwoRows => {
                // The list is at (5, 5)-(45, 55) points: pixels x 10..90, y 10..110, and 10 points = 20 pixels a row, in four
                // colour quarters of 5 pixels. Scrolled two whole rows, rows 3 to 7 fill the view exactly: no row is cut, and the
                // view's first and last pixels are a row's first and last.
                assert_eq!(
                    pixel(&pixels, size, 50, 9),
                    clear,
                    "above the list's top edge"
                );
                assert_eq!(
                    pixel(&pixels, size, 50, 10),
                    RED,
                    "the view's first pixel is a row's first"
                );
                assert_eq!(pixel(&pixels, size, 50, 15), GREEN);
                assert_eq!(pixel(&pixels, size, 50, 20), BLUE);
                assert_eq!(pixel(&pixels, size, 50, 25), YELLOW);
                assert_eq!(pixel(&pixels, size, 50, 30), RED, "the next row starts");
                assert_eq!(
                    pixel(&pixels, size, 50, 109),
                    YELLOW,
                    "the view's last pixel is a row's last"
                );
                assert_eq!(
                    pixel(&pixels, size, 50, 110),
                    clear,
                    "below the list's bottom edge"
                );
                assert_eq!(pixel(&pixels, size, 9, 50), clear, "left of the list");
                assert_eq!(pixel(&pixels, size, 90, 50), clear, "right of the list");
                assert_eq!(bounds(&pixels, size, RED).0, Some((10, 10, 90, 95)));
            }
            Meaning::ListScrolledHalfRow => {
                // Scrolled 5 points = 10 pixels: row 1 (local y 0..10 points, now 0..10 points on screen = pixels 0..20) shows
                // only its lower half below the list's top edge at pixel 10: the blue and yellow quarters, each 5 pixels, trimmed
                // from the source and not squashed into the 10. Row 6 starts at pixel 100 and shows its upper half to the bottom
                // edge at pixel 110: the red and green quarters.
                assert_eq!(
                    pixel(&pixels, size, 50, 9),
                    clear,
                    "above the list's top edge"
                );
                assert_eq!(
                    pixel(&pixels, size, 50, 10),
                    BLUE,
                    "row 1 is cut at the top edge: its blue quarter is first"
                );
                assert_eq!(pixel(&pixels, size, 50, 14), BLUE);
                assert_eq!(pixel(&pixels, size, 50, 15), YELLOW);
                assert_eq!(pixel(&pixels, size, 50, 19), YELLOW);
                assert_eq!(pixel(&pixels, size, 50, 20), RED, "row 2 starts whole");
                assert_eq!(
                    pixel(&pixels, size, 50, 100),
                    RED,
                    "row 6 starts at pixel 100"
                );
                assert_eq!(pixel(&pixels, size, 50, 104), RED);
                assert_eq!(pixel(&pixels, size, 50, 105), GREEN);
                assert_eq!(
                    pixel(&pixels, size, 50, 109),
                    GREEN,
                    "row 6 is cut at the bottom edge: its green quarter is last"
                );
                assert_eq!(
                    pixel(&pixels, size, 50, 110),
                    clear,
                    "below the list's bottom edge"
                );
                assert_eq!(bounds(&pixels, size, RED).0, Some((10, 20, 90, 105)));
            }
            Meaning::PlaceWindow { scale } => {
                // One UI pixel is `scale` points, 2 * scale target pixels: every target pixel is the design's pixel of its block.
                let rule = place_window_rule();
                let block = 2 * scale;
                assert_eq!(size, (40 * block, 30 * block), "scale {scale}");
                for y in 0..size.1 {
                    for x in 0..size.0 {
                        assert_eq!(
                            pixel(&pixels, size, x, y),
                            rule[((y / block) * 40 + x / block) as usize],
                            "scale {scale}: target pixel ({x}, {y}), UI pixel ({}, {})",
                            x / block,
                            y / block
                        );
                    }
                }
                // The cut corners are the clear colour, the divider is amber, the title bar cyan.
                assert_eq!(pixel(&pixels, size, 0, 0), clear);
                assert_eq!(pixel(&pixels, size, 7 * block, 0), CYAN);
                assert_eq!(pixel(&pixels, size, 20 * block, 15 * block), AMBER);
                assert_eq!(pixel(&pixels, size, 20 * block, 20 * block), BODY);
                assert_eq!(pixel(&pixels, size, 39 * block + 1, 29 * block + 1), clear);
            }
            Meaning::TintedGlyphs => {
                // The glyph's set texels are exactly the near-black tint; the bar around them is cyan; the glyph's clear texels show
                // the bar. The glyph is at (2, 2) points, 10 by 14: two points (four pixels) per texel; the 18 set texels cover 18 * 16
                // target pixels.
                let (found, count) = bounds(&pixels, size, BODY);
                assert_eq!(count, 18 * 16, "the set texels, tinted exactly");
                assert_eq!(found, Some((4, 4, 24, 32)));
                assert_eq!(
                    pixel(&pixels, size, 4 + 4, 4),
                    BODY,
                    "the top row's middle texel"
                );
                assert_eq!(
                    pixel(&pixels, size, 4, 4),
                    CYAN,
                    "a clear texel shows the bar"
                );
                assert_eq!(bounds(&pixels, size, CYAN).1, 40 * 40 - 18 * 16);
                assert_eq!(bounds(&pixels, size, [255; 4]).1, 0, "no untinted white");
            }
            Meaning::ChromeAndContent => {
                // The chrome bar (0, 0, 40, 6) moved to y 2: pixels x 0..80, y 4..16.
                assert_eq!(bounds(&pixels, size, RED).0, Some((0, 4, 80, 16)));
                // The strip (0, 0, 32, 8) moved to (4, 10) is x 4..36, y 10..18 points; its texels are 8 points wide: yellow 4..12,
                // green 12..20, blue 20..28, magenta 28..36. The clip x 12..28 keeps exactly the green and the blue, each at its
                // own width, and cuts the rest: trimmed, not squashed.
                assert_eq!(bounds(&pixels, size, GREEN).0, Some((24, 20, 40, 36)));
                assert_eq!(bounds(&pixels, size, BLUE).0, Some((40, 20, 56, 36)));
                assert_eq!(
                    bounds(&pixels, size, YELLOW).1,
                    0,
                    "the clip cut the first texel"
                );
                assert_eq!(
                    bounds(&pixels, size, MAGENTA).1,
                    0,
                    "the clip cut the last texel"
                );
                assert_eq!(pixel(&pixels, size, 23, 25), clear);
                assert_eq!(pixel(&pixels, size, 56, 25), clear);
                assert_eq!(pixel(&pixels, size, 40, 35), BLUE);
                assert_eq!(pixel(&pixels, size, 39, 35), GREEN);
            }
        }
    }
}
