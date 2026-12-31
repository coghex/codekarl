//! Shared fixtures and helpers for Vulkan scene batching unit tests.

use super::*;

struct Fixed(Vec<VulkanInstance<u32>>);

impl VulkanSceneSource<u32> for Fixed {
    fn place(&self, _width: u32, _height: u32, out: &mut dyn FnMut(VulkanInstance<u32>)) {
        for instance in &self.0 {
            out(*instance);
        }
    }
}

fn instance(key: u32, left: i32) -> VulkanInstance<u32> {
    VulkanInstance {
        key,
        destination: DestinationRect {
            left,
            top: 0,
            right: left + 4,
            bottom: 4,
        },
        source: [0.25, 0.25, 0.75, 0.75],
        tint: [255; 4],
        role: InstanceRole::Scene,
    }
}

fn bits(values: [f32; 4]) -> [u32; 4] {
    values.map(f32::to_bits)
}

fn handle(texture: usize) -> Binding {
    use ash::vk::Handle as _;
    Binding::Set(vk::DescriptorSet::from_raw(texture as u64))
}

struct Run {
    counters: FrameCounters,
    written: Vec<(usize, InstanceRecord)>,
    batches: Vec<Batch>,
    resolutions: Vec<u32>,
}

/// Builds `instances` with keys 1 and 2 shown (handles 0x10 and 0x20) and every other key unresolved.
fn run(instances: Vec<VulkanInstance<u32>>, capacity: usize) -> Run {
    run_with_slots(instances, capacity, 0)
}

fn run_with_slots(instances: Vec<VulkanInstance<u32>>, capacity: usize, slots: u32) -> Run {
    let mut written = Vec::new();
    let mut resolutions = Vec::new();
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let counters = build_scene(
        &Fixed(instances),
        (100, 100),
        capacity,
        slots,
        &mut |index, record| written.push((index, record)),
        &mut |key| {
            resolutions.push(key);
            match key {
                1 => Some(handle(0x10)),
                2 => Some(handle(0x20)),
                _ => None,
            }
        },
        false,
        &mut |_| CompatDecision::Gate,
        &mut resolved,
        &mut batches,
    )
    .counters;
    Run {
        counters,
        written,
        batches,
        resolutions,
    }
}

fn batch(texture: usize, first: u32, count: u32) -> Batch {
    Batch {
        binding: if texture == 0 {
            Binding::Checker
        } else {
            handle(texture)
        },
        first,
        count,
    }
}

/// What building with a compatibility decision gave.
struct Compat {
    built: Built,
    written: Vec<(usize, InstanceRecord)>,
    batches: Vec<Batch>,
    resolutions: Vec<u32>,
    asked: Vec<Option<u32>>,
}

/// Builds `instances` with `decision` answering for the compatibility instance (keys 1 and 2 shown, as in `run`).
fn run_compat(
    instances: Vec<VulkanInstance<u32>>,
    expected: bool,
    decision: fn(Option<&VulkanInstance<u32>>) -> CompatDecision,
) -> Compat {
    let mut written = Vec::new();
    let mut resolutions = Vec::new();
    let mut asked = Vec::new();
    let mut batches = Vec::new();
    let mut resolved = HashMap::new();
    let built = build_scene(
        &Fixed(instances),
        (100, 100),
        16,
        0,
        &mut |index, record| written.push((index, record)),
        &mut |key| {
            resolutions.push(key);
            match key {
                1 => Some(handle(0x10)),
                2 => Some(handle(0x20)),
                _ => None,
            }
        },
        expected,
        &mut |instance| {
            asked.push(instance.map(|instance| instance.key));
            decision(instance)
        },
        &mut resolved,
        &mut batches,
    );
    Compat {
        built,
        written,
        batches,
        resolutions,
        asked,
    }
}

fn compat_instance(key: u32, left: i32) -> VulkanInstance<u32> {
    VulkanInstance {
        role: InstanceRole::Compat,
        ..instance(key, left)
    }
}

fn drawn_held(_: Option<&VulkanInstance<u32>>) -> CompatDecision {
    // The held image is another texture, drawn at its own rectangle and source, not the instance's.
    CompatDecision::Draw {
        binding: handle(0x30),
        destination: DestinationRect {
            left: 50,
            top: 51,
            right: 60,
            bottom: 61,
        },
        source: [0.0, 0.0, 1.0, 1.0],
    }
}

mod build_and_clip;
mod layouts_and_compat;
