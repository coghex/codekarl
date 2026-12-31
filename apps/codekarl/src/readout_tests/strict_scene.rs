//! Strict recording scene stand-in mirroring real `SceneBridge` and `ResourceService` validation.

use super::*;

#[derive(Default)]
struct Names {
    quads: HashMap<String, String>,
    groups: HashMap<String, String>,
    textures: HashMap<String, String>,
    quad_count: usize,
    group_count: usize,
    foreign_quad: String,
    foreign_group: String,
    foreign_texture: String,
}

pub(super) fn test_bridge() -> Arc<SceneBridge> {
    struct Sink;
    impl QuadSink for Sink {
        fn publish(&self, _snapshot: Snapshot) -> Option<Snapshot> {
            None
        }
    }
    let bridge = SceneBridge::new(Filter::Nearest);
    bridge
        .attach(
            &WindowDesc {
                title: "UI rig".to_owned(),
                width: 200,
                height: 100,
                clear: [0.0; 3],
                ..WindowDesc::default()
            },
            PixelSize {
                width: 200,
                height: 100,
            },
            Arc::new(Sink),
        )
        .expect("the readout scene attaches");
    bridge
}

pub(super) struct StrictScene {
    calls: HashMap<&'static str, HostFunction>,
    texture_load: HostFunction,
    names: Arc<Mutex<Names>>,
    log: Log,
    tints: Log,
    observer: SceneCalls,
}

impl StrictScene {
    pub(super) fn new(
        log: &Log,
        tints: &Log,
        assets: &std::path::Path,
        observer: SceneCalls,
    ) -> Self {
        let service = ResourceService::with_assets(
            ResourceLimits::DEFAULT,
            Mode::Headless,
            ServiceWakes::default(),
            Some(Assets::new(assets.to_path_buf())),
        )
        .expect("the readout resource service");
        let bridge = test_bridge();
        let writer = bridge.take_writer().expect("the readout scene writer");
        let (calls, _end) = crate::render_api::test_calls(
            Some(assets.to_path_buf()),
            writer,
            None,
            service.clone(),
        );
        let calls: HashMap<_, _> = calls.into_iter().collect();

        // Unknown rig names use valid handles from a different registry/service. The real API supplies the refusal.
        let mut foreign_writer = test_bridge().take_writer().expect("a foreign scene writer");
        let foreign_group = foreign_writer
            .create_group()
            .expect("a foreign group")
            .token()
            .to_string();
        let texture_key = service
            .load("ui/font/glyphs/U+0061.png")
            .expect("a texture key");
        let texture_ref = service.retain(texture_key).expect("a texture reference");
        let foreign_quad = foreign_writer
            .create_quad(texture_ref, 0.0, 0.0, 1.0, 1.0)
            .expect("a foreign quad")
            .token()
            .to_string();
        let foreign_service = ResourceService::with_assets(
            ResourceLimits::DEFAULT,
            Mode::Headless,
            ServiceWakes::default(),
            Some(Assets::new(assets.to_path_buf())),
        )
        .expect("the foreign resource service");
        let foreign_texture = foreign_service
            .load("ui/font/glyphs/U+0061.png")
            .expect("a foreign texture")
            .token()
            .to_string();
        let names = Arc::new(Mutex::new(Names {
            foreign_quad,
            foreign_group,
            foreign_texture,
            ..Names::default()
        }));

        Self {
            calls,
            texture_load: crate::texture_api::test_load_call(service),
            names,
            log: Arc::clone(log),
            tints: Arc::clone(tints),
            observer,
        }
    }

    pub(super) fn call(
        &self,
        name: &str,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        if name == "texture.load" {
            let result = (self.texture_load)(arguments)?;
            let result = record_load(arguments, &result, &self.names, &self.log);
            self.observer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(ObservedHostCall {
                    name: name.to_owned(),
                    arguments: arguments.to_vec(),
                    result: result.clone(),
                });
            return Ok(result);
        }
        let real = self
            .calls
            .get(name)
            .ok_or_else(|| format!("unknown test call {name}"))?;
        let translated = translate(name, arguments, &self.names);
        let result = real(&translated)?;
        let result = record_success(
            name,
            arguments,
            &result,
            &self.names,
            &self.log,
            &self.tints,
        )?;
        self.observer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ObservedHostCall {
                name: format!("render.{name}"),
                arguments: arguments.to_vec(),
                result: result.clone(),
            });
        Ok(result)
    }

    pub(super) fn call_real(
        &self,
        name: &str,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        if name == "texture.load" {
            return (self.texture_load)(arguments);
        }
        let real = self
            .calls
            .get(name)
            .ok_or_else(|| format!("unknown test call {name}"))?;
        real(&translate(name, arguments, &self.names))
    }

    fn extensions(self: &Arc<Self>) -> Vec<Extension> {
        let mut render = Extension::new("render");
        for name in [
            "create_group",
            "raise_groups",
            "create_quad",
            "set_hit",
            "set_hit_tag",
            "set_position",
            "set_rect",
            "set_tint",
            "set_group_clip",
            "set_group_offset",
            "set_group_visible",
            "destroy_group",
            "destroy_quad",
        ] {
            let scene = Arc::clone(self);
            render = render.function(name, Arc::new(move |arguments| scene.call(name, arguments)));
        }
        let scene = Arc::clone(self);
        let texture = Extension::new("texture").function(
            "load",
            Arc::new(move |arguments| scene.call("texture.load", arguments)),
        );
        vec![render, texture]
    }
}

fn translate(
    name: &str,
    arguments: &[Option<ConfigValue>],
    names: &Arc<Mutex<Names>>,
) -> Vec<Option<ConfigValue>> {
    let names = names.lock().unwrap_or_else(PoisonError::into_inner);
    let map = |value: &ConfigValue, kind: &str| {
        let ConfigValue::String(alias) = value else {
            return value.clone();
        };
        let real = match kind {
            "quad" => names.quads.get(alias).unwrap_or(&names.foreign_quad),
            "group" => names.groups.get(alias).unwrap_or(&names.foreign_group),
            "texture" => names.textures.get(alias).unwrap_or(&names.foreign_texture),
            _ => unreachable!("known handle kind"),
        };
        ConfigValue::String(real.clone())
    };
    let mut values = arguments.to_vec();
    let mut at = |index: usize, kind: &str| {
        if let Some(Some(value)) = values.get_mut(index) {
            *value = map(value, kind);
        }
    };
    match name {
        "create_quad" => {
            if let Some(Some(ConfigValue::Table(table))) = values.first_mut() {
                for key in ["texture", "group"] {
                    if let Some(value) = table.get(key) {
                        table.insert(
                            key.to_owned(),
                            map(value, if key == "texture" { "texture" } else { "group" }),
                        );
                    }
                }
            }
        }
        "raise_groups" => {
            if let Some(Some(ConfigValue::Array(items))) = values.first_mut() {
                for item in items {
                    *item = map(item, "group");
                }
            }
        }
        "set_hit" => at(2, "group"),
        "set_position" | "set_rect" | "set_tint" | "destroy_quad" => at(0, "quad"),
        "set_group_clip" | "set_group_offset" | "set_group_visible" | "destroy_group" => {
            at(0, "group");
        }
        _ => {}
    }
    values
}

fn record_success(
    name: &str,
    arguments: &[Option<ConfigValue>],
    result: &[ConfigValue],
    names: &Arc<Mutex<Names>>,
    log: &Log,
    tints: &Log,
) -> Result<Vec<ConfigValue>, String> {
    match name {
        "create_group" => {
            let Some(ConfigValue::String(real)) = result.first() else {
                return Err("render.create_group: real handler returned no token".to_owned());
            };
            let alias = {
                let mut names = names.lock().unwrap_or_else(PoisonError::into_inner);
                names.group_count += 1;
                let alias = format!("g{}", names.group_count);
                names.groups.insert(alias.clone(), real.clone());
                alias
            };
            push(log, format!("create_group {alias}"));
            Ok(vec![ConfigValue::String(alias)])
        }
        "create_quad" => {
            let Some(ConfigValue::String(real)) = result.first() else {
                return Err("render.create_quad: real handler returned no token".to_owned());
            };
            let alias = {
                let mut names = names.lock().unwrap_or_else(PoisonError::into_inner);
                names.quad_count += 1;
                let alias = format!("q{}", names.quad_count);
                names.quads.insert(alias.clone(), real.clone());
                alias
            };
            if let Some(Some(table)) = arguments.first() {
                let texture = field(table, "texture");
                push(
                    log,
                    format!(
                        "create {alias} {} {} {} {} {}",
                        texture.trim_start_matches("t:"),
                        field(table, "x"),
                        field(table, "y"),
                        field(table, "width"),
                        field(table, "height")
                    ),
                );
                let tint = field(table, "tint");
                if !tint.is_empty() {
                    push(tints, format!("create {alias} {tint}"));
                }
            }
            Ok(vec![ConfigValue::String(alias)])
        }
        "raise_groups" => Ok(result.to_vec()),
        "set_hit" => {
            if let Some(Some(ConfigValue::String(key))) = arguments.first() {
                match arguments.get(1).and_then(Option::as_ref) {
                    Some(ConfigValue::Array(rects)) => {
                        for rect in rects {
                            push(
                                log,
                                format!(
                                    "set_hit {key} {} {} {} {}",
                                    field(rect, "x"),
                                    field(rect, "y"),
                                    field(rect, "width"),
                                    field(rect, "height")
                                ),
                            );
                        }
                    }
                    _ => push(log, format!("set_hit {key} nil")),
                }
            }
            Ok(result.to_vec())
        }
        other => {
            let target = if other == "set_tint" { tints } else { log };
            let rendered: Vec<String> = arguments.iter().flatten().map(show).collect();
            let label = if other == "destroy_quad" {
                "destroy"
            } else {
                other
            };
            push(
                target,
                format!("{label} {}", rendered.join(" "))
                    .trim_end()
                    .to_owned(),
            );
            Ok(result.to_vec())
        }
    }
}

fn record_load(
    arguments: &[Option<ConfigValue>],
    result: &[ConfigValue],
    names: &Arc<Mutex<Names>>,
    log: &Log,
) -> Vec<ConfigValue> {
    let (Some(Some(ConfigValue::String(name))), Some(ConfigValue::String(real))) =
        (arguments.first(), result.first())
    else {
        return result.to_vec();
    };
    let alias = format!("t:{name}");
    names
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .textures
        .insert(alias.clone(), real.clone());
    push(log, format!("load {name}"));
    vec![ConfigValue::String(alias)]
}

pub(super) fn observed_scene(
    log: &Log,
    tints: &Log,
    assets: &std::path::Path,
    observer: SceneCalls,
) -> Vec<Extension> {
    Arc::new(StrictScene::new(log, tints, assets, observer)).extensions()
}
