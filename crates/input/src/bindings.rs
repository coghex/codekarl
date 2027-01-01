use std::{error::Error, fmt};

use super::{ALT, CONTROL, DEFAULT_ACTIONS, Key, META, SHIFT};

/// A validated physical-key binding and its required modifier prefixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub(crate) key: Key,
    pub(crate) modifiers: u8,
}

impl Binding {
    /// Returns the binding's main physical key.
    #[must_use]
    pub const fn key(self) -> Key {
        self.key
    }

    /// Returns whether Control must be held by either side.
    #[must_use]
    pub const fn requires_control(self) -> bool {
        self.modifiers & CONTROL != 0
    }

    /// Returns whether Alt must be held by either side.
    #[must_use]
    pub const fn requires_alt(self) -> bool {
        self.modifiers & ALT != 0
    }

    /// Returns whether Shift must be held by either side.
    #[must_use]
    pub const fn requires_shift(self) -> bool {
        self.modifiers & SHIFT != 0
    }

    /// Returns whether Meta must be held by either side.
    #[must_use]
    pub const fn requires_meta(self) -> bool {
        self.modifiers & META != 0
    }
}

/// One action and its immutable, validated bindings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionBindings {
    pub(crate) name: String,
    pub(crate) bindings: Vec<Binding>,
}

impl ActionBindings {
    /// The action name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The action's bindings in the order supplied by its caller.
    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }
}

/// A complete, sorted set of action bindings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bindings {
    pub(crate) actions: Vec<ActionBindings>,
}

impl Bindings {
    /// Validates explicit action entries and fills each missing design default.
    ///
    /// An explicit action with an empty list is retained and therefore unbound.
    ///
    /// # Errors
    ///
    /// Returns an error naming the action and offending entry for invalid names,
    /// duplicates, malformed bindings, or finite-limit violations.
    pub fn from_entries(
        entries: impl IntoIterator<Item = (String, Vec<String>)>,
    ) -> Result<Self, BindingsError> {
        let mut actions = DEFAULT_ACTIONS
            .iter()
            .map(|(name, values)| ActionBindings {
                name: (*name).to_owned(),
                bindings: values
                    .iter()
                    .filter_map(|value| parse_binding(value).ok())
                    .collect(),
            })
            .collect::<Vec<_>>();
        let mut seen = Vec::<String>::with_capacity(64);

        for (name, entries) in entries {
            if !valid_action_name(&name) {
                return Err(BindingsError::new(
                    &name,
                    &name,
                    "action name must match [a-z][a-z0-9_]* and be at most 32 bytes",
                ));
            }
            if seen.iter().any(|prior| prior == &name) {
                return Err(BindingsError::new(
                    &name,
                    &name,
                    "action is given more than once",
                ));
            }
            seen.push(name.clone());

            let index = if let Some(index) = actions.iter().position(|action| action.name == name) {
                index
            } else {
                if actions.len() == 64 {
                    return Err(BindingsError::new(
                        &name,
                        &name,
                        "at most 64 actions are allowed",
                    ));
                }
                actions.push(ActionBindings {
                    name: name.clone(),
                    bindings: Vec::new(),
                });
                actions.len() - 1
            };

            if entries.len() > 8 {
                return Err(BindingsError::new(
                    &name,
                    &entries[8],
                    "at most 8 bindings are allowed for one action",
                ));
            }
            let mut parsed = Vec::with_capacity(entries.len());
            for entry in entries {
                let binding = parse_binding(&entry)
                    .map_err(|reason| BindingsError::new(&name, &entry, reason))?;
                if parsed.contains(&binding) {
                    return Err(BindingsError::new(
                        &name,
                        &entry,
                        "the same binding is listed twice for this action",
                    ));
                }
                parsed.push(binding);
            }
            actions[index].bindings = parsed;
        }

        actions.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(Self { actions })
    }

    /// Returns all actions in stable alphabetical order.
    #[must_use]
    pub fn actions(&self) -> &[ActionBindings] {
        &self.actions
    }

    /// Returns one action by exact name, if present.
    #[must_use]
    pub fn action(&self, name: &str) -> Option<&ActionBindings> {
        self.actions
            .binary_search_by(|action| action.name.as_str().cmp(name))
            .ok()
            .map(|index| &self.actions[index])
    }
}

/// A binding validation error that identifies its action and input entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingsError {
    message: String,
}

impl BindingsError {
    fn new(action: &str, entry: &str, reason: &str) -> Self {
        Self {
            message: format!("action {action:?}, entry {entry:?}: {reason}"),
        }
    }
}

impl fmt::Display for BindingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for BindingsError {}

fn valid_action_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
}

fn parse_binding(entry: &str) -> Result<Binding, &'static str> {
    if entry.is_empty() {
        return Err("binding is empty");
    }
    if entry.len() > 64 {
        return Err("binding exceeds 64 bytes");
    }
    if entry.chars().any(char::is_whitespace) {
        return Err("binding contains whitespace");
    }

    let mut parts = entry.split('+').peekable();
    let mut modifiers = 0_u8;
    let mut previous_rank = 0_u8;
    let mut main = None;
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            main = Some(part);
            break;
        }
        let (rank, flag) = match part {
            "Control" => (1, CONTROL),
            "Alt" => (2, ALT),
            "Shift" => (3, SHIFT),
            "Meta" => (4, META),
            _ => return Err("unknown modifier prefix"),
        };
        if modifiers & flag != 0 {
            return Err("modifier prefix is repeated");
        }
        if rank < previous_rank {
            return Err("modifier prefixes are out of order");
        }
        modifiers |= flag;
        previous_rank = rank;
    }

    let key_name = main.ok_or("binding has no main key")?;
    let key = Key::from_name(key_name).ok_or("unknown physical key name")?;
    if modifiers != 0 && key.modifier().is_some() {
        return Err("a prefixed binding cannot use a modifier as its main key");
    }
    Ok(Binding { key, modifiers })
}
