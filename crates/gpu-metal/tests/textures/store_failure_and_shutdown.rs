//! `TextureStore` failure-path matrix, oversized-batch isolation, and shutdown-proof verification.

#[path = "store_failure_and_shutdown/oversized.rs"]
mod oversized;
#[path = "store_failure_and_shutdown/shutdown_proof.rs"]
mod shutdown_proof;

use super::{
    Arc, Completed, Duration, Instant, MetalContext, Pixels, TextureLimits, TextureStore,
    TextureWakes, UploadItem, VERIFY_DEADLINE, run_fatal_case, thread,
    verify_blocked_worker_recovery, verify_estimate_refusal_with_native_failure,
    verify_lost_completion_wake, verify_lost_ready_wake, verify_one_deadline,
    verify_owner_commit_thread, verify_panicking_payload_wake, verify_room_wake_panic,
    verify_staging_formation_raw_payload_negative_control, verify_staging_progress,
    verify_staging_stop_wake, verify_window_and_batch_caps, verify_worker_panic,
};

use oversized::verify_oversized_image_is_alone;
use shutdown_proof::{
    verify_closed_envelope_proof, verify_delayed_shutdown_incomplete_proof,
    verify_failure_while_prior_batch_is_submitted, verify_incomplete_shutdown_proof_control,
    verify_shutdown_gate_release_after_proof_enters,
};

#[expect(
    clippy::too_many_lines,
    reason = "the fault and recovery matrix is easier to audit in execution order"
)]
pub(super) fn verify_failure_paths(context: &Arc<MetalContext>) -> bool {
    use ck_gpu_metal::TextureTestHooks;

    if !verify_window_and_batch_caps(context) {
        return false;
    }
    if !verify_staging_formation_raw_payload_negative_control(context)
        || !verify_staging_progress(context)
        || !verify_staging_stop_wake(context)
    {
        return false;
    }
    if !verify_oversized_image_is_alone(context) {
        return false;
    }
    if !verify_closed_envelope_proof(context) {
        return false;
    }

    for (name, hooks) in [
        (
            "nil staging",
            TextureTestHooks {
                nil_staging: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "nil command",
            TextureTestHooks {
                nil_command: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "nil encoder",
            TextureTestHooks {
                nil_encoder: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "nil texture",
            TextureTestHooks {
                fail_texture_allocation_at: Some(1),
                ..TextureTestHooks::default()
            },
        ),
        (
            "commit",
            TextureTestHooks {
                fail_commit: true,
                ..TextureTestHooks::default()
            },
        ),
        (
            "completion",
            TextureTestHooks {
                error_completion: true,
                ..TextureTestHooks::default()
            },
        ),
    ] {
        if !run_fatal_case(context, name, hooks, TextureWakes::default()) {
            return false;
        }
    }

    if !verify_failure_while_prior_batch_is_submitted(context) {
        return false;
    }
    if !verify_owner_commit_thread(context) {
        return false;
    }
    if !verify_estimate_refusal_with_native_failure(context) {
        return false;
    }

    if !verify_blocked_worker_recovery(context) || !verify_worker_panic(context) {
        return false;
    }

    if !run_fatal_case(
        context,
        "error completion with lost wake",
        TextureTestHooks {
            error_completion: true,
            panic_wake_completed: true,
            ..TextureTestHooks::default()
        },
        TextureWakes::default(),
    ) {
        return false;
    }
    if !verify_lost_completion_wake(context) {
        return false;
    }

    if !verify_delayed_shutdown_incomplete_proof(context)
        || !verify_incomplete_shutdown_proof_control(context)
        || !verify_shutdown_gate_release_after_proof_enters(context)
    {
        return false;
    }

    let native_baseline = context.native_live_objects();
    let (port, mut owner) = match TextureStore::start_with_test_hooks(
        Arc::clone(context),
        TextureLimits {
            texture_bytes: 64 << 20,
            ..TextureLimits::default()
        },
        TextureWakes::default(),
        TextureTestHooks {
            force_measured_size: Some((64 << 20) + 1),
            ..TextureTestHooks::default()
        },
    ) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("measured budget refusal: start failed: {error}");
            return false;
        }
    };
    if port
        .offer(UploadItem {
            tag: 63_u32,
            width: 1,
            height: 1,
            pixels: Arc::new(Pixels {
                bytes: vec![63; 4],
                drops: None,
            }),
        })
        .is_err()
    {
        return false;
    }
    let until = Instant::now() + VERIFY_DEADLINE;
    let mut result = Vec::new();
    while result.is_empty() {
        owner.submit();
        owner.poll(&mut result);
        if Instant::now() >= until {
            eprintln!("measured budget refusal: timed out");
            return false;
        }
        thread::yield_now();
    }
    if !matches!(result.pop(), Some(Completed::Failed { .. }))
        || context.native_live_objects().textures != native_baseline.textures
        || owner.take_failure().is_some()
        || owner.stats().texture_transient_peak <= 64 << 20
        // The native texture was created and then discarded by the measured-size check: it counts as created, and is
        // not alive.
        || owner.stats().textures_created != 1
        || owner.stats().live_textures != 0
        || !matches!(
            owner.shutdown(Instant::now() + Duration::from_secs(3)),
            ck_gpu_metal::StoreCleanup::Proven
        )
    {
        eprintln!(
            "measured budget refusal: not kept as a per-item failure or transient peak missing"
        );
        return false;
    }

    verify_lost_ready_wake(context)
        && verify_panicking_payload_wake(context)
        && verify_room_wake_panic(context)
        && verify_one_deadline(context)
}
