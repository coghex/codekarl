use super::*;

fn make_bindings(entries: &[(&str, &[&str])]) -> Result<Bindings, BindingsError> {
    Bindings::from_entries(entries.iter().map(|(action, bindings)| {
        (
            (*action).to_owned(),
            bindings
                .iter()
                .map(|binding| (*binding).to_owned())
                .collect(),
        )
    }))
}

fn bindings(entries: &[(&str, &[&str])]) -> Bindings {
    make_bindings(entries).unwrap_or_else(|error| panic!("valid binding fixture: {error}"))
}

fn point(x: i32, y: i32) -> PointerPosition {
    PointerPosition { x, y }
}

fn action<'a>(snapshot: &'a InputSnapshot, name: &str) -> &'a ActionSnapshot {
    snapshot
        .actions
        .iter()
        .find(|state| state.name == name)
        .unwrap_or_else(|| panic!("missing action {name:?}"))
}

// ---------------------------------------------------------------------------------------------
// resync (CK-121): the final key states and the loss latches of a native layer that discarded ordered detail
// ---------------------------------------------------------------------------------------------

fn states(held: &[Key], pressed: &[Key], released: &[Key]) -> KeyStates {
    let mut states = KeyStates::new();
    for key in held {
        states.set_held(*key);
    }
    for key in pressed {
        states.set_pressed(*key);
    }
    for key in released {
        states.set_released(*key);
    }
    states
}

fn defaults() -> Mapper {
    Mapper::new(bindings(&[]))
}

mod bindings_and_mapper;
mod pointer;
mod resync;
mod typed_and_capture;
