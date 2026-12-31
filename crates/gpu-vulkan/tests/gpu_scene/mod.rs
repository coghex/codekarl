//! The scene presenter's drawing, off screen (milestone 5.5, issue 2a): the geometry, colour and painter order of an
//! instanced, batched scene read back through the presenter's own frame building and drawing code
//! (`readback_scene`), the interleaved samplers, the 32,768-texture baseline, and stable identity across movement and
//! reload. A submodule of `gpu.rs`, so the group that runs that target runs these.
//!
//! Every case runs under `VK_LAYER_KHRONOS_validation` **with synchronization validation** and requires an empty log
//! from the creation of the instance to its destruction. A negative control is a case, or a part of one, that shows the
//! check it names would fail without the behaviour.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ck_gpu_vulkan::{
    BindingChoice, BindlessLimits, CHECKER_SIDE, CheckerProgress, DestinationRect, HeldCompat,
    InstanceRole, LedgerCleanup, LedgerEvent, LedgerLimits, PixelSource, TextureLedger,
    TextureLimits, TextureTestHooks, TextureWakes, VulkanFilter, VulkanFrame, VulkanInstance,
    VulkanSceneSource, checker_pixels, readback_scene, readback_scene_with_held,
};

use super::gpu_textures::{Bytes, Kit, PATIENCE, pattern};

const PICK: Duration = Duration::from_millis(1);

/// How a case's ledger binds its textures. The cases that read pixels run in both, against the same reference: "the same scene
/// draws identical pixels" in the per-revision sets (CK-156/157) and through the bindless table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    PerRevision,
    Bindless,
    /// The gate decides for this slot count (a case that expects the fallback, or a small table).
    Auto(u32),
}

pub(crate) const MODES: [Mode; 2] = [Mode::PerRevision, Mode::Bindless];

/// The tables' size in the bindless mode: the final stage's, which the device gate accepts here.
pub(crate) const SLOTS: u32 = 131_072;

impl Mode {
    fn choice(self) -> BindingChoice {
        match self {
            Self::PerRevision => BindingChoice::PerRevision,
            Self::Bindless => BindingChoice::Auto(BindlessLimits {
                texture_slots: SLOTS,
            }),
            Self::Auto(texture_slots) => BindingChoice::Auto(BindlessLimits { texture_slots }),
        }
    }
}

/// The scene a case draws: its instances in painter order.
pub(crate) struct Quads(pub(crate) Vec<VulkanInstance<u32>>);

impl VulkanSceneSource<u32> for Quads {
    fn place(&self, _width: u32, _height: u32, out: &mut dyn FnMut(VulkanInstance<u32>)) {
        for instance in &self.0 {
            out(*instance);
        }
    }
}

/// The checker as a pixel source.
struct CheckerBytes(Vec<u8>);

impl PixelSource for CheckerBytes {
    fn pixels(&self) -> &[u8] {
        &self.0
    }
}

/// One shown image, as the reference needs it.
#[derive(Clone)]
pub(crate) struct Shown {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Arc<Bytes>,
}

/// A kit, a ledger with its checker resident, and the pixels of everything shown.
pub(crate) struct Rig {
    pub(crate) kit: Kit,
    pub(crate) ledger: Option<TextureLedger<u32>>,
    pub(crate) shown: HashMap<u32, Shown>,
    pub(crate) max_quads: usize,
}

pub(crate) fn instance(key: u32, destination: [i32; 4], source: [f32; 4]) -> VulkanInstance<u32> {
    VulkanInstance {
        key,
        destination: DestinationRect {
            left: destination[0],
            top: destination[1],
            right: destination[2],
            bottom: destination[3],
        },
        source,
        tint: [255; 4],
        role: InstanceRole::Scene,
    }
}

pub(crate) const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

impl Rig {
    pub(crate) fn new(mode: Mode, max_textures: usize, extras: usize, max_quads: usize) -> Self {
        Self::with_limits(
            mode,
            max_textures,
            max_quads,
            TextureLimits::default(),
            LedgerLimits {
                max_extra_revisions: extras,
                ..LedgerLimits::default()
            },
        )
    }

    pub(crate) fn with_limits(
        mode: Mode,
        max_textures: usize,
        max_quads: usize,
        texture: TextureLimits,
        ledger_limits: LedgerLimits,
    ) -> Self {
        Self::with_hooks(
            mode,
            max_textures,
            max_quads,
            texture,
            ledger_limits,
            TextureTestHooks::default(),
        )
    }

    pub(crate) fn with_hooks(
        mode: Mode,
        max_textures: usize,
        max_quads: usize,
        texture: TextureLimits,
        ledger_limits: LedgerLimits,
        hooks: TextureTestHooks,
    ) -> Self {
        Self::with_kit(
            Kit::new(false),
            mode,
            max_textures,
            max_quads,
            texture,
            ledger_limits,
            hooks,
        )
    }

    /// A rig on `kit` (a case that holds frames makes it with the host-event feature).
    pub(crate) fn with_kit(
        kit: Kit,
        mode: Mode,
        max_textures: usize,
        max_quads: usize,
        texture: TextureLimits,
        ledger_limits: LedgerLimits,
        hooks: TextureTestHooks,
    ) -> Self {
        let ledger = TextureLedger::<u32>::start_with_binding(
            kit.context.clone(),
            texture,
            ledger_limits,
            max_textures,
            mode.choice(),
            TextureWakes::default(),
            hooks,
        )
        .expect("the ledger starts");
        match mode {
            Mode::Bindless => assert_eq!(
                ledger.bindless_slots(),
                SLOTS,
                "{mode:?}: this device passes the gate at {SLOTS}"
            ),
            Mode::PerRevision => assert_eq!(ledger.bindless_slots(), 0, "{mode:?}"),
            Mode::Auto(_) => {}
        }
        ledger
            .start_checker(64, 64, Arc::new(CheckerBytes(checker_pixels())))
            .expect("the checker is offered");
        let mut rig = Self {
            kit,
            ledger: Some(ledger),
            shown: HashMap::new(),
            max_quads,
        };
        rig.pump_until(|ledger, _| ledger.checker_progress() == CheckerProgress::Resident);
        rig
    }

    pub(crate) fn ledger(&self) -> &TextureLedger<u32> {
        self.ledger.as_ref().expect("the ledger exists")
    }

    /// Pumps until `done` is satisfied, failing after [`PATIENCE`].
    pub(crate) fn pump_until(
        &mut self,
        mut done: impl FnMut(&TextureLedger<u32>, &[LedgerEvent<u32>]) -> bool,
    ) -> Vec<LedgerEvent<u32>> {
        let mut events = Vec::new();
        let started = Instant::now();
        loop {
            let ledger = self.ledger.as_ref().expect("the ledger exists");
            ledger.pump(&mut self.kit.queue, &mut events);
            if done(ledger, &events) {
                return events;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "the condition never held; events so far: {} (first: {:?})",
                events.len(),
                events.first()
            );
            std::thread::sleep(PICK);
        }
    }

    /// Offers `pixels` as revision `revision` of `key`, pumps until it is prepared and commits it. Not adopted.
    pub(crate) fn prepare(
        &mut self,
        key: u32,
        revision: u64,
        width: u32,
        height: u32,
        pixels: &Arc<Bytes>,
    ) {
        self.ledger()
            .offer(
                key,
                revision,
                width,
                height,
                Arc::clone(pixels) as Arc<dyn PixelSource>,
            )
            .expect("the offer is admitted");
        self.pump_until(|_, events| {
            events.iter().any(|event| {
                matches!(event, LedgerEvent::Prepared { key: k, revision: r } if *k == key && *r == revision)
            })
        });
        self.ledger().commit(key, revision).expect("commit");
    }

    /// Adopts everything committed, at one boundary per call of the limit.
    pub(crate) fn adopt_all(&self) {
        let mut adopted = Vec::new();
        loop {
            let before = adopted.len();
            self.ledger().adopt(256, &mut adopted);
            if adopted.len() == before {
                break;
            }
        }
    }

    /// Shows `pixels` as the first revision of `key`.
    pub(crate) fn show(&mut self, key: u32, width: u32, height: u32, pixels: Arc<Bytes>) {
        self.prepare(key, 1, width, height, &pixels);
        self.adopt_all();
        self.shown.insert(
            key,
            Shown {
                width,
                height,
                pixels,
            },
        );
    }

    /// Draws `instances` off screen and returns the pixels with the counters.
    pub(crate) fn draw(
        &mut self,
        size: (u32, u32),
        clear: [f32; 3],
        filter: VulkanFilter,
        instances: Vec<VulkanInstance<u32>>,
    ) -> (Vec<u8>, ck_gpu_vulkan::FrameCounters) {
        let frame = VulkanFrame::new(1, filter, None, Some(Arc::new(Quads(instances))));
        let ledger = self.ledger.as_ref().expect("the ledger exists");
        readback_scene(
            &self.kit.context,
            &mut self.kit.queue,
            ledger,
            size,
            clear,
            &frame,
            self.max_quads,
        )
        .expect("the scene reads back")
    }

    /// Draws `frame` with the compatibility image `held` (the ledger's current hold), or reports why it was not drawn.
    pub(crate) fn try_draw(
        &mut self,
        size: (u32, u32),
        frame: &VulkanFrame<u32>,
        held: Option<HeldCompat<u32>>,
    ) -> Result<(Vec<u8>, ck_gpu_vulkan::FrameCounters), ck_gpu_vulkan::Error> {
        let ledger = self.ledger.as_ref().expect("the ledger exists");
        readback_scene_with_held(
            &self.kit.context,
            &mut self.kit.queue,
            ledger,
            size,
            [0.0; 3],
            frame,
            self.max_quads,
            held,
        )
    }

    pub(crate) fn finish(mut self) {
        let ledger = self.ledger.take().expect("the ledger exists");
        assert_eq!(
            ledger.shutdown(Instant::now() + PATIENCE),
            LedgerCleanup::Proven,
            "the end is proven"
        );
        drop(ledger);
        self.kit.finish();
    }
}

// ---- the CPU reference ----

/// A pixel of the reference: premultiplied RGBA8.
type Rgba = [u8; 4];

fn texel(image: &Shown, x: i64, y: i64) -> Rgba {
    let x = x.clamp(0, i64::from(image.width) - 1);
    let y = y.clamp(0, i64::from(image.height) - 1);
    let at = usize::try_from((y * i64::from(image.width) + x) * 4).expect("small");
    [
        image.pixels.0[at],
        image.pixels.0[at + 1],
        image.pixels.0[at + 2],
        image.pixels.0[at + 3],
    ]
}

/// Samples `image` at the texture coordinate `(u, v)` (fractions), clamped to the edge.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    reason = "image sides in these cases are tiny, and the bilinear weights read best with their usual letters"
)]
fn sample(image: &Shown, u: f32, v: f32, filter: VulkanFilter) -> [f32; 4] {
    match filter {
        VulkanFilter::Nearest => {
            let t = texel(
                image,
                (u * image.width as f32).floor() as i64,
                (v * image.height as f32).floor() as i64,
            );
            t.map(f32::from)
        }
        VulkanFilter::Linear => {
            let x = u * image.width as f32 - 0.5;
            let y = v * image.height as f32 - 0.5;
            let (x0, y0) = (x.floor(), y.floor());
            let (fx, fy) = (x - x0, y - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let (a, b, c, d) = (
                texel(image, x0, y0),
                texel(image, x0 + 1, y0),
                texel(image, x0, y0 + 1),
                texel(image, x0 + 1, y0 + 1),
            );
            let mut out = [0.0_f32; 4];
            for channel in 0..4 {
                let top = f32::from(a[channel]) * (1.0 - fx) + f32::from(b[channel]) * fx;
                let bottom = f32::from(c[channel]) * (1.0 - fx) + f32::from(d[channel]) * fx;
                out[channel] = top * (1.0 - fy) + bottom * fy;
            }
            out
        }
    }
}

/// The reference frame: the clear, then each instance in the order given, premultiplied source-over, each texture
/// sampled with `filter` (the checker, which the cases name by key `u32::MAX`, always nearest).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "pixel coordinates in these cases are small"
)]
pub(crate) fn reference(
    size: (u32, u32),
    clear: [f32; 3],
    filter: VulkanFilter,
    shown: &HashMap<u32, Shown>,
    checker: &Shown,
    instances: &[VulkanInstance<u32>],
) -> Vec<u8> {
    let (width, height) = size;
    let mut frame = vec![0_u8; width as usize * height as usize * 4];
    for pixel in frame.chunks_exact_mut(4) {
        pixel[0] = (clear[0] * 255.0).round() as u8;
        pixel[1] = (clear[1] * 255.0).round() as u8;
        pixel[2] = (clear[2] * 255.0).round() as u8;
        pixel[3] = 255;
    }
    for instance in instances {
        let (image, how) = shown
            .get(&instance.key)
            .map_or((checker, VulkanFilter::Nearest), |s| (s, filter));
        let d = instance.destination;
        let [su, sv, eu, ev] = instance.source;
        let (dw, dh) = ((d.right - d.left) as f32, (d.bottom - d.top) as f32);
        for y in d.top.max(0)..d.bottom.min(height as i32) {
            for x in d.left.max(0)..d.right.min(width as i32) {
                let u = su + ((x - d.left) as f32 + 0.5) / dw * (eu - su);
                let v = sv + ((y - d.top) as f32 + 0.5) / dh * (ev - sv);
                let mut source = sample(image, u, v, how);
                // The instance's premultiplied tint multiplies the premultiplied texel (a tint of 255 leaves it).
                for (channel, value) in source.iter_mut().enumerate() {
                    *value *= f32::from(instance.tint[channel]) / 255.0;
                }
                let at = (y as usize * width as usize + x as usize) * 4;
                let alpha = source[3] / 255.0;
                for channel in 0..4 {
                    let blended = source[channel] + f32::from(frame[at + channel]) * (1.0 - alpha);
                    frame[at + channel] = blended.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    frame
}

/// The checker as the reference needs it.
pub(crate) fn checker_image() -> Shown {
    Shown {
        width: 64,
        height: 64,
        pixels: Arc::new(Bytes(checker_pixels())),
    }
}

/// How many pixels differ by more than `tolerance` in any channel.
pub(crate) fn differing(a: &[u8], b: &[u8], tolerance: u8) -> usize {
    assert_eq!(a.len(), b.len());
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| {
            x.iter()
                .zip(y.iter())
                .any(|(p, q)| p.abs_diff(*q) > tolerance)
        })
        .count()
}

/// The identity an image encodes: its key in the three colour bytes, opaque.
pub(crate) fn identity_image(key: u32) -> Arc<Bytes> {
    let [r, g, b, _] = key.to_le_bytes();
    let mut bytes = Vec::with_capacity(32 * 32 * 4);
    for _ in 0..32 * 32 {
        bytes.extend_from_slice(&[r, g, b, 255]);
    }
    Arc::new(Bytes(bytes))
}

pub(crate) fn decode(pixel: &[u8]) -> u32 {
    u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0])
}

/// Uploads `textures` identity images (key `k` encodes `k`, 32 x 32), commits and adopts them, offering as the window has room;
/// returns how long it took.
pub(crate) fn upload_identities(rig: &mut Rig, textures: u32) -> Duration {
    let started = Instant::now();
    let mut next = 0_u32;
    let mut committed = 0_u32;
    let mut prepared: Vec<u32> = Vec::new();
    while committed < textures {
        // Offer as much as the window has room for.
        while next < textures && rig.ledger().room() > 0 {
            rig.ledger()
                .offer(
                    next,
                    1,
                    32,
                    32,
                    identity_image(next) as Arc<dyn PixelSource>,
                )
                .expect("the offer is admitted");
            next += 1;
        }
        let mut events = Vec::new();
        let ledger = rig.ledger.as_ref().expect("the ledger exists");
        ledger.pump(&mut rig.kit.queue, &mut events);
        for event in events {
            match event {
                LedgerEvent::Prepared { key, .. } => prepared.push(key),
                other => panic!("unexpected {other:?}"),
            }
        }
        for key in prepared.drain(..) {
            rig.ledger().commit(key, 1).expect("commit");
            committed += 1;
        }
        let mut adopted = Vec::new();
        rig.ledger().adopt(1_024, &mut adopted);
        assert!(
            started.elapsed() < Duration::from_secs(600),
            "the uploads stalled"
        );
        std::thread::sleep(Duration::from_micros(100));
    }
    rig.adopt_all();
    started.elapsed()
}

pub(crate) fn compat_instance(key: u32, destination: [i32; 4]) -> VulkanInstance<u32> {
    VulkanInstance {
        role: InstanceRole::Compat,
        ..instance(key, destination, WHOLE)
    }
}

pub(crate) fn compat_frame(key: u32, instances: Vec<VulkanInstance<u32>>) -> VulkanFrame<u32> {
    VulkanFrame::new(
        1,
        VulkanFilter::Nearest,
        None,
        Some(Arc::new(Quads(instances))),
    )
    .with_compat_key(Some(key))
}

// ---- the date readout's pixel font (CK-197) ----

/// A clear-colour channel as the byte the target holds.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is a fraction from 0 to 1, scaled to 0..=255 and rounded just before"
)]
fn byte(channel: f32) -> u8 {
    (channel * 255.0).round() as u8
}

/// The shipped font's PNG at `name` under `assets/ui/font`, decoded: its width, height and RGBA8 pixels.
fn font_png(name: &str) -> (u32, u32, Vec<u8>) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/ui/font")
        .join(name);
    let mut reader = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(&path).expect("the shipped font image"),
    ))
    .read_info()
    .expect("a PNG");
    let mut bytes = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut bytes).expect("a frame");
    assert_eq!(info.color_type, png::ColorType::Rgba, "{name}");
    assert_eq!(info.bit_depth, png::BitDepth::Eight, "{name}");
    bytes.truncate(info.buffer_size());
    (info.width, info.height, bytes)
}

/// "9 Oct 768" as the application's `font.layout` lays it out from the committed font (`apps/codekarl` pins the same literals):
/// the character, its x in font pixels and its glyph width. The string is 49 font pixels wide and every glyph 11 tall.
const READOUT: [(char, i32, u32); 7] = [
    ('9', 0, 5),
    ('O', 10, 5),
    ('c', 16, 5),
    ('t', 22, 4),
    ('7', 31, 5),
    ('6', 37, 5),
    ('8', 43, 5),
];

mod batch_and_identities;
mod compat_and_readout;
