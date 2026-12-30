//! Render-owner ledger for uploaded native texture revisions.
//!
//! Upload completion, service commitment, frame-boundary adoption and native reclamation are
//! separate transitions. A revision remains owned until its upload and every exact frame reader
//! have completion proofs.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    hash::Hash,
    marker::PhantomData,
    sync::atomic::AtomicU64,
};

use crate::{
    Error,
    bindless::{ResidencySet, ResourceSlots, ResourceTables},
    hash::{FrameMap, FrameSet},
    textures::{
        Completed, FrameCompletion, NativeTexture, PreparedTexture, Proof, TextureOwner,
        TextureStats, TextureWakes, UploadPort,
    },
};

const RELEASES_PER_CALL: usize = 256;
static NEXT_LEDGER_ID: AtomicU64 = AtomicU64::new(1);

/// Admission limits for replacement revisions and boundary adoption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerLimits {
    /// Maximum live revisions beyond one baseline per key.
    pub max_extra_revisions: usize,
    /// Maximum committed revisions adopted at one boundary.
    pub max_adoptions_per_frame: usize,
}

impl Default for LedgerLimits {
    fn default() -> Self {
        Self {
            max_extra_revisions: 1_024,
            max_adoptions_per_frame: 256,
        }
    }
}

impl LedgerLimits {
    /// Validates each limit in the supported range `1..=65536`.
    ///
    /// # Errors
    ///
    /// Returns the first field outside the supported range.
    pub fn validate(self) -> Result<Self, Error> {
        for (name, value) in [
            ("max_extra_revisions", self.max_extra_revisions),
            ("max_adoptions_per_frame", self.max_adoptions_per_frame),
        ] {
            if !(1..=65_536).contains(&value) {
                return Err(Error(format!("{name}={value} is outside 1..=65536")));
            }
        }
        Ok(self)
    }
}

/// Lifecycle state of one native revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(missing_docs, reason = "the state names are the lifecycle contract")]
pub enum RevisionState {
    InFlight,
    Prepared,
    Committed,
    Active,
    Retired,
}

/// Refusal from the ledger's only upload-admission path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfferRefusal {
    /// The key is retiring; the upload and its CPU reservation have been dropped.
    KeyRetiring,
    /// The caller violated the reserved room contract or reused a live identity.
    Protocol(String),
}

/// An invalid ledger operation or native frame-reader failure.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(missing_docs, reason = "variant payloads are transition diagnostics")]
pub enum LedgerError {
    /// The key/revision pair is not live in this ledger.
    UnknownRevision,
    /// The operation requires a different revision state.
    InvalidState {
        state: RevisionState,
        operation: &'static str,
    },
    /// The one-building/one-submitted-ticket bound is occupied.
    TicketBusy,
    /// Shutdown started or a GPU failure was latched.
    Ended,
    /// [`TextureLedger::set_spare_limit`] was called a second time, or after the first [`TextureLedger::begin_frame`].
    SpareLimitFixed,
    /// Native command preparation failed.
    Native(String),
}

/// Bounded keyed notifications produced by [`TextureLedger::pump`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(missing_docs, reason = "variant fields are keyed event payloads")]
pub enum LedgerEvent<K> {
    /// An upload is ready for the service's compare-and-commit.
    Prepared { key: K, revision: u64 },
    /// One upload failed; the failure does not poison other revisions.
    UploadFailed {
        key: K,
        revision: u64,
        reason: String,
    },
    /// The upload of the key marked by [`TextureLedger::set_compat_key`] failed (a resource error, such as the texture
    /// budget). It accompanies the ordinary [`UploadFailed`](Self::UploadFailed) of the same failure, which the driver
    /// relays to the service: two observations of one failure, so neither consumer can take the other's. A failure of a key
    /// that is no longer marked produces only the ordinary event.
    CompatUploadFailed { key: K, reason: String },
    /// A store or frame completion failed; emitted at most once.
    GpuFailure { message: String },
    /// All revisions of a retiring key were released.
    KeyRetired { key: K },
}

/// A deliberate defect of the ticket-map reuse, switched on by [`TextureLedger::test_spare_fault`] so the checks that prove the reuse
/// can show they fail without it (their negative controls, CK-148).
///
/// Compiled only with the `spare-faults` feature, which only the textures probe enables (through a dev-dependency of this crate on
/// itself): a normal build has no such defect to switch on, and its ledger always enforces the setup-only limit, the clearing of a
/// returned map and the retention bound.
#[cfg(feature = "spare-faults")]
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpareFault {
    /// A returned map is kept without being cleared.
    SkipClear,
    /// A returned map is kept whatever it held, ignoring the spare limit.
    KeepOversized,
    /// The maps of a ticket dropped without an ending are not returned (only explicit endings return them).
    ExplicitOnly,
    /// [`TextureLedger::set_spare_limit`] always applies, so it can lower the limit after a spare has warmed.
    AlwaysApply,
}

/// The deliberate defects switched on. Without the `spare-faults` feature there is no state to hold them and [`faults`] is a constant
/// with none on.
#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent deliberate defects, each switched on by its own negative control"
)]
struct Faults {
    skip_clear: bool,
    keep_oversized: bool,
    explicit_only: bool,
    always_apply: bool,
}

impl Faults {
    const NONE: Self = Self {
        skip_clear: false,
        keep_oversized: false,
        explicit_only: false,
        always_apply: false,
    };
}

#[cfg(feature = "spare-faults")]
fn faults<K>(state: &LedgerState<K>) -> Faults {
    state.faults
}

#[cfg(not(feature = "spare-faults"))]
const fn faults<K>(_state: &LedgerState<K>) -> Faults {
    Faults::NONE
}

/// Bounded aggregate ledger and upload-store diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "aggregate counters are named by their fields")]
pub struct LedgerStats {
    pub in_flight: usize,
    pub prepared: usize,
    pub committed_waiting_for_boundary: usize,
    pub active: usize,
    pub retired: usize,
    pub baseline_charges: usize,
    pub extra_revisions: usize,
    pub extra_revisions_peak: usize,
    pub refused_key_retiring: u64,
    pub refused_protocol: u64,
    pub adoptions_last_boundary: usize,
    pub adoptions_peak_boundary: usize,
    pub adoptions_total: u64,
    pub first_adopted_ns: u64,
    pub last_adopted_ns: u64,
    pub live_pins: usize,
    pub tickets_building: usize,
    pub tickets_submitting: usize,
    pub tickets_submitted_pending: usize,
    pub tickets_uncertain: usize,
    pub releases: u64,
    /// The revision held for the presenter as the last compatibility image it drew (0: none).
    pub compat_held_revision: u64,
    pub residency_changes_last_pass: usize,
    pub residency_commits_last_pass: usize,
    /// The entries held by the ticket maps the ledger keeps for reuse (always 0: a map is cleared before it is kept).
    pub spare_ticket_entries: usize,
    /// The summed capacity of those maps.
    pub spare_ticket_capacity: usize,
    pub upload: TextureStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RevisionId<K> {
    key: K,
    revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RevisionKey<K>(RevisionId<K>);

struct Revision<K> {
    id: RevisionId<K>,
    sequence: u64,
    state: RevisionState,
    extra: bool,
    pins: usize,
    release_queued: bool,
    native_slot: Option<u32>,
    texture: Option<PreparedTexture<RevisionKey<K>>>,
}

struct BindlessLedger {
    residency: ResidencySet,
    slots: ResourceSlots,
    checker: Option<*mut std::ffi::c_void>,
    checker_owner: Option<NativeTexture>,
    tables: ResourceTables,
    table_bytes: u64,
    checker_resource_id: Option<u64>,
}

impl BindlessLedger {
    fn commit(&mut self) {
        self.residency.commit();
    }
}

struct KeyRevisions<K> {
    revisions: FrameMap<u64, Revision<K>>,
    baseline: Option<u64>,
    active: Option<u64>,
    retiring: bool,
}

struct PendingTicket<K> {
    pins: Vec<RevisionId<K>>,
    table_version: Option<usize>,
    completion: FrameCompletion,
}
struct UncertainTicket<K> {
    _pins: Vec<RevisionId<K>>,
    _table_version: Option<usize>,
    _completion: Option<FrameCompletion>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent lifecycle facts are observed together for shutdown proof"
)]
struct LedgerState<K> {
    keys: FrameMap<K, KeyRevisions<K>>,
    completed_pending: VecDeque<Completed<RevisionKey<K>>>,
    committed: VecDeque<RevisionId<K>>,
    release_candidates: VecDeque<RevisionId<K>>,
    events: VecDeque<LedgerEvent<K>>,
    sequence: u64,
    extra_charges: usize,
    baseline_charges: usize,
    extra_peak: usize,
    refused_key_retiring: u64,
    refused_protocol: u64,
    adoptions_last: usize,
    adoptions_peak: usize,
    /// Revisions adopted over the ledger's life, and when the first and the latest boundary that adopted any ran
    /// (`CLOCK_UPTIME_RAW` nanoseconds): the moments a texture became ready on the render thread.
    adoptions_total: u64,
    first_adopted_ns: u64,
    last_adopted_ns: u64,
    live_pins: usize,
    table_pins: [usize; 2],
    building: bool,
    submitting: bool,
    pending: Option<PendingTicket<K>>,
    uncertain: Vec<UncertainTicket<K>>,
    failure_latched: bool,
    failure_event_emitted: bool,
    ending: bool,
    releases: u64,
    /// The one key whose upload failure is also the presenter's (the current frame's compatibility key).
    compat_key: Option<K>,
    /// The one revision held for the presenter as the last compatibility image it drew: a pin that outlives the key's
    /// retirement and the adoption of newer revisions, so that image stays resolvable until a newer one is drawn.
    compat_hold: Option<RevisionId<K>>,
    residency_changes_last_pass: usize,
    residency_commits_last_pass: usize,
    /// The most entries a ticket's map may have held for the ledger to keep it for the next ticket (CK-148). Fixed at setup.
    spare_limit: usize,
    /// Whether [`TextureLedger::set_spare_limit`] has been applied.
    spare_limit_set: bool,
    /// Whether [`TextureLedger::begin_frame`] has been called, whether or not it succeeded.
    frames_begun: bool,
    /// The defects a negative control switched on (tests only; compiled with the `spare-faults` feature).
    #[cfg(feature = "spare-faults")]
    faults: Faults,
    /// The kept, empty `resolved` map of the last ticket, with its capacity.
    spare_resolved: Option<FrameMap<K, Option<u64>>>,
    /// The kept, empty `pinned` set of the last ticket, with its capacity.
    spare_pinned: Option<FrameSet<RevisionId<K>>>,
}

impl<K> Default for LedgerState<K> {
    fn default() -> Self {
        Self {
            keys: FrameMap::default(),
            completed_pending: VecDeque::new(),
            committed: VecDeque::new(),
            release_candidates: VecDeque::new(),
            events: VecDeque::new(),
            sequence: 0,
            extra_charges: 0,
            baseline_charges: 0,
            extra_peak: 0,
            refused_key_retiring: 0,
            refused_protocol: 0,
            adoptions_last: 0,
            adoptions_peak: 0,
            adoptions_total: 0,
            first_adopted_ns: 0,
            last_adopted_ns: 0,
            live_pins: 0,
            table_pins: [0; 2],
            building: false,
            submitting: false,
            pending: None,
            uncertain: Vec::new(),
            failure_latched: false,
            failure_event_emitted: false,
            ending: false,
            releases: 0,
            compat_key: None,
            compat_hold: None,
            residency_changes_last_pass: 0,
            residency_commits_last_pass: 0,
            spare_limit: 0,
            spare_limit_set: false,
            frames_begun: false,
            #[cfg(feature = "spare-faults")]
            faults: Faults::NONE,
            spare_resolved: None,
            spare_pinned: None,
        }
    }
}

/// The unique render-owner ledger for an upload store and its native revisions.
///
/// It is `Send`, not `Sync` or `Clone`; all owner operations are serialized on its render thread.
pub struct TextureLedger<K: Copy + Eq + Hash + Send + 'static> {
    port: UploadPort<RevisionKey<K>>,
    owner: RefCell<Option<TextureOwner<RevisionKey<K>>>>,
    state: RefCell<LedgerState<K>>,
    bindless: RefCell<Option<BindlessLedger>>,
    residency_budget_per_pass: usize,
    limits: LedgerLimits,
    wakes: TextureWakes,
    id: u64,
    released: Cell<bool>,
    _not_sync: PhantomData<Cell<()>>,
}

mod lifecycle;
mod operations;
mod reap;
mod ticket;

pub use self::ticket::{FrameTexture, FrameTicket};

/// Proof tying a ledger and upload-owner proof together.
pub struct LedgerProof {
    ledger_id: u64,
    store: Option<Proof>,
    complete: bool,
    reason: Option<String>,
}

impl LedgerProof {
    /// Whether every worker, upload and frame token was proven complete.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// What remained outstanding, when the proof is incomplete.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

/// Shutdown result after the non-destructive proof and release stages.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    missing_docs,
    reason = "the outcomes summarize the two-phase cleanup result"
)]
pub enum LedgerCleanup {
    Proven,
    Unproven { reason: String },
}
