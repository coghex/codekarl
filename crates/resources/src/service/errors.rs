//! Error and refusal types for [`super::ResourceService`].

use std::fmt;

use crate::assets::AssetsError;
use crate::budget::{MAX_DECODED_BYTES, MAX_SIDE};
use crate::ledger::{BudgetKind, LedgerIdsExhausted};
use crate::limits::{LimitsError, MAX_PATH_BYTES};
use crate::pixels::CpuPixels;
use crate::registry::{HandleError, NewError, TextureKey};

use super::Mode;

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// Why a service could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceError {
    /// A limit is outside its range.
    Limits(LimitsError),
    /// The registry could not be made.
    Registry(NewError),
    /// Every ledger identity has been issued.
    Ledger(LedgerIdsExhausted),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Limits(error) => error.fmt(formatter),
            Self::Registry(error) => error.fmt(formatter),
            Self::Ledger(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ServiceError {}

/// Why a request was refused. Each message is bounded and names the reason; a refusal changes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmitError {
    /// The image is larger than the decoder's per-image limits.
    TooLarge {
        /// The requested width.
        width: u32,
        /// The requested height.
        height: u32,
    },
    /// A budget (CPU pixel bytes or metadata bytes) cannot cover the request.
    Capacity {
        /// Which budget.
        budget: BudgetKind,
        /// How much was asked.
        requested: u64,
        /// How much was available.
        available: u64,
    },
    /// No registry slot is free.
    RegistryFull,
    /// No job slot is free.
    JobsFull,
    /// The key cannot be used (stale, foreign, wrong kind, closed).
    Handle(HandleError),
    /// The resource's revision counter is at `u64::MAX`; it never wraps.
    RevisionsExhausted,
    /// The service has ended.
    Ended,
    /// The pixels' reservation was granted by another service.
    ForeignReservation,
    /// No assets root is configured, so no file can be loaded.
    NoAssets,
    /// The name is longer than [`MAX_PATH_BYTES`] bytes.
    PathTooLong {
        /// Its length in bytes.
        bytes: usize,
    },
    /// The name breaks the rules for names ([`crate::Assets::check_name`]): the message is that error's, unchanged.
    Name(String),
    /// A reload of a texture that was not loaded from a file (CPU sources use `replace_pixels`).
    NotAFileSource,
    /// A replacement of the pixels of a texture that was loaded from a file (those use `reload`).
    NotACpuSource,
}

/// Which shared resource limit refused a synchronously decoded legacy image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyBudget {
    /// Decoded CPU pixels.
    CpuPixelBytes,
    /// Live texture registry slots.
    RegistrySlots,
    /// Resource metadata.
    MetadataBytes,
}

impl fmt::Display for LegacyBudget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CpuPixelBytes => "CPU pixel bytes",
            Self::RegistrySlots => "registry slots",
            Self::MetadataBytes => "metadata bytes",
        })
    }
}

/// The result of synchronously decoding and admitting a legacy image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decoded {
    /// The resource's public key. The caller may retain an internal reference, then release this ownership.
    pub key: TextureKey,
    /// The decoded image width.
    pub width: u32,
    /// The decoded image height.
    pub height: u32,
}

/// Why a synchronous legacy image could not be admitted.
#[derive(Debug)]
pub enum LegacyAdmitError {
    /// Opening or decoding failed with the usual assets error and message.
    Assets(AssetsError),
    /// A shared CPU, registry-slot or metadata budget could not cover the admission.
    Budget {
        /// The shared budget that refused.
        budget: LegacyBudget,
        /// The requested amount.
        requested: u64,
        /// The amount available.
        available: u64,
    },
    /// The service ended before the resource could be admitted.
    Ended,
    /// This synchronous admission is not available in the named mode.
    Mode(Mode),
    /// The service has no configured assets root.
    NoAssets,
}

impl fmt::Display for LegacyAdmitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Assets(error) => error.fmt(formatter),
            Self::Budget {
                budget,
                requested,
                available,
            } => write!(
                formatter,
                "not enough shared {budget}: {requested} needed, {available} available"
            ),
            Self::Ended => formatter.write_str("the resource service has ended"),
            Self::Mode(mode) => write!(
                formatter,
                "synchronous decoded-image admission is unavailable in {mode:?} mode"
            ),
            Self::NoAssets => formatter.write_str("no assets directory is configured"),
        }
    }
}

impl std::error::Error for LegacyAdmitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Assets(error) => Some(error),
            _ => None,
        }
    }
}

impl fmt::Display for AdmitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { width, height } => write!(
                formatter,
                "a {width}x{height} image exceeds the per-image limits ({MAX_SIDE} pixels a side, {MAX_DECODED_BYTES} bytes)"
            ),
            Self::Capacity {
                budget,
                requested,
                available,
            } => write!(
                formatter,
                "not enough {budget}: {requested} needed, {available} available"
            ),
            Self::RegistryFull => formatter.write_str("every texture slot is in use"),
            Self::JobsFull => formatter.write_str("every job slot is in use"),
            Self::Handle(error) => error.fmt(formatter),
            Self::RevisionsExhausted => {
                formatter.write_str("the texture has used every revision number")
            }
            Self::Ended => formatter.write_str("the resource service has ended"),
            Self::ForeignReservation => {
                formatter.write_str("the pixels' reservation belongs to another resource service")
            }
            Self::NoAssets => formatter.write_str("no assets directory is configured"),
            Self::PathTooLong { bytes } => write!(
                formatter,
                "the image name is {bytes} bytes long; at most {MAX_PATH_BYTES} are allowed"
            ),
            Self::Name(message) => formatter.write_str(message),
            Self::NotAFileSource => formatter
                .write_str("the texture was not loaded from a file; replace its pixels instead"),
            Self::NotACpuSource => {
                formatter.write_str("the texture was loaded from a file; reload it instead")
            }
        }
    }
}

impl std::error::Error for AdmitError {}

/// A refused admission: the reason, and the caller's pixels (with their own reservation) handed back.
pub struct Refused<P> {
    /// Why.
    pub error: AdmitError,
    /// What the caller passed in, unchanged.
    pub pixels: P,
}

impl<P> fmt::Debug for Refused<P> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Refused").field(&self.error).finish()
    }
}

impl<P> fmt::Display for Refused<P> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(formatter)
    }
}

impl<P> std::error::Error for Refused<P> {}

pub(super) fn refused(error: AdmitError, pixels: CpuPixels) -> Refused<CpuPixels> {
    Refused { error, pixels }
}

/// A refusal that hands back the pixels still waiting in `source`: they are taken out of it only when a call
/// succeeds, so on every refusal they are still there.
pub(super) fn give_back(error: AdmitError, source: &mut Option<CpuPixels>) -> Refused<CpuPixels> {
    match source.take() {
        Some(pixels) => Refused { error, pixels },
        None => unreachable!("the pixels leave `source` only when the admission succeeds"),
    }
}
