//! Pointer gesture ownership, hit-testing and coordinate routing between UI and map.

use ck_window::{PointerEvent, PointerPosition, ScrollUnit};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum GestureOwner {
    #[default]
    Idle,
    Ui(String),
    Map,
    Nobody,
}

#[derive(Default)]
pub(super) struct RoutedPointer {
    pub(super) map: Vec<crate::map_app::RoutedMapEvent>,
    pub(super) ui: Vec<crate::input_stash::PointerViewEvent>,
    pub(super) map_releases: Vec<(usize, PointerPosition)>,
}

pub(super) fn view_event(
    kind: &'static str,
    position: PointerPosition,
    key: Option<String>,
) -> crate::input_stash::PointerViewEvent {
    crate::input_stash::PointerViewEvent {
        kind,
        position,
        key,
        inside: false,
        button: None,
        amount: None,
        unit: None,
        tag: None,
    }
}

/// [`route_pointer_in`] for a window whose UI is in points.
#[cfg(test)]
pub(super) fn route_pointer(
    owner: &mut GestureOwner,
    input: &ck_window::InputSnapshot,
    regions: Option<&ck_render_2d::HitRegions>,
) -> RoutedPointer {
    route_pointer_in(owner, input, regions, None)
}

/// [`route_pointer_with`] when no gesture is ended from outside.
#[cfg(test)]
pub(super) fn route_pointer_in(
    owner: &mut GestureOwner,
    input: &ck_window::InputSnapshot,
    regions: Option<&ck_render_2d::HitRegions>,
    units: Option<ck_render_2d::ui_scale::UnitMap>,
) -> RoutedPointer {
    route_pointer_with(owner, input, regions, units, false, None)
}

/// Routes one tick's pointer input. `end_capture` ends the gesture someone already owns, as a focus loss does: the pause menu's
/// backdrop is a hit region above everything, but a drag the map (or a widget) captured before it opened would otherwise go on, so
/// the tick the menu's key block turns on ends it. The rest of that button press then reaches nobody.
#[expect(
    clippy::too_many_lines,
    reason = "gesture ownership and per-event routing form one ordered state transition"
)]
pub(super) fn route_pointer_with(
    owner: &mut GestureOwner,
    input: &ck_window::InputSnapshot,
    regions: Option<&ck_render_2d::HitRegions>,
    units: Option<ck_render_2d::ui_scale::UnitMap>,
    end_capture: bool,
    viewport: Option<(u32, u32)>,
) -> RoutedPointer {
    use crate::map_app::RoutedMapEvent as MapEvent;
    let mut routed = RoutedPointer::default();
    // In a window opened in pixels the UI's positions, hit tests and scroll amounts are in UI units; the map's events keep their points.
    let ui = |position: PointerPosition| units.map_or(position, |map| map.position(position));
    let viewport = viewport.map(|(width, height)| {
        let edge = PointerPosition {
            x: i32::try_from(i64::from(width) * 256).unwrap_or(i32::MAX),
            y: i32::try_from(i64::from(height) * 256).unwrap_or(i32::MAX),
        };
        units.map_or(edge, |map| map.position(edge))
    });
    let latest = ui(input.pointer_position.unwrap_or_default());
    if matches!(owner, GestureOwner::Nobody) && !input.pointer_held {
        *owner = GestureOwner::Idle;
    }
    if input.reset || end_capture {
        match owner {
            GestureOwner::Ui(key) => {
                routed
                    .ui
                    .push(view_event("cancel", latest, Some(key.clone())));
            }
            GestureOwner::Map => routed.map.push(MapEvent::EndDrag),
            GestureOwner::Idle | GestureOwner::Nobody => {}
        }
        if !matches!(owner, GestureOwner::Idle) {
            *owner = GestureOwner::Nobody;
        }
    } else if let GestureOwner::Ui(key) = owner
        && !regions.is_some_and(|regions| regions.contains_key(key))
    {
        routed
            .ui
            .push(view_event("cancel", latest, Some(key.clone())));
        *owner = GestureOwner::Nobody;
    }

    for event in &input.pointer_events {
        match *event {
            PointerEvent::Down(position) => {
                match owner {
                    GestureOwner::Map => routed.map.push(MapEvent::EndDrag),
                    GestureOwner::Ui(key) => {
                        routed
                            .ui
                            .push(view_event("cancel", ui(position), Some(key.clone())));
                    }
                    GestureOwner::Idle | GestureOwner::Nobody => {}
                }
                if let Some(key) = key_at(regions, ui(position), viewport) {
                    let key = key.to_owned();
                    let mut event = view_event("down", ui(position), Some(key.clone()));
                    event.tag = tag_at(regions, ui(position), viewport).map(str::to_owned);
                    routed.ui.push(event);
                    *owner = GestureOwner::Ui(key);
                } else {
                    routed.map.push(MapEvent::Pointer(*event));
                    // The UI does not own the map gesture, but tooltips need the actual left press to close unlocked panels.
                    routed.ui.push(view_event("map_down", ui(position), None));
                    *owner = GestureOwner::Map;
                }
            }
            PointerEvent::ButtonDown { button, position } => {
                let key = key_at(regions, ui(position), viewport).map(str::to_owned);
                let tag = tag_at(regions, ui(position), viewport).map(str::to_owned);
                let mut event = view_event("button_down", ui(position), key);
                event.tag = tag;
                event.button = Some(match button {
                    ck_window::PointerButton::Middle => "middle",
                    ck_window::PointerButton::Right => "right",
                });
                routed.ui.push(event);
            }
            PointerEvent::ButtonUp { button, position } => {
                let key = key_at(regions, ui(position), viewport).map(str::to_owned);
                let tag = tag_at(regions, ui(position), viewport).map(str::to_owned);
                let mut event = view_event("button_up", ui(position), key);
                event.tag = tag;
                event.button = Some(match button {
                    ck_window::PointerButton::Middle => "middle",
                    ck_window::PointerButton::Right => "right",
                });
                routed.ui.push(event);
            }
            PointerEvent::Move(position) => match owner {
                GestureOwner::Ui(key) => {
                    routed
                        .ui
                        .push(view_event("move", ui(position), Some(key.clone())));
                }
                GestureOwner::Map => routed.map.push(MapEvent::Pointer(*event)),
                GestureOwner::Idle => {
                    let key = key_at(regions, ui(position), viewport).map(str::to_owned);
                    routed
                        .ui
                        .push(view_event("move", ui(position), key.clone()));
                    if key.is_none() {
                        routed.map.push(MapEvent::Pointer(*event));
                    }
                }
                GestureOwner::Nobody => {}
            },
            PointerEvent::Up(position) => {
                match owner {
                    GestureOwner::Ui(key) => {
                        routed
                            .ui
                            .push(view_event("up", ui(position), Some(key.clone())));
                    }
                    GestureOwner::Map => {
                        routed.map.push(MapEvent::Pointer(*event));
                        routed.map_releases.push((routed.ui.len(), ui(position)));
                    }
                    GestureOwner::Idle | GestureOwner::Nobody => {}
                }
                if matches!(owner, GestureOwner::Ui(_) | GestureOwner::Map) {
                    *owner = GestureOwner::Idle;
                }
            }
            PointerEvent::Scroll {
                position,
                amount,
                unit,
            } => {
                let key = match owner {
                    GestureOwner::Ui(key) => Some(key.clone()),
                    GestureOwner::Idle | GestureOwner::Map | GestureOwner::Nobody => {
                        key_at(regions, ui(position), viewport).map(str::to_owned)
                    }
                };
                if key.is_some() {
                    let mut view = view_event("scroll", ui(position), key);
                    view.amount = Some(match (unit, units) {
                        (ScrollUnit::Points, Some(map)) => map.scroll_amount(amount),
                        _ => amount,
                    });
                    view.unit = Some(match unit {
                        ScrollUnit::Lines => "lines",
                        ScrollUnit::Points => "points",
                    });
                    routed.ui.push(view);
                } else if !matches!(owner, GestureOwner::Ui(_)) {
                    routed.map.push(MapEvent::Pointer(*event));
                }
            }
        }
    }

    if input.pointer_overflow {
        match owner {
            GestureOwner::Ui(key) if input.pointer_held => {
                if let Some(position) = input.pointer_position {
                    routed
                        .ui
                        .push(view_event("move", ui(position), Some(key.clone())));
                }
            }
            GestureOwner::Ui(key) => {
                routed
                    .ui
                    .push(view_event("cancel", latest, Some(key.clone())));
                *owner = GestureOwner::Nobody;
            }
            GestureOwner::Idle if input.pointer_held => *owner = GestureOwner::Nobody,
            GestureOwner::Map | GestureOwner::Idle | GestureOwner::Nobody => {}
        }
    } else if matches!(owner, GestureOwner::Idle) && input.pointer_held {
        // A held button without a retained Down has no owner.
        *owner = GestureOwner::Nobody;
    }
    if matches!(owner, GestureOwner::Nobody) && !input.pointer_held {
        *owner = GestureOwner::Idle;
    }
    // Each event says whether it lay inside one of its key's published rectangles, decided here, once, against the very regions this
    // tick routed with: the widget never recomputes geometry against a frame the player was not pointing at.
    for event in &mut routed.ui {
        event.inside = viewport.is_none_or(|view| in_view(event.position, view))
            && event
                .key
                .as_deref()
                .zip(regions)
                .is_some_and(|(key, regions)| regions.key_contains(key, event.position));
    }
    routed
}

pub(super) fn key_at(
    regions: Option<&ck_render_2d::HitRegions>,
    position: PointerPosition,
    viewport: Option<PointerPosition>,
) -> Option<&str> {
    if viewport.is_some_and(|view| !in_view(position, view)) {
        return None;
    }
    regions.and_then(|regions| regions.key_at(position))
}

/// The tag of the region [`key_at`] finds (see `render.set_hit_tag`): which drawing of the key a button event was aimed at.
fn tag_at(
    regions: Option<&ck_render_2d::HitRegions>,
    position: PointerPosition,
    viewport: Option<PointerPosition>,
) -> Option<&str> {
    if viewport.is_some_and(|view| !in_view(position, view)) {
        return None;
    }
    regions.and_then(|regions| regions.tag_at(position))
}

fn in_view(position: PointerPosition, viewport: PointerPosition) -> bool {
    i64::from(position.x) >= 0
        && i64::from(position.y) >= 0
        && position.x < viewport.x
        && position.y < viewport.y
}
