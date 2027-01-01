use ck_resources::{ResourceState, TextureKey, TextureRef};

use super::super::api::{SceneWriter, Tint};
use super::{AMBER, BODY, CYAN, Picture, clear_pixel, solid};

// ---------------------------------------------------------------------------------------------------------------------
// The theme's frames (milestone 8, slice 7b)
// ---------------------------------------------------------------------------------------------------------------------

/// Picture indices of the theme's art in `Scenes::pictures`: the one white pixel, the cut-7 tiles and a white glyph.
pub(super) const WHITE: usize = 4;
const TL_FILL: usize = 5;
const BR_FILL: usize = 6;
const TL_LINE: usize = 7;
const BR_LINE: usize = 8;
pub(super) const GLYPH: usize = 9;

/// Cut-corner tile of `cut + 1` pixels square (§4.2): `top_left` or bottom-right, its line or its fill.
fn tile(cut: u32, top_left: bool, line: bool) -> Picture {
    let side = cut + 1;
    let mut bytes = Vec::new();
    for j in 0..side {
        for i in 0..side {
            let set = if line {
                i + j == cut
            } else if top_left {
                i + j > cut
            } else {
                i + j < cut
            };
            bytes.extend_from_slice(&if set { [255; 4] } else { [0; 4] });
        }
    }
    Picture {
        width: side,
        height: side,
        bytes,
    }
}

/// A white five by seven glyph (an "A") over clear texels.
fn glyph() -> Picture {
    let rows = [
        ".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
    ];
    Picture {
        width: 5,
        height: 7,
        bytes: rows
            .iter()
            .flat_map(|row| row.chars())
            .flat_map(|cell| if cell == '#' { [255; 4] } else { [0; 4] })
            .collect(),
    }
}

/// The theme's pictures, in the order of the constants above.
pub(super) fn theme_pictures() -> Vec<Picture> {
    vec![
        solid([255; 4]),
        tile(7, true, false),
        tile(7, false, false),
        tile(7, true, true),
        tile(7, false, true),
        glyph(),
    ]
}

/// One quad of a frame: the picture, whether it is tinted the fill or the line colour, and its rectangle in UI pixels
/// `(x, y, width, height)`.
struct Part {
    image: usize,
    line: bool,
    rect: (u32, u32, u32, u32),
}

/// The quads of a cut-7 frame of `w` by `h` UI pixels, cut at the top-left and, with `bottom_right`, at the bottom-right, in painter
/// order (the table of the design, §4.3).
fn frame_parts(w: u32, h: u32, bottom_right: bool) -> Vec<Part> {
    let c = 7;
    let mut parts = Vec::new();
    let mut add = |image, line, x1: u32, y1: u32, x2: u32, y2: u32| {
        parts.push(Part {
            image,
            line,
            rect: (x1, y1, x2 - x1 + 1, y2 - y1 + 1),
        });
    };
    add(TL_FILL, false, 0, 0, c, c);
    if bottom_right {
        add(BR_FILL, false, w - 1 - c, h - 1 - c, w - 1, h - 1);
    }
    add(WHITE, false, c + 1, 1, w - 2, c);
    add(
        WHITE,
        false,
        1,
        c + 1,
        w - 2,
        if bottom_right { h - 2 - c } else { h - 2 },
    );
    if bottom_right {
        add(WHITE, false, 1, h - 1 - c, w - 2 - c, h - 2);
    }
    add(TL_LINE, true, 0, 0, c, c);
    if bottom_right {
        add(BR_LINE, true, w - 1 - c, h - 1 - c, w - 1, h - 1);
    }
    add(WHITE, true, c + 1, 0, w - 1, 0);
    add(
        WHITE,
        true,
        w - 1,
        1,
        w - 1,
        if bottom_right { h - 2 - c } else { h - 1 },
    );
    add(
        WHITE,
        true,
        1,
        h - 1,
        if bottom_right { w - 2 - c } else { w - 2 },
        h - 1,
    );
    add(WHITE, true, 0, c + 1, 0, h - 1);
    parts
}

/// The place window's scene: the body (fill near-black, outline cyan), the title bar (cyan) of 15 UI pixels and the amber divider
/// under it, one UI pixel being `scale` points.
pub(super) fn place_window(
    writer: &mut SceneWriter,
    textures: &[(TextureKey, TextureRef<ResourceState>)],
    scale: u32,
) {
    let scale_f = f64::from(scale);
    let mut add = |part: &Part, fill: [u8; 4], line: [u8; 4], dx: u32| {
        let (x, y, w, h) = part.rect;
        let quad = writer
            .create_quad(
                textures[part.image].1.clone(),
                f64::from(x + dx) * scale_f,
                f64::from(y) * scale_f,
                f64::from(w) * scale_f,
                f64::from(h) * scale_f,
            )
            .expect("a frame quad");
        writer
            .set_tint(
                quad,
                Tint::premultiplied(if part.line { line } else { fill }),
            )
            .expect("tinted");
    };
    for part in frame_parts(40, 30, true) {
        add(&part, BODY, CYAN, 0);
    }
    for part in frame_parts(40, 15, false) {
        add(&part, CYAN, CYAN, 0);
    }
    let divider = writer
        .create_quad(
            textures[WHITE].1.clone(),
            scale_f,
            15.0 * scale_f,
            38.0 * scale_f,
            scale_f,
        )
        .expect("the divider");
    writer
        .set_tint(divider, Tint::premultiplied(AMBER))
        .expect("tinted");
}

/// The pixels of a cut-7 frame by the design's rule (§4.2), independently of the quads: for each UI pixel of the `w` by `h` frame,
/// `Some(true)` on the outline, `Some(false)` in the fill and `None` outside.
pub(super) fn frame_rule(w: u32, h: u32, bottom_right: bool) -> Vec<Option<bool>> {
    let c = 7_u32;
    let mut cells = vec![None; (w * h) as usize];
    let mut outline = |x: u32, y: u32| cells[(y * w + x) as usize] = Some(true);
    for x in c..w {
        outline(x, 0);
    }
    for y in 0..(if bottom_right { h - c } else { h }) {
        outline(w - 1, y);
    }
    for x in 0..(if bottom_right { w - c } else { w }) {
        outline(x, h - 1);
    }
    for y in c..h {
        outline(0, y);
    }
    for i in 0..=c {
        outline(i, c - i);
        if bottom_right {
            outline(w - 1 - i, h - 1 - c + i);
        }
    }
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let inside_top_left = x + y > c;
            let inside_bottom_right = !bottom_right || (w - 1 - x) + (h - 1 - y) > c;
            if inside_top_left && inside_bottom_right && cells[(y * w + x) as usize].is_none() {
                cells[(y * w + x) as usize] = Some(false);
            }
        }
    }
    cells
}

/// The place window as the design says its pixels are, per UI pixel (40 by 30): the clear colour outside, the body's near-black fill and
/// cyan outline, the cyan title bar over them (rows 0 to 14), the amber divider on row 15 from column 1 to 38.
pub(super) fn place_window_rule() -> Vec<[u8; 4]> {
    let mut pixels = vec![clear_pixel(); 40 * 30];
    for (at, cell) in frame_rule(40, 30, true).into_iter().enumerate() {
        match cell {
            Some(true) => pixels[at] = CYAN,
            Some(false) => pixels[at] = BODY,
            None => {}
        }
    }
    for (at, cell) in frame_rule(40, 15, false).into_iter().enumerate() {
        if cell.is_some() {
            pixels[at] = CYAN;
        }
    }
    for x in 1..39 {
        pixels[15 * 40 + x] = AMBER;
    }
    pixels
}
