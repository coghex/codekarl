use super::{ALT, CONTROL, KEY_COUNT, META, SHIFT};

/// A physical keyboard position in the supported W3C UI Events `code` set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Key {
    /// The physical A position.
    KeyA,
    /// The physical B position.
    KeyB,
    /// The physical C position.
    KeyC,
    /// The physical D position.
    KeyD,
    /// The physical E position.
    KeyE,
    /// The physical F position.
    KeyF,
    /// The physical G position.
    KeyG,
    /// The physical H position.
    KeyH,
    /// The physical I position.
    KeyI,
    /// The physical J position.
    KeyJ,
    /// The physical K position.
    KeyK,
    /// The physical L position.
    KeyL,
    /// The physical M position.
    KeyM,
    /// The physical N position.
    KeyN,
    /// The physical O position.
    KeyO,
    /// The physical P position.
    KeyP,
    /// The physical Q position.
    KeyQ,
    /// The physical R position.
    KeyR,
    /// The physical S position.
    KeyS,
    /// The physical T position.
    KeyT,
    /// The physical U position.
    KeyU,
    /// The physical V position.
    KeyV,
    /// The physical W position.
    KeyW,
    /// The physical X position.
    KeyX,
    /// The physical Y position.
    KeyY,
    /// The physical Z position.
    KeyZ,
    /// The physical 0 position.
    Digit0,
    /// The physical 1 position.
    Digit1,
    /// The physical 2 position.
    Digit2,
    /// The physical 3 position.
    Digit3,
    /// The physical 4 position.
    Digit4,
    /// The physical 5 position.
    Digit5,
    /// The physical 6 position.
    Digit6,
    /// The physical 7 position.
    Digit7,
    /// The physical 8 position.
    Digit8,
    /// The physical 9 position.
    Digit9,
    /// The F1 key.
    F1,
    /// The F2 key.
    F2,
    /// The F3 key.
    F3,
    /// The F4 key.
    F4,
    /// The F5 key.
    F5,
    /// The F6 key.
    F6,
    /// The F7 key.
    F7,
    /// The F8 key.
    F8,
    /// The F9 key.
    F9,
    /// The F10 key.
    F10,
    /// The F11 key.
    F11,
    /// The F12 key.
    F12,
    /// The up arrow key.
    ArrowUp,
    /// The down arrow key.
    ArrowDown,
    /// The left arrow key.
    ArrowLeft,
    /// The right arrow key.
    ArrowRight,
    /// The Escape key.
    Escape,
    /// The space bar.
    Space,
    /// The Enter key.
    Enter,
    /// The Tab key.
    Tab,
    /// The Backspace key.
    Backspace,
    /// The Delete key.
    Delete,
    /// The Home key.
    Home,
    /// The End key.
    End,
    /// The `PageUp` key.
    PageUp,
    /// The `PageDown` key.
    PageDown,
    /// The minus position.
    Minus,
    /// The equal position.
    Equal,
    /// The left bracket position.
    BracketLeft,
    /// The right bracket position.
    BracketRight,
    /// The backslash position.
    Backslash,
    /// The semicolon position.
    Semicolon,
    /// The quote position.
    Quote,
    /// The comma position.
    Comma,
    /// The period position.
    Period,
    /// The slash position.
    Slash,
    /// The backquote position.
    Backquote,
    /// The left Shift key.
    ShiftLeft,
    /// The right Shift key.
    ShiftRight,
    /// The left Control key.
    ControlLeft,
    /// The right Control key.
    ControlRight,
    /// The left Alt key.
    AltLeft,
    /// The right Alt key.
    AltRight,
    /// The left Meta key.
    MetaLeft,
    /// The right Meta key.
    MetaRight,
}

impl Key {
    /// Every supported key exactly once, in stable bitset-index order.
    pub const ALL: [Self; KEY_COUNT] = [
        Self::KeyA,
        Self::KeyB,
        Self::KeyC,
        Self::KeyD,
        Self::KeyE,
        Self::KeyF,
        Self::KeyG,
        Self::KeyH,
        Self::KeyI,
        Self::KeyJ,
        Self::KeyK,
        Self::KeyL,
        Self::KeyM,
        Self::KeyN,
        Self::KeyO,
        Self::KeyP,
        Self::KeyQ,
        Self::KeyR,
        Self::KeyS,
        Self::KeyT,
        Self::KeyU,
        Self::KeyV,
        Self::KeyW,
        Self::KeyX,
        Self::KeyY,
        Self::KeyZ,
        Self::Digit0,
        Self::Digit1,
        Self::Digit2,
        Self::Digit3,
        Self::Digit4,
        Self::Digit5,
        Self::Digit6,
        Self::Digit7,
        Self::Digit8,
        Self::Digit9,
        Self::F1,
        Self::F2,
        Self::F3,
        Self::F4,
        Self::F5,
        Self::F6,
        Self::F7,
        Self::F8,
        Self::F9,
        Self::F10,
        Self::F11,
        Self::F12,
        Self::ArrowUp,
        Self::ArrowDown,
        Self::ArrowLeft,
        Self::ArrowRight,
        Self::Escape,
        Self::Space,
        Self::Enter,
        Self::Tab,
        Self::Backspace,
        Self::Delete,
        Self::Home,
        Self::End,
        Self::PageUp,
        Self::PageDown,
        Self::Minus,
        Self::Equal,
        Self::BracketLeft,
        Self::BracketRight,
        Self::Backslash,
        Self::Semicolon,
        Self::Quote,
        Self::Comma,
        Self::Period,
        Self::Slash,
        Self::Backquote,
        Self::ShiftLeft,
        Self::ShiftRight,
        Self::ControlLeft,
        Self::ControlRight,
        Self::AltLeft,
        Self::AltRight,
        Self::MetaLeft,
        Self::MetaRight,
    ];

    /// Returns this key's exact W3C `code` name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::KeyA => "KeyA",
            Self::KeyB => "KeyB",
            Self::KeyC => "KeyC",
            Self::KeyD => "KeyD",
            Self::KeyE => "KeyE",
            Self::KeyF => "KeyF",
            Self::KeyG => "KeyG",
            Self::KeyH => "KeyH",
            Self::KeyI => "KeyI",
            Self::KeyJ => "KeyJ",
            Self::KeyK => "KeyK",
            Self::KeyL => "KeyL",
            Self::KeyM => "KeyM",
            Self::KeyN => "KeyN",
            Self::KeyO => "KeyO",
            Self::KeyP => "KeyP",
            Self::KeyQ => "KeyQ",
            Self::KeyR => "KeyR",
            Self::KeyS => "KeyS",
            Self::KeyT => "KeyT",
            Self::KeyU => "KeyU",
            Self::KeyV => "KeyV",
            Self::KeyW => "KeyW",
            Self::KeyX => "KeyX",
            Self::KeyY => "KeyY",
            Self::KeyZ => "KeyZ",
            Self::Digit0 => "Digit0",
            Self::Digit1 => "Digit1",
            Self::Digit2 => "Digit2",
            Self::Digit3 => "Digit3",
            Self::Digit4 => "Digit4",
            Self::Digit5 => "Digit5",
            Self::Digit6 => "Digit6",
            Self::Digit7 => "Digit7",
            Self::Digit8 => "Digit8",
            Self::Digit9 => "Digit9",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
            Self::ArrowUp => "ArrowUp",
            Self::ArrowDown => "ArrowDown",
            Self::ArrowLeft => "ArrowLeft",
            Self::ArrowRight => "ArrowRight",
            Self::Escape => "Escape",
            Self::Space => "Space",
            Self::Enter => "Enter",
            Self::Tab => "Tab",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PageUp",
            Self::PageDown => "PageDown",
            Self::Minus => "Minus",
            Self::Equal => "Equal",
            Self::BracketLeft => "BracketLeft",
            Self::BracketRight => "BracketRight",
            Self::Backslash => "Backslash",
            Self::Semicolon => "Semicolon",
            Self::Quote => "Quote",
            Self::Comma => "Comma",
            Self::Period => "Period",
            Self::Slash => "Slash",
            Self::Backquote => "Backquote",
            Self::ShiftLeft => "ShiftLeft",
            Self::ShiftRight => "ShiftRight",
            Self::ControlLeft => "ControlLeft",
            Self::ControlRight => "ControlRight",
            Self::AltLeft => "AltLeft",
            Self::AltRight => "AltRight",
            Self::MetaLeft => "MetaLeft",
            Self::MetaRight => "MetaRight",
        }
    }

    /// Parses an exact, case-sensitive W3C `code` name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.name() == name)
    }

    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    pub(crate) const fn modifier(self) -> Option<u8> {
        match self {
            Self::ControlLeft | Self::ControlRight => Some(CONTROL),
            Self::AltLeft | Self::AltRight => Some(ALT),
            Self::ShiftLeft | Self::ShiftRight => Some(SHIFT),
            Self::MetaLeft | Self::MetaRight => Some(META),
            _ => None,
        }
    }
}
