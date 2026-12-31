//! Shared fixtures and helpers for `resource_runtime` unit tests.

use std::sync::{Arc, Mutex};

use super::*;
use crate::mode::{Backend, Mode};
use ck_resources::ResourceLimits;
use ck_runtime::{
    Failure, Outcome, Owner, OwnerError, OwnerSpawn, Progress, Report, RunEnd, Runtime,
    ServiceError,
};

fn assert_budgets_zero(service: &ResourceService) {
    let stats = service.stats();
    assert_eq!(stats.jobs.reserved, 0, "job slots");
    assert_eq!(stats.cpu_pixels.reserved, 0, "CPU pixel bytes");
    assert_eq!(stats.metadata.reserved, 0, "metadata bytes");
    assert_eq!(stats.registry.live, 0, "registry slots");
    assert_eq!(
        stats.loaders.referenced_at_teardown, 0,
        "references at teardown"
    );
}

fn empty_render_end() -> RenderEnd {
    let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
    crate::render_api::extension_with_end(
        None,
        bridge.take_writer().expect("scene writer"),
        None,
        None,
        false,
    )
    .1
}

mod composition_and_metrics;
mod teardown_and_limits;
