//! C-ABI structs, constants and `extern "C"` declarations for the native Metal presenter.

use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::atomic::AtomicI32;

use crate::batch::Batch;
use crate::map::NativeMap;
use crate::quad::{MetalFilter, MetalQuad};

/// The native core (`CKPrCore`): every GPU object the presenter owns. Used on the render thread only.
#[derive(Clone, Copy)]
pub(super) struct Core(pub(super) NonNull<c_void>);

// SAFETY: the pointer is moved to the render thread once, before any use, and every native call on it is
// made there. It has no `Drop`, so a thread that ends by unwinding releases nothing.
unsafe impl Send for Core {}

/// The native frame faults (`CKPrFaults`): all zero in production.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Faults {
    pub(super) abandon_after_acquire: i32,
    pub(super) nil_command_buffer: i32,
    pub(super) nil_render_pass: i32,
    pub(super) nil_encoder: i32,
    pub(super) partial_encoding: i32,
    pub(super) error_completion: i32,
    pub(super) never_complete_drawable_tokens: i32,
    pub(super) never_complete_command_tokens: i32,
    pub(super) handler_delay_ms: i32,
    pub(super) completion_delay_ms: i32,
    pub(super) fail_texture_allocation: i32,
    pub(super) fail_overlay_palette_allocation: i32,
    pub(super) fail_quad_encode: i32,
    pub(super) retired_token_delay_ms: i32,
    pub(super) pause_after_reap_for_token: i32,
    pub(super) abandon_after_prepare: i32,
    pub(super) skip_next_drawable: i32,
    pub(super) capture: i32,
    pub(super) completion_gate: *const AtomicI32,
    /// A test's blocked `nextDrawable`: the step waits inside the acquisition while this reads non-zero. Read inside the call.
    pub(super) hold_acquire: *const AtomicI32,
    pub(super) hold_after_commit: *const AtomicI32,
}

/// The seam through which a scene presenter's frame attaches its ledger token (`CKPrTicket`).
#[repr(C)]
pub(super) struct NativeTicket {
    pub(super) userdata: *mut c_void,
    pub(super) prepare:
        Option<unsafe extern "C" fn(*mut c_void, *mut c_char, usize) -> *mut c_void>,
}

/// The textured quad of one frame (`CKPrQuad`); `present` 0 means none.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct NativeQuad {
    present: i32,
    filter: i32,
    destination: [i32; 4],
    source: [f32; 4],
    width: u32,
    height: u32,
}

/// A scene frame's draw list (`CKPrPacket`): its instances are already in the core's instance buffer.
#[repr(C)]
pub(super) struct NativePacket {
    pub(super) batches: *const Batch,
    pub(super) batch_count: u32,
    pub(super) filter: i32,
    pub(super) checker: *mut c_void,
    /// The frame's pinned bindless table (an `id<MTLBuffer>` of resource IDs, not retained) when the batches are runs drawn
    /// through it; null for the ordinary per-texture batches.
    pub(super) table: *mut c_void,
    pub(super) table_slots: u32,
    /// The off-screen readback's resident textures (null and 0 for the presenter, whose queue residency set holds them).
    pub(super) use_resources: *const *const c_void,
    pub(super) use_count: u32,
}

/// The pixels of a new texture (`CKPrUpload`).
#[repr(C)]
pub(super) struct NativeUpload {
    pub(super) pixels: *const u8,
    pub(super) length: usize,
}

/// The pixels of one texture of an off-screen scene (`CKPrReadbackImage`).
#[repr(C)]
pub(super) struct NativeReadbackImage {
    pub(super) pixels: *const u8,
    pub(super) length: usize,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// The native message of a refused map allocation (`CKPrQuadResult::map_refusal`).
#[repr(C)]
pub(super) struct RefusalText(pub(super) [u8; 256]);

impl Default for RefusalText {
    fn default() -> Self {
        Self([0; 256])
    }
}

/// What a frame step did to the quad texture (`CKPrQuadResult`).
#[repr(C)]
#[derive(Default)]
pub(super) struct NativeQuadResult {
    pub(super) uploaded: i32,
    pub(super) removed: i32,
    /// New map grids became the resident ones.
    pub(super) map_grids: i32,
    /// The map's images were made resident (or already were): an attempt that succeeded.
    pub(super) map_admitted: i32,
    /// The map's images could not be allocated: `map_refusal` says why (a NUL-terminated message).
    pub(super) map_refused: i32,
    pub(super) map_refusal: RefusalText,
    /// The frame-timing marks the native step took (`CLOCK_UPTIME_RAW` nanoseconds; zero when not reached): `nextDrawable` called
    /// (t3), returned (t4), and the command buffer's `commit` returned (t5).
    pub(super) acquire_begin: u64,
    pub(super) acquire_end: u64,
    pub(super) committed: u64,
    /// The clock read just before `commit` was called (see `CKPrQuadResult`).
    pub(super) submitted: u64,
}

/// One timing result the native core consumed from a token (`CKPrTiming`): kind 1 a command buffer's GPU start and end (`a`, `b`),
/// kind 2 a drawable's presented time (`a`, zero if never shown); `t5` is the commit mark of the frame it belongs to.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct NativeTiming {
    pub(super) kind: u32,
    pub(super) padding: u32,
    pub(super) t5: u64,
    pub(super) a: u64,
    pub(super) b: u64,
}

impl NativeQuad {
    /// No quad.
    pub(crate) const NONE: Self = Self {
        present: 0,
        filter: 0,
        destination: [0; 4],
        source: [0.0; 4],
        width: 0,
        height: 0,
    };

    pub(crate) fn of(quad: &MetalQuad) -> Self {
        let destination = quad.destination();
        let source = quad.source();
        Self {
            present: 1,
            filter: i32::from(quad.filter() == MetalFilter::Linear),
            destination: [
                destination.left,
                destination.top,
                destination.right,
                destination.bottom,
            ],
            source: [source.left, source.top, source.right, source.bottom],
            width: quad.width(),
            height: quad.height(),
        }
    }
}

impl Faults {
    pub(super) const NONE: Self = Self {
        abandon_after_acquire: 0,
        nil_command_buffer: 0,
        nil_render_pass: 0,
        nil_encoder: 0,
        partial_encoding: 0,
        error_completion: 0,
        never_complete_drawable_tokens: 0,
        never_complete_command_tokens: 0,
        handler_delay_ms: 0,
        completion_delay_ms: 0,
        fail_texture_allocation: 0,
        fail_overlay_palette_allocation: 0,
        fail_quad_encode: 0,
        retired_token_delay_ms: 0,
        pause_after_reap_for_token: 0,
        abandon_after_prepare: 0,
        skip_next_drawable: 0,
        capture: 0,
        completion_gate: std::ptr::null(),
        hold_acquire: std::ptr::null(),
        hold_after_commit: std::ptr::null(),
    };
}

/// The result codes of `ck_pr_frame` (`CKPrFrame`).
pub(super) const FRAME_DRAWN: i32 = 0;
pub(super) const FRAME_SKIPPED: i32 = 1;
pub(super) const FRAME_BUSY: i32 = 2;
/// A drawable was acquired and given back without drawing (a test fault): counted as a skipped frame.
pub(super) const FRAME_ABANDONED: i32 = 3;
pub(super) const FRAME_FAILED: i32 = 4;
/// The initial gate held the frame back before the native step (the compatibility image is not there yet): not a native
/// result, the presenter's own.
pub(super) const FRAME_GATED: i32 = 100;

unsafe extern "C" {
    pub(super) fn ck_pr_layer_retain(layer: *mut c_void, observer: *mut c_void) -> *mut c_void;
    pub(super) fn ck_pr_layer_release(retained_layer: *mut c_void, observer: *mut c_void);
    pub(super) fn ck_pr_core_new(retained_layer: *mut c_void, observer: *mut c_void)
    -> *mut c_void;
    pub(super) fn ck_pr_set_display_sync_enabled(core: *mut c_void, enabled: i32) -> i32;
    pub(super) fn ck_pr_setup(
        core: *mut c_void,
        context: *mut c_void,
        width: u32,
        height: u32,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_quad_setup(
        core: *mut c_void,
        library: *const u8,
        length: usize,
        fail_pipeline: i32,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_frame_quad(
        core: *mut c_void,
        rgb: *const f32,
        width: u32,
        height: u32,
        faults: *const Faults,
        quad: *const NativeQuad,
        upload: *const NativeUpload,
        packet: *const NativePacket,
        map: *const NativeMap,
        ticket: *const NativeTicket,
        result: *mut NativeQuadResult,
        message: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_instance_buffer_setup(
        core: *mut c_void,
        bytes: u64,
        allocated: *mut u64,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_instance_buffer_contents(core: *mut c_void) -> *mut c_void;
    pub(super) fn ck_pr_instance_buffer_free(core: *mut c_void) -> i32;
    pub(super) fn ck_pr_readback_scene(
        width: u32,
        height: u32,
        rgb: *const f32,
        library: *const u8,
        library_length: usize,
        quad: *const NativeQuad,
        quad_image: *const u8,
        quad_image_length: usize,
        images: *const NativeReadbackImage,
        image_count: usize,
        checker: *const NativeReadbackImage,
        instances: *const c_void,
        instance_bytes: usize,
        batches: *const Batch,
        batch_count: u32,
        filter: i32,
        table_slots: u32,
        pixels: *mut u8,
        length: usize,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_readback_quad(
        width: u32,
        height: u32,
        rgb: *const f32,
        library: *const u8,
        library_length: usize,
        quad: *const NativeQuad,
        image: *const u8,
        image_length: usize,
        pixels: *mut u8,
        length: usize,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_set_check_pause(core: *mut c_void, entry: i32, ms: i32);
    pub(super) fn ck_pr_poll(core: *mut c_void, message: *mut c_char, capacity: usize) -> i32;
    pub(super) fn ck_pr_take_timing(
        core: *mut c_void,
        out: *mut NativeTiming,
        capacity: u32,
        lost: *mut u64,
    ) -> u32;
    pub(super) fn ck_pr_outstanding(core: *mut c_void) -> i32;
    pub(super) fn ck_pr_tokens_state(
        core: *mut c_void,
        outstanding: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_release_all(core: *mut c_void);
    pub(super) fn ck_pr_readback(
        width: u32,
        height: u32,
        rgb: *const f32,
        pixels: *mut u8,
        length: usize,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    pub(super) fn ck_pr_observer_new() -> *mut c_void;
    pub(super) fn ck_pr_observer_free(observer: *mut c_void);
    pub(super) fn ck_pr_observer_get(observer: *const c_void, counter: i32) -> i64;
    pub(super) fn ck_pr_observer_capture(
        observer: *const c_void,
        which: i64,
        width: *mut u32,
        height: *mut u32,
        pixels: *mut u8,
        length: usize,
    ) -> i64;
    pub(super) fn ck_pr_observer_abandoned_alive(observer: *const c_void) -> i32;
}
