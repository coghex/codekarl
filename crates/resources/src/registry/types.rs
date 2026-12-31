//! Public key, error, statistics, and internal lifecycle types for the texture registry.

use std::fmt;

use crate::token::{RegistryId, RegistryIdsExhausted, Token, TokenError, TokenKind};

/// Names one incarnation of a logical texture slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureKey {
    pub(super) registry: RegistryId,
    pub(super) slot: u32,
    pub(super) generation: u64,
}

impl TextureKey {
    /// The key naming `slot` at `generation` in `registry` (crate-private: the queues rebuild keys they store in parts).
    pub(crate) fn new(registry: RegistryId, slot: u32, generation: u64) -> Self {
        Self {
            registry,
            slot,
            generation,
        }
    }

    /// The registry this key belongs to.
    #[must_use]
    pub fn registry(self) -> RegistryId {
        self.registry
    }

    /// The logical slot.
    #[must_use]
    pub fn slot(self) -> u32 {
        self.slot
    }

    /// The slot's generation.
    #[must_use]
    pub fn generation(self) -> u64 {
        self.generation
    }

    /// The key a texture token names. A token is only well formed here; the registry says whether it is usable.
    ///
    /// # Errors
    ///
    /// [`HandleError::Token`] for a string that is not a token, and [`HandleError::WrongKind`] for a well-formed token
    /// of another kind.
    pub fn from_token(text: &str) -> Result<Self, HandleError> {
        let token: Token = text.parse().map_err(HandleError::Token)?;
        if token.kind != TokenKind::Texture {
            return Err(HandleError::WrongKind {
                expected: TokenKind::Texture,
                found: token.kind,
            });
        }
        Ok(Self {
            registry: token.registry,
            slot: token.slot,
            generation: token.generation,
        })
    }

    /// The key as a parsed token.
    #[must_use]
    pub fn token(self) -> Token {
        Token {
            kind: TokenKind::Texture,
            registry: self.registry,
            slot: self.slot,
            generation: self.generation,
        }
    }
}

impl fmt::Display for TextureKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.token().fmt(formatter)
    }
}

/// Why a key could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleError {
    /// A string that is not a handle token.
    Token(TokenError),
    /// A well-formed token of another kind.
    WrongKind {
        /// The kind the operation takes.
        expected: TokenKind,
        /// The kind the token has.
        found: TokenKind,
    },
    /// The key's registry is not this one.
    Foreign(TextureKey),
    /// The slot is free, retiring or reused, or the public ownership was released.
    Stale(TextureKey),
    /// The registry is closed.
    Closed,
    /// `finish_retirement` of a retiring key that `drain_retiring` has not yet handed out.
    NotDrained(TextureKey),
}

impl fmt::Display for HandleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token(error) => error.fmt(formatter),
            Self::WrongKind { expected, found } => {
                write!(
                    formatter,
                    "a {found} handle was given where a {expected} handle is needed"
                )
            }
            Self::Foreign(key) => write!(
                formatter,
                "texture handle (registry {}, slot {}, generation {}) belongs to another registry",
                key.registry, key.slot, key.generation
            ),
            Self::Stale(key) => write!(
                formatter,
                "texture handle (slot {}, generation {}) is no longer usable",
                key.slot, key.generation
            ),
            Self::Closed => formatter.write_str("the texture registry is closed"),
            Self::NotDrained(key) => write!(
                formatter,
                "texture (slot {}, generation {}) is retiring but has not been drained yet",
                key.slot, key.generation
            ),
        }
    }
}

impl std::error::Error for HandleError {}

/// Why a registry could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewError {
    /// A registry holds at least one slot.
    ZeroCapacity,
    /// Every registry identity has been issued.
    Ids(RegistryIdsExhausted),
}

impl fmt::Display for NewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroCapacity => formatter.write_str("a registry holds at least one slot"),
            Self::Ids(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for NewError {}

/// Why a texture could not be created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateError {
    /// No slot is free. Retiring and permanently retired slots count as used.
    Full {
        /// The registry's capacity.
        capacity: u32,
    },
    /// The registry is closed.
    Closed,
    /// The memory for another slot could not be reserved.
    OutOfMemory,
}

impl fmt::Display for CreateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full { capacity } => write!(formatter, "all {capacity} texture slots are in use"),
            Self::Closed => formatter.write_str("the texture registry is closed"),
            Self::OutOfMemory => formatter.write_str("no memory for another texture slot"),
        }
    }
}

impl std::error::Error for CreateError {}

/// Counters kept up to date by every transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistryStats {
    /// The registry's slot capacity.
    pub capacity: u32,
    /// Entries with public ownership or retained references.
    pub live: u32,
    /// Entries retiring: freed logically, not yet finished.
    pub retiring: u32,
    /// Slots whose generation is used up: never reused.
    pub exhausted: u32,
    /// Slots a `create` can take.
    pub free: u32,
}

/// What a registry entry's ownership is, as the service layer sees it under the registry lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lifecycle {
    /// Live: `public` is the public ownership bit, `referenced` whether a `TextureRef` exists.
    Live {
        /// Whether the public token is still held.
        public: bool,
        /// Whether a retained reference exists.
        referenced: bool,
    },
    /// Retiring: no key reaches it any more.
    Retiring,
}
