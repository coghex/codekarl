//! Per-resource state machine records and lock-deferred discards.

use std::sync::Arc;
#[cfg(test)]
use std::sync::Weak;

use crate::ledger::{BudgetKind, Ledger, Reservation};
use crate::limits::MAX_ERROR_BYTES;
use crate::pixels::{CpuPixels, PixelRevision};

#[cfg(test)]
use super::core::{Shared, Stage};
use super::jobs::{ErrorText, ResourceError, ShownRevision, StatusState, TextureStatus};

// ---------------------------------------------------------------------------------------------
// Per-resource state
// ---------------------------------------------------------------------------------------------

/// A job slot and its metadata charge: they pay for a request from its admission until its job completes.
pub(super) struct Ticket {
    pub(super) _slot: Reservation,
    /// Marks the point between the two returns (tests only: the order of the fields is the order of the drops).
    #[cfg(test)]
    pub(super) _between: SlotReturned,
    pub(super) _metadata: Reservation,
}

/// Reports that the ticket's slot has been returned and its metadata charge has not (tests only).
#[cfg(test)]
pub(super) struct SlotReturned(pub(super) Weak<Shared>);

#[cfg(test)]
impl Drop for SlotReturned {
    fn drop(&mut self) {
        if let Some(shared) = self.0.upgrade() {
            shared.hook_call(Stage::SlotReturned, None);
        }
    }
}

/// Where a request's pixels come from.
pub(super) enum Source {
    /// A Rust buffer, already reserved and allocated by the caller.
    Pixels(CpuPixels),
    /// The resource's file (its name is in [`ResourceState`]): opened and decoded by the job.
    File,
}

/// A request waiting for a job: the next revision's source.
pub(super) struct Request {
    pub(super) revision: u64,
    pub(super) source: Source,
    pub(super) ticket: Ticket,
    /// The place in admission order the request holds: file and CPU requests wait in separate queues, and the older
    /// head goes first. A request replaced in place keeps its predecessor's.
    pub(super) stamp: u64,
}

/// The file a resource is loaded from: its name, charged to metadata while the resource lives.
pub(super) struct FileSource {
    pub(super) name: Arc<str>,
    pub(super) _charge: Reservation,
}

/// A revision with its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sized {
    pub(super) revision: u64,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// What kind of failure an error records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ErrorKind {
    Job,
    Upload,
}

impl ErrorKind {
    /// The text stored when the charge for the real one is refused: no allocation.
    pub(super) fn fixed(self) -> &'static str {
        match self {
            Self::Job => "the job failed (the error text was not stored: no metadata budget)",
            Self::Upload => "the upload failed (the error text was not stored: no metadata budget)",
        }
    }
}

pub(super) enum Text {
    Stored {
        text: Arc<str>,
        _charge: Reservation,
    },
    Fixed(&'static str),
}

/// The last error of a resource, with the revision that failed.
pub(super) struct StoredError {
    pub(super) revision: u64,
    pub(super) text: Text,
}

/// The per-resource state a [`crate::TextureRegistry`] entry holds. Opaque: read it through [`TextureStatus`].
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one resource: headless, and three of its retirement"
)]
pub struct ResourceState {
    pub(super) headless: bool,
    pub(super) requested: u64,
    pub(super) queued: Option<Request>,
    pub(super) executing: Option<u64>,
    pub(super) waiting: Option<Arc<PixelRevision>>,
    pub(super) taken: Option<Sized>,
    pub(super) committed: Option<Sized>,
    pub(super) shown: Option<Sized>,
    pub(super) error: Option<StoredError>,
    pub(super) backend_retired: bool,
    pub(super) discard: bool,
    /// Set while the key is in the service's finishing queue (retirement started, not finished).
    pub(super) in_finishing: bool,
    /// The file the resource is loaded from, if it is a file resource.
    pub(super) file: Option<FileSource>,
    pub(super) _charge: Reservation,
}

#[cfg(test)]
impl Drop for ResourceState {
    fn drop(&mut self) {
        crate::lockdebug::dropped_value();
    }
}

impl ResourceState {
    pub(super) fn new(charge: Reservation, headless: bool) -> Self {
        Self {
            headless,
            requested: 1,
            queued: None,
            executing: None,
            waiting: None,
            taken: None,
            committed: None,
            shown: None,
            error: None,
            backend_retired: false,
            discard: false,
            in_finishing: false,
            file: None,
            _charge: charge,
        }
    }

    pub(super) fn status(&self) -> TextureStatus {
        let error = self.error.as_ref().map(|error| ResourceError {
            revision: error.revision,
            text: match &error.text {
                Text::Stored { text, .. } => ErrorText::Stored(Arc::clone(text)),
                Text::Fixed(text) => ErrorText::Fixed(text),
            },
        });
        let state = if let Some(shown) = self.shown {
            let _ = shown;
            if self.headless {
                StatusState::CpuReady
            } else {
                StatusState::Ready
            }
        } else if self.committed.is_some() {
            StatusState::Uploading
        } else if self
            .error
            .as_ref()
            .is_some_and(|e| e.revision == self.requested)
        {
            StatusState::Failed
        } else if self.executing.is_some() {
            StatusState::Decoding
        } else if self.queued.is_some() {
            StatusState::Pending
        } else if self.waiting.is_some() || self.taken.is_some() {
            StatusState::Uploading
        } else {
            // Nothing is queued, executing or with the backend: the request has no work in flight.
            StatusState::Pending
        };
        TextureStatus {
            state,
            requested: self.requested,
            committed: self.committed.map(|c| c.revision),
            shown: self.shown.map(|s| ShownRevision {
                revision: s.revision,
                width: s.width,
                height: s.height,
            }),
            error,
        }
    }

    /// Records a failure of the current revision: truncated at a UTF-8 boundary, charged to metadata while stored; if
    /// the charge is refused, a fixed text is stored instead. The older error moves to `discards`.
    pub(super) fn record_error(
        &mut self,
        ledger: &Arc<Ledger>,
        revision: u64,
        kind: ErrorKind,
        message: String,
        discards: &mut Discards,
    ) {
        let text = truncate(&message, MAX_ERROR_BYTES);
        let stored = match ledger.reserve(BudgetKind::MetadataBytes, text.len() as u64) {
            Ok(charge) => Text::Stored {
                text: Arc::from(text),
                _charge: charge,
            },
            Err(_) => Text::Fixed(kind.fixed()),
        };
        discards.strings.push(message);
        if let Some(old) = self.error.replace(StoredError {
            revision,
            text: stored,
        }) {
            discards.errors.push(old);
        }
    }

    /// Makes `revision` the shown one; an error older than it is cleared (moved to `discards`).
    pub(super) fn show(&mut self, revision: Sized, discards: &mut Discards) {
        self.shown = Some(revision);
        if self
            .error
            .as_ref()
            .is_some_and(|error| error.revision < revision.revision)
            && let Some(old) = self.error.take()
        {
            discards.errors.push(old);
        }
    }
}

/// `text` cut at a UTF-8 boundary to at most `max` bytes.
pub(super) fn truncate(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Everything a call wants dropped once the locks are released.
#[derive(Default)]
pub(super) struct Discards {
    pub(super) requests: Vec<Request>,
    pub(super) pixels: Vec<CpuPixels>,
    pub(super) revisions: Vec<Arc<PixelRevision>>,
    pub(super) states: Vec<ResourceState>,
    pub(super) errors: Vec<StoredError>,
    pub(super) strings: Vec<String>,
}
