//! Hook-interference probes: ensuring completion/commit hooks do not stall unrelated completions.

use super::{
    Arc, AtomicI32, Duration, Instant, LedgerCleanup, LedgerEvent, LedgerLimits, MetalContext,
    Ordering, Pixels, TextureLedger, TextureLimits, TextureWakes, thread, wait_ledger_prepared,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HookInterferenceArm {
    CompletionGate,
    UploadDelay,
    ReaderDelay,
}

fn offer_hook_probe(ledger: &TextureLedger<u32>, key: u32) -> Result<(), String> {
    ledger
        .offer(
            key,
            1,
            1,
            1,
            Arc::new(Pixels {
                bytes: vec![key.to_le_bytes()[0], 2, 3, 255],
                drops: None,
            }),
        )
        .map_err(|error| format!("offer key {key}: {error:?}"))
}

fn submit_hook_probe(
    ledger: &TextureLedger<u32>,
    key: u32,
    events: &mut Vec<LedgerEvent<u32>>,
) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(3);
    while ledger.upload_stats().batches_submitted == 0 && Instant::now() < until {
        ledger.pump(events);
        events.clear();
        thread::yield_now();
    }
    if ledger.upload_stats().batches_submitted != 1 {
        return Err(format!("key {key} upload was not submitted"));
    }
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "the three hook arms share one ordered A/B control and teardown path"
)]
pub(super) fn verify_hooks_do_not_hold_other_completions(context: &Arc<MetalContext>) -> bool {
    for arm in [
        HookInterferenceArm::CompletionGate,
        HookInterferenceArm::UploadDelay,
        HookInterferenceArm::ReaderDelay,
    ] {
        let gate = Arc::new(AtomicI32::new(0));
        let hooks = match arm {
            HookInterferenceArm::CompletionGate => ck_gpu_metal::TextureTestHooks {
                completion_gate: Some(Arc::clone(&gate)),
                ..Default::default()
            },
            HookInterferenceArm::UploadDelay => ck_gpu_metal::TextureTestHooks {
                completion_delay: Duration::from_secs(5),
                ..Default::default()
            },
            HookInterferenceArm::ReaderDelay => ck_gpu_metal::TextureTestHooks::default(),
        };
        let a = match TextureLedger::start_with_test_hooks(
            Arc::clone(context),
            TextureLimits::default(),
            LedgerLimits::default(),
            TextureWakes::default(),
            hooks,
        ) {
            Ok(ledger) => ledger,
            Err(error) => {
                eprintln!("hook interference {arm:?}: ledger A start failed: {error}");
                return false;
            }
        };
        let b = match TextureLedger::start(
            Arc::clone(context),
            TextureLimits::default(),
            LedgerLimits::default(),
            TextureWakes::default(),
        ) {
            Ok(ledger) => ledger,
            Err(error) => {
                eprintln!("hook interference {arm:?}: ledger B start failed: {error}");
                return false;
            }
        };
        let mut a_events = Vec::new();
        let mut b_events = Vec::new();
        let mut reader = None;
        if arm == HookInterferenceArm::ReaderDelay {
            if offer_hook_probe(&a, 10).is_err()
                || !wait_ledger_prepared(context, &a, 10, 1, &mut a_events)
                || a.commit(10, 1).is_err()
            {
                eprintln!("hook interference {arm:?}: reader source did not prepare");
                return false;
            }
            let mut adopted = Vec::new();
            a.adopt(1, &mut adopted);
            let frame = match a.begin_frame() {
                Ok(frame) => frame,
                Err(error) => {
                    eprintln!("hook interference {arm:?}: frame ticket failed: {error:?}");
                    return false;
                }
            };
            let Some(texture) = frame.resolve(10) else {
                eprintln!("hook interference {arm:?}: source texture did not resolve");
                return false;
            };
            let mut command = match texture.test_reader(Duration::from_secs(5), false) {
                Ok(command) => command,
                Err(error) => {
                    eprintln!("hook interference {arm:?}: reader creation failed: {error}");
                    return false;
                }
            };
            drop(texture);
            if frame.prepare_submit(&mut command).is_err()
                || command.commit().is_err()
                || frame.submitted().is_err()
            {
                eprintln!("hook interference {arm:?}: reader submission failed");
                return false;
            }
            reader = Some(command);
            a_events.clear();
        } else if offer_hook_probe(&a, 10).is_err()
            || submit_hook_probe(&a, 10, &mut a_events).is_err()
        {
            eprintln!("hook interference {arm:?}: hooked upload A did not submit");
            return false;
        }
        if offer_hook_probe(&b, 20).is_err() || submit_hook_probe(&b, 20, &mut b_events).is_err() {
            eprintln!("hook interference {arm:?}: plain upload B did not submit");
            return false;
        }
        let b_prepared = wait_ledger_prepared(context, &b, 20, 1, &mut b_events);
        let a_published = match arm {
            HookInterferenceArm::CompletionGate | HookInterferenceArm::UploadDelay => {
                a.completion_arrived_unpolled()
            }
            HookInterferenceArm::ReaderDelay => {
                reader.as_ref().is_some_and(|item| item.readback().is_ok())
            }
        };
        let isolated = b_prepared && !a_published;
        eprintln!(
            "hook isolation after-fix {arm:?}: B_prepared={b_prepared}, A_published={a_published}, isolated={isolated}"
        );
        if arm == HookInterferenceArm::CompletionGate {
            gate.store(1, Ordering::Release);
        }
        let cleanup_deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < cleanup_deadline {
            a.pump(&mut a_events);
            b.pump(&mut b_events);
            let a_finished = match arm {
                HookInterferenceArm::CompletionGate | HookInterferenceArm::UploadDelay => {
                    a_events.iter().any(|event| {
                        matches!(
                            event,
                            LedgerEvent::Prepared {
                                key: 10,
                                revision: 1
                            }
                        )
                    })
                }
                HookInterferenceArm::ReaderDelay => {
                    reader.as_ref().is_some_and(|item| item.readback().is_ok())
                }
            };
            if a_finished
                && b_events.iter().any(|event| {
                    matches!(
                        event,
                        LedgerEvent::Prepared {
                            key: 20,
                            revision: 1
                        }
                    )
                })
            {
                break;
            }
            thread::yield_now();
        }
        drop(reader);
        let a_cleanup = a.shutdown(Instant::now() + Duration::from_secs(5));
        let b_cleanup = b.shutdown(Instant::now() + Duration::from_secs(5));
        if a_cleanup != LedgerCleanup::Proven || b_cleanup != LedgerCleanup::Proven {
            eprintln!("hook interference {arm:?}: cleanup A={a_cleanup:?}, B={b_cleanup:?}");
            return false;
        }
        if !isolated {
            eprintln!(
                "hook interference {arm:?}: plain completion was not published while hooked completion remained pending"
            );
            return false;
        }
    }
    true
}
