//! Binding notices, validation output rules, end-drain bounds, and destruction-drain tests.

use super::*;

#[test]
fn a_fallback_notice_is_exactly_one_warn_record_with_the_diagnostic_and_the_run_goes_on() {
    let scenario = scenario();
    let diagnostic =
        "bindless unavailable on Test GPU (TestDriver 1.0): maxBoundDescriptorSets 1 < 2 requested";
    let mut run = started(binding(true, diagnostic));
    some_passes(&mut run);
    let records = scenario.records();
    let notices = containing(&records, "drawing through per-revision descriptor sets");
    assert_eq!(notices.len(), 1, "exactly one record: {records:?}");
    assert!(
        notices[0].contains("WARN")
            && notices[0].ends_with(&format!(
                "render: bindless unavailable ({diagnostic}); drawing through per-revision descriptor sets"
            )),
        "a warn in category render with the diagnostic verbatim: {}",
        notices[0]
    );
    some_passes(&mut run);
    assert_eq!(
        containing(&scenario.records(), "per-revision descriptor sets").len(),
        1,
        "a later pass writes nothing more"
    );
    assert_eq!(
        end_of(&mut run, Duration::from_secs(5)),
        Some(CleanupResult::Proven),
        "the run ends with its normal status"
    );
}

#[test]
fn a_bindless_notice_is_exactly_one_info_record_with_the_support_answer() {
    for text in [
        "bindless table of 131072 slots (vkGetDescriptorSetLayoutSupport: supported)",
        "bindless table of 131072 slots (vkGetDescriptorSetLayoutSupport: not supported although every update-after-bind limit passes; MoltenVK #2573, proceeding)",
    ] {
        let scenario = scenario();
        let mut run = started(binding(false, text));
        some_passes(&mut run);
        some_passes(&mut run);
        let records = scenario.records();
        let notices = containing(&records, "bindless table of 131072 slots");
        assert_eq!(notices.len(), 1, "exactly one record: {records:?}");
        assert!(
            notices[0].contains("INFO") && notices[0].ends_with(&format!("render: {text}")),
            "an info in category render with the text verbatim: {}",
            notices[0]
        );
        assert_eq!(
            end_of(&mut run, Duration::from_secs(5)),
            Some(CleanupResult::Proven)
        );
    }
}

#[test]
fn the_markers_are_the_ones_the_output_rule_accepts() {
    assert_eq!(validation_rule::MARKER, TOLERATED_MARKER);
    assert_eq!(
        validation_rule::LOADER_MARKER,
        super::super::LOADER_NOTICE_MARKER
    );
}

/// The output rule over supplied outputs, here too (the same function `vulkan_app.rs` calls), so its recorded mutations run without
/// a window.
#[test]
fn the_output_rule_binds_each_record_to_its_marker_and_fixed_fields() {
    validation_rule::supplied_outputs_behave();
}

#[test]
fn the_tolerated_entry_is_one_marked_info_record_every_other_is_a_warn_record_and_each_is_drained_once()
 {
    let scenario = scenario();
    let mut run = started(Script {
        validation_now: vec![
            (TOLERATED_ENTRY.to_owned(), true),
            (OTHER_ENTRY.to_owned(), false),
        ],
        validation_dropped: 44,
        ..Script::default()
    });
    some_passes(&mut run);
    some_passes(&mut run);
    let records = scenario.records();
    let marked = containing(&records, TOLERATED_MARKER);
    assert_eq!(marked.len(), 1, "{records:?}");
    assert!(
        marked[0].contains("INFO") && marked[0].contains("render:"),
        "{}",
        marked[0]
    );
    assert!(
        marked[0].ends_with(&format!("{TOLERATED_MARKER}: {TOLERATED_ENTRY}")),
        "{}",
        marked[0]
    );
    let others = containing(
        &records,
        "vulkan validation: [ERROR VALIDATION] VUID-vkCmdDraw",
    );
    assert_eq!(others.len(), 1, "{records:?}");
    assert!(others[0].contains("WARN"), "{}", others[0]);
    let dropped = containing(&records, "44 further messages were dropped");
    assert_eq!(
        dropped.len(),
        1,
        "the dropped count is written once: {records:?}"
    );
    // The output rule: the marked record alone passes; the warn and the dropped count fail it.
    let marked_only: Vec<&str> = marked.iter().map(|record| record.as_str()).collect();
    assert!(validation_rule::check(&marked_only.join("\n")).is_ok());
    assert!(validation_rule::check(&records.join("\n")).is_err());
    assert_eq!(
        end_of(&mut run, Duration::from_secs(5)),
        Some(CleanupResult::Proven)
    );
    assert_eq!(
        containing(&scenario.records(), "vulkan validation").len(),
        3,
        "a drain at the end writes nothing more: the three records"
    );
}

/// Many validation messages are pending while the logger is stalled: the end drain costs one bounded wait for the whole batch (the
/// control path's deadline, taken once), not one wait per record, and the run still ends `Proven`. Negative control: waiting per
/// record would take 50 x 100 ms.
pub(super) fn a_stalled_logger_costs_the_end_drain_one_bounded_wait_not_one_per_record_case() {
    let scenario = scenario();
    let _hold = hold_sink_and_fill_the_queue(&scenario);
    let mut run = started(Script {
        validation_now: (0..50)
            .map(|index| (format!("[ERROR VALIDATION] VUID-x: message {index}"), false))
            .collect(),
        ..Script::default()
    });
    let began = Instant::now();
    let result = end_of(&mut run, Duration::from_secs(5));
    let took = began.elapsed();
    assert_eq!(result, Some(CleanupResult::Proven));
    assert!(
        took < Duration::from_millis(1500),
        "the whole drain is bounded by one deadline, not 50 of them: {took:?}"
    );
}

/// Many validation messages are pending while the logger is stalled: the end drain costs one bounded wait for the whole batch (the
/// control path's deadline, taken once), not one wait per record, and the run still ends `Proven`. Negative control: waiting per
/// record would take 50 x 100 ms.
#[test]
fn a_stalled_logger_costs_the_end_drain_one_bounded_wait_not_one_per_record() {
    in_a_process_of_its_own(
        "a_stalled_logger_costs_the_end_drain_one_bounded_wait_not_one_per_record_case",
    );
}

/// The end drains come out of the caller's own budget (`poll_end`'s `within`), never on top of it: with none left (`within` zero) and
/// the sink shut, the drain adds no wait at all (the control path's 100 ms would otherwise be added).
pub(super) fn the_end_drain_waits_no_longer_than_the_callers_remaining_budget_case() {
    let scenario = scenario();
    let _hold = hold_sink_and_fill_the_queue(&scenario);
    let mut run = started(Script {
        validation_now: (0..5)
            .map(|index| (format!("[ERROR VALIDATION] VUID-x: message {index}"), false))
            .collect(),
        ..Script::default()
    });
    let began = Instant::now();
    let result = end_of(&mut run, Duration::ZERO);
    let took = began.elapsed();
    assert_eq!(result, Some(CleanupResult::Proven));
    assert!(
        took < Duration::from_millis(60),
        "no budget left, so no wait on top of it: {took:?}"
    );
}

/// The end drains come out of the caller's own budget (`poll_end`'s `within`), never on top of it: with none left (`within` zero) and
/// the sink shut, the drain adds no wait at all (the control path's 100 ms would otherwise be added).
#[test]
fn the_end_drain_waits_no_longer_than_the_callers_remaining_budget() {
    in_a_process_of_its_own("the_end_drain_waits_no_longer_than_the_callers_remaining_budget_case");
}

/// A refused destruction retains the instance, so a late callback can still add entries between the drain after the destruction and
/// the retention's own: that second closing drain is under the same caller budget, not a fresh wait after it.
pub(super) fn a_refused_destruction_retains_without_a_second_wait_beyond_the_callers_budget_case() {
    let scenario = scenario();
    let _hold = hold_sink_and_fill_the_queue(&scenario);
    let mut run = started(Script {
        refuse: Some(false),
        validation_late: (0..3)
            .map(|index| {
                (
                    format!("[ERROR VALIDATION] VUID-late: message {index}"),
                    false,
                )
            })
            .collect(),
        ..Script::default()
    });
    let began = Instant::now();
    let result = end_of(&mut run, Duration::ZERO);
    let took = began.elapsed();
    assert!(
        matches!(&result, Some(CleanupResult::Unproven { reason }) if reason.contains("the instance could not be destroyed")),
        "the destruction was refused and everything retained: {result:?}"
    );
    assert!(
        took < Duration::from_millis(60),
        "both closing drains come out of the caller's budget: {took:?}"
    );
}

/// A refused destruction retains the instance, so a late callback can still add entries between the drain after the destruction and
/// the retention's own: that second closing drain is under the same caller budget, not a fresh wait after it.
#[test]
fn a_refused_destruction_retains_without_a_second_wait_beyond_the_callers_budget() {
    in_a_process_of_its_own(
        "a_refused_destruction_retains_without_a_second_wait_beyond_the_callers_budget_case",
    );
}

/// The loop's teardown has no caller budget: its destruction drain and, on a refusal, the retention's share one control-path deadline
/// (one wait of about 100 ms), not one each.
pub(super) fn the_loops_teardown_shares_one_deadline_between_the_destruction_drain_and_the_retention_case()
 {
    let scenario = scenario();
    let _hold = hold_sink_and_fill_the_queue(&scenario);
    let (run, _log) = run_over(Script {
        refuse: Some(false),
        validation_now: (0..3)
            .map(|index| (format!("[ERROR VALIDATION] VUID-x: message {index}"), false))
            .collect(),
        validation_late: (0..3)
            .map(|index| {
                (
                    format!("[ERROR VALIDATION] VUID-late: message {index}"),
                    false,
                )
            })
            .collect(),
        ..Script::default()
    });
    let (backend, _adapter) = parts(&run);
    let mut backend = backend.expect("opened");
    backend.create_window(&desc()).expect("a window");
    let began = Instant::now();
    backend.destroy_window();
    let took = began.elapsed();
    assert!(run.retained().is_some(), "the refusal retained everything");
    assert!(
        took < Duration::from_millis(160),
        "one shared deadline, not one wait for each drain: {took:?}"
    );
}

/// The loop's teardown has no caller budget: its destruction drain and, on a refusal, the retention's share one control-path deadline
/// (one wait of about 100 ms), not one each.
#[test]
fn the_loops_teardown_shares_one_deadline_between_the_destruction_drain_and_the_retention() {
    in_a_process_of_its_own(
        "the_loops_teardown_shares_one_deadline_between_the_destruction_drain_and_the_retention_case",
    );
}

#[test]
fn the_loaders_env_layer_notice_is_one_info_record_with_its_own_marker_and_passes_the_output_rule()
{
    let scenario = scenario();
    let notice = "[WARNING GENERAL] Loader Message: env var 'VK_INSTANCE_LAYERS' defined and adding layers \"VK_LAYER_KHRONOS_validation\"";
    let mut run = started(Script {
        validation_now: vec![(notice.to_owned(), false), (notice.to_owned(), false)],
        ..Script::default()
    });
    some_passes(&mut run);
    let records = scenario.records();
    let loader = containing(&records, super::super::LOADER_NOTICE_MARKER);
    assert_eq!(
        loader.len(),
        2,
        "one record per message, both marked: {records:?}"
    );
    assert!(
        loader.iter().all(|record| record.contains("INFO")),
        "{loader:?}"
    );
    assert!(
        containing(&records, "vulkan validation:").is_empty(),
        "and none is a validation record: {records:?}"
    );
    assert!(
        validation_rule::check(&records.join("\n")).is_ok(),
        "the output rule accepts them"
    );
    // The same words as an unmarked validation record fail the rule.
    assert!(validation_rule::check(&format!("WARN  render: vulkan validation: {notice}")).is_err());
    assert_eq!(
        end_of(&mut run, Duration::from_secs(5)),
        Some(CleanupResult::Proven)
    );
}

/// CK-175: `MoltenVK` without `VK_EXT_layer_settings` cannot be asked for Metal heaps; the instance says so and the run writes it once, as a
/// `warn` render record (the logged fallback), however many drains follow. A run whose instance has no notice writes none.
#[test]
fn the_heap_notice_of_the_instance_is_written_once_as_a_warn_render_record() {
    let scenario = scenario();
    let notice = "MoltenVK does not offer VK_EXT_layer_settings: Metal heaps were not requested (MVK_CONFIG_USE_MTLHEAP)";
    let mut run = started(Script {
        heap_notice: Some(notice.to_owned()),
        ..Script::default()
    });
    some_passes(&mut run);
    some_passes(&mut run);
    assert_eq!(
        end_of(&mut run, Duration::from_secs(5)),
        Some(CleanupResult::Proven)
    );
    let records = scenario.records();
    let written = containing(&records, "MVK_CONFIG_USE_MTLHEAP");
    assert_eq!(written.len(), 1, "once: {records:?}");
    assert!(written[0].contains("WARN"), "{}", written[0]);
    assert!(written[0].contains("render"), "{}", written[0]);
    assert!(
        validation_rule::check(&records.join("\n")).is_ok(),
        "the output rule accepts it"
    );
}

#[test]
fn an_instance_without_a_heap_notice_writes_no_heap_record() {
    let scenario = scenario();
    let mut run = started(Script::default());
    some_passes(&mut run);
    assert_eq!(
        end_of(&mut run, Duration::from_secs(5)),
        Some(CleanupResult::Proven)
    );
    let records = scenario.records();
    assert!(
        containing(&records, "MVK_CONFIG_USE_MTLHEAP").is_empty(),
        "{records:?}"
    );
}

#[test]
fn a_message_the_destruction_appends_after_the_instance_is_consumed_is_written_by_the_final_drain()
{
    let scenario = scenario();
    let mut run = started(Script {
        validation_on_destroy: vec![(LATE_ENTRY.to_owned(), false)],
        ..Script::default()
    });
    some_passes(&mut run);
    assert!(containing(&scenario.records(), "VUID-vkDestroyInstance").is_empty());
    assert_eq!(
        end_of(&mut run, Duration::from_secs(5)),
        Some(CleanupResult::Proven)
    );
    let records = scenario.records();
    let late = containing(&records, "VUID-vkDestroyInstance-instance-00629");
    assert_eq!(
        late.len(),
        1,
        "written once, after the destruction: {records:?}"
    );
    assert!(late[0].contains("WARN"), "{}", late[0]);
    // The same output rule fails on it, because it is unmarked.
    assert!(validation_rule::check(&records.join("\n")).is_err());
}

#[test]
fn a_failed_start_whose_cleanup_appends_a_message_still_writes_it() {
    let scenario = scenario();
    let (run, _log) = run_over(Script {
        presenter: PresenterScript {
            start_error: Some("no device".to_owned()),
            ..PresenterScript::default()
        },
        validation_on_destroy: vec![(LATE_ENTRY.to_owned(), false)],
        ..Script::default()
    });
    let (backend, mut adapter) = parts(&run);
    let mut backend = backend.expect("opened");
    let created = backend.create_window(&desc()).expect("a window");
    assert!(start_on(&mut adapter, &created).is_err());
    backend.destroy_window();
    backend.terminate();
    let records = scenario.records();
    assert_eq!(
        containing(&records, "VUID-vkDestroyInstance-instance-00629").len(),
        1,
        "the cleanup's message is written: {records:?}"
    );
    assert!(validation_rule::check(&records.join("\n")).is_err());
}
