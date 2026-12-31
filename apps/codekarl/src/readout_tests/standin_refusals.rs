//! Text line font choice and strict scene stand-in refusal/recording parity tests.

use super::strict_scene::StrictScene;
use super::*;

#[test]
fn a_text_line_keeps_its_font_choice_and_four_argument_lines_stay_standard() {
    let readout = Readout::script(
        r"
local text = require('lib.text')
local small = text.line(0, 0, nil, nil, 'small')
text.set(small, 'oats')
local standard = text.line(0, 20)
text.set(standard, 'a')
        ",
    );
    let creates: Vec<_> = readout
        .entries()
        .into_iter()
        .filter(|line| line.starts_with("create "))
        .collect();
    assert!(
        creates
            .iter()
            .any(|line| line == "create q1 ui/font/small/U+006F.png 0 0 8 18"),
        "small font's first glyph and 9 * P height: {creates:?}"
    );
    assert!(
        creates
            .iter()
            .any(|line| line == "create q5 ui/font/glyphs/U+0061.png 0 20 10 22"),
        "four-argument line remains standard at 11 * P height: {creates:?}"
    );
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "HostFunction arguments use Option to represent Lua nil"
)]
fn value(value: ConfigValue) -> Option<ConfigValue> {
    Some(value)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "HostFunction arguments use Option to represent Lua nil"
)]
fn string(value: &str) -> Option<ConfigValue> {
    Some(ConfigValue::String(value.to_owned()))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "HostFunction arguments use Option to represent Lua nil"
)]
fn number(value: f64) -> Option<ConfigValue> {
    Some(ConfigValue::Float(value))
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> ConfigValue {
    ConfigValue::Table(BTreeMap::from([
        ("x".to_owned(), ConfigValue::Float(x)),
        ("y".to_owned(), ConfigValue::Float(y)),
        ("width".to_owned(), ConfigValue::Float(width)),
        ("height".to_owned(), ConfigValue::Float(height)),
    ]))
}

fn test_strict_scene() -> (StrictScene, Log, Log) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let tints = Arc::new(Mutex::new(Vec::new()));
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    (
        StrictScene::new(&log, &tints, &assets, Arc::default()),
        log,
        tints,
    )
}

fn assert_refusal_matches_real(
    scene: &StrictScene,
    name: &str,
    arguments: &[Option<ConfigValue>],
    log: &Log,
    tints: &Log,
) {
    let before_log = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let before_tints = tints.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let standin = scene.call(name, arguments);
    let real = scene.call_real(name, arguments);
    let (Err(standin_error), Err(real_error)) = (standin, real) else {
        panic!("{name} {arguments:?}: stand-in and real call must both refuse")
    };
    assert_eq!(standin_error, real_error, "{name} {arguments:?}");
    assert_eq!(
        *log.lock().unwrap_or_else(PoisonError::into_inner),
        before_log,
        "a refusal must not append geometry records"
    );
    assert_eq!(
        *tints.lock().unwrap_or_else(PoisonError::into_inner),
        before_tints,
        "a refusal must not append tint records"
    );
}

fn seed_group(scene: &StrictScene) -> String {
    match scene
        .call("create_group", &[])
        .expect("a group is created")
        .as_slice()
    {
        [ConfigValue::String(group)] => group.clone(),
        other => panic!("unexpected group result: {other:?}"),
    }
}

fn seed_quad(scene: &StrictScene, group: Option<&str>) -> (String, String) {
    let texture = scene
        .call("texture.load", &[string("ui/font/glyphs/U+0061.png")])
        .expect("the fixture texture loads");
    let [ConfigValue::String(texture)] = texture.as_slice() else {
        panic!("unexpected texture result: {texture:?}");
    };
    let mut table = BTreeMap::from([
        ("texture".to_owned(), ConfigValue::String(texture.clone())),
        ("x".to_owned(), ConfigValue::Float(1.0)),
        ("y".to_owned(), ConfigValue::Float(2.0)),
        ("width".to_owned(), ConfigValue::Float(3.0)),
        ("height".to_owned(), ConfigValue::Float(4.0)),
    ]);
    if let Some(group) = group {
        table.insert("group".to_owned(), ConfigValue::String(group.to_owned()));
    }
    let quad = scene
        .call("create_quad", &[value(ConfigValue::Table(table))])
        .expect("the fixture quad is created");
    let [ConfigValue::String(quad)] = quad.as_slice() else {
        panic!("unexpected quad result: {quad:?}");
    };
    (quad.clone(), texture.clone())
}

/// Coverage map: arity/type and rule-specific refusals exercise every readout render stand-in and texture.load;
/// the paired calls use the same backing writer/service, with rig aliases translated to their real handles.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one refusal matrix keeps parity cases grouped by the single stand-in contract"
)]
fn every_readout_render_and_texture_standin_matches_the_real_refusal() {
    let (scene, log, tints) = test_strict_scene();
    let group = seed_group(&scene);
    let (quad, texture) = seed_quad(&scene, Some(&group));

    // create_group, create_quad and texture.load: arity, type, geometry, tint, texture and group checks.
    for (name, args) in [
        ("create_group", vec![string("unexpected")]),
        ("create_quad", vec![]),
        ("create_quad", vec![string("bad"), string("extra")]),
        ("create_quad", vec![string("not a table")]),
        (
            "create_quad",
            vec![value(ConfigValue::Table(BTreeMap::from([
                (
                    "texture".to_owned(),
                    ConfigValue::String("t:unknown.png".to_owned()),
                ),
                ("width".to_owned(), ConfigValue::Float(1.0)),
                ("height".to_owned(), ConfigValue::Float(1.0)),
            ])))],
        ),
        (
            "create_quad",
            vec![value(ConfigValue::Table(BTreeMap::from([
                ("texture".to_owned(), ConfigValue::String(texture.clone())),
                ("x".to_owned(), ConfigValue::Float(0.0)),
                ("y".to_owned(), ConfigValue::Float(0.0)),
                ("width".to_owned(), ConfigValue::Float(0.0)),
                ("height".to_owned(), ConfigValue::Float(1.0)),
            ])))],
        ),
        (
            "create_quad",
            vec![value(ConfigValue::Table(BTreeMap::from([
                ("texture".to_owned(), ConfigValue::String(texture.clone())),
                ("width".to_owned(), ConfigValue::Float(1.0)),
                ("height".to_owned(), ConfigValue::Float(1.0)),
                ("tint".to_owned(), ConfigValue::String("red".to_owned())),
            ])))],
        ),
        (
            "create_quad",
            vec![value(ConfigValue::Table(BTreeMap::from([
                ("texture".to_owned(), ConfigValue::String(texture.clone())),
                ("width".to_owned(), ConfigValue::Float(1.0)),
                ("height".to_owned(), ConfigValue::Float(1.0)),
                ("group".to_owned(), ConfigValue::String("g999".to_owned())),
            ])))],
        ),
        ("texture.load", vec![]),
        ("texture.load", vec![value(ConfigValue::Integer(3))]),
        ("texture.load", vec![string("../escape.png")]),
        ("texture.load", vec![string("a.png"), string("extra")]),
    ] {
        assert_refusal_matches_real(&scene, name, &args, &log, &tints);
    }

    // raise_groups: shape, member type, unknown and tombstoned group names.
    let stale_group = seed_group(&scene);
    scene
        .call("destroy_group", &[string(&stale_group)])
        .expect("the group is destroyed");
    for args in [
        vec![],
        vec![string("a"), string("b")],
        vec![value(ConfigValue::Array(vec![ConfigValue::Integer(1)]))],
        vec![value(ConfigValue::Array(vec![ConfigValue::String(
            "g999".to_owned(),
        )]))],
        vec![value(ConfigValue::Array(vec![ConfigValue::String(
            stale_group.clone(),
        )]))],
    ] {
        assert_refusal_matches_real(&scene, "raise_groups", &args, &log, &tints);
    }

    // set_hit: arity, key/rectangle types and values, plus unknown and tombstoned optional groups.
    for args in [
        vec![string("bad")],
        vec![
            string("bad"),
            value(ConfigValue::Array(vec![])),
            string("g1"),
            string("extra"),
        ],
        vec![
            value(ConfigValue::Integer(1)),
            value(ConfigValue::Array(vec![])),
        ],
        vec![string("bad:key"), value(ConfigValue::Array(vec![]))],
        vec![
            string("valid"),
            value(ConfigValue::Array(vec![ConfigValue::Integer(1)])),
        ],
        vec![
            string("valid"),
            value(ConfigValue::Array(vec![rect(0.0, 0.0, 0.0, 1.0)])),
        ],
        vec![
            string("valid"),
            value(ConfigValue::Array(vec![])),
            string("g999"),
        ],
        vec![
            string("valid"),
            value(ConfigValue::Array(vec![])),
            string(&stale_group),
        ],
    ] {
        assert_refusal_matches_real(&scene, "set_hit", &args, &log, &tints);
    }

    // Quad calls: arity/type, real rectangle/tint checks and unknown/destroyed handle checks.
    let stale_quad = seed_quad(&scene, None).0;
    scene
        .call("destroy_quad", &[string(&stale_quad)])
        .expect("the quad is destroyed");
    for (name, args) in [
        ("set_position", vec![string(&quad), number(1.0)]),
        (
            "set_position",
            vec![string(&quad), number(1.0), number(2.0), number(3.0)],
        ),
        (
            "set_position",
            vec![value(ConfigValue::Integer(1)), number(1.0), number(2.0)],
        ),
        (
            "set_position",
            vec![
                string(&quad),
                value(ConfigValue::String("x".to_owned())),
                number(2.0),
            ],
        ),
        (
            "set_position",
            vec![string(&quad), number(f64::INFINITY), number(2.0)],
        ),
        (
            "set_position",
            vec![string("q999"), number(1.0), number(2.0)],
        ),
        (
            "set_position",
            vec![string(&stale_quad), number(1.0), number(2.0)],
        ),
        (
            "set_rect",
            vec![string(&quad), number(1.0), number(2.0), number(3.0)],
        ),
        (
            "set_rect",
            vec![
                string(&quad),
                number(1.0),
                number(2.0),
                number(3.0),
                number(4.0),
                number(5.0),
            ],
        ),
        (
            "set_rect",
            vec![
                string(&quad),
                string("x"),
                number(2.0),
                number(3.0),
                number(4.0),
            ],
        ),
        (
            "set_rect",
            vec![
                string(&quad),
                number(1.0),
                number(2.0),
                number(0.0),
                number(4.0),
            ],
        ),
        (
            "set_rect",
            vec![
                string("q999"),
                number(1.0),
                number(2.0),
                number(3.0),
                number(4.0),
            ],
        ),
        (
            "set_rect",
            vec![
                string(&stale_quad),
                number(1.0),
                number(2.0),
                number(3.0),
                number(4.0),
            ],
        ),
        ("set_tint", vec![string(&quad)]),
        (
            "set_tint",
            vec![string(&quad), string("red"), string("extra")],
        ),
        (
            "set_tint",
            vec![value(ConfigValue::Integer(1)), string("#ffffff")],
        ),
        ("set_tint", vec![string(&quad), string("#fffff")]),
        ("set_tint", vec![string("q999"), string("#ffffff")]),
        ("set_tint", vec![string(&stale_quad), string("#ffffff")]),
        ("destroy_quad", vec![]),
        ("destroy_quad", vec![string(&quad), string("extra")]),
        ("destroy_quad", vec![value(ConfigValue::Integer(1))]),
        ("destroy_quad", vec![string("q999")]),
        ("destroy_quad", vec![string(&stale_quad)]),
    ] {
        assert_refusal_matches_real(&scene, name, &args, &log, &tints);
    }

    // Group calls: arity/type, clips/number/bool validation, and unknown/destroyed handles.
    let live_group = seed_group(&scene);
    for (name, args) in [
        ("set_group_clip", vec![string(&live_group)]),
        (
            "set_group_clip",
            vec![
                string(&live_group),
                value(rect(0.0, 0.0, -1.0, 2.0)),
                string("extra"),
            ],
        ),
        (
            "set_group_clip",
            vec![
                value(ConfigValue::Integer(1)),
                value(rect(0.0, 0.0, 1.0, 1.0)),
            ],
        ),
        (
            "set_group_clip",
            vec![string(&live_group), string("not a clip")],
        ),
        (
            "set_group_clip",
            vec![string(&live_group), value(rect(0.0, 0.0, -1.0, 2.0))],
        ),
        (
            "set_group_clip",
            vec![string("g999"), value(rect(0.0, 0.0, 1.0, 1.0))],
        ),
        (
            "set_group_clip",
            vec![string(&stale_group), value(rect(0.0, 0.0, 1.0, 1.0))],
        ),
        ("set_group_offset", vec![string(&live_group), number(1.0)]),
        (
            "set_group_offset",
            vec![string(&live_group), number(1.0), number(2.0), number(3.0)],
        ),
        (
            "set_group_offset",
            vec![
                string(&live_group),
                value(ConfigValue::String("x".to_owned())),
                number(2.0),
            ],
        ),
        (
            "set_group_offset",
            vec![string(&live_group), number(f64::INFINITY), number(2.0)],
        ),
        (
            "set_group_offset",
            vec![string("g999"), number(1.0), number(2.0)],
        ),
        (
            "set_group_offset",
            vec![string(&stale_group), number(1.0), number(2.0)],
        ),
        ("set_group_visible", vec![string(&live_group)]),
        (
            "set_group_visible",
            vec![
                string(&live_group),
                value(ConfigValue::Bool(true)),
                string("extra"),
            ],
        ),
        (
            "set_group_visible",
            vec![string(&live_group), string("yes")],
        ),
        (
            "set_group_visible",
            vec![string("g999"), value(ConfigValue::Bool(true))],
        ),
        (
            "set_group_visible",
            vec![string(&stale_group), value(ConfigValue::Bool(true))],
        ),
        ("destroy_group", vec![]),
        ("destroy_group", vec![string(&live_group), string("extra")]),
        ("destroy_group", vec![value(ConfigValue::Integer(1))]),
        ("destroy_group", vec![string("g999")]),
        ("destroy_group", vec![string(&stale_group)]),
    ] {
        assert_refusal_matches_real(&scene, name, &args, &log, &tints);
    }
}

#[test]
fn strict_readout_standins_keep_the_accepted_call_records() {
    let (scene, log, tints) = test_strict_scene();
    let group = seed_group(&scene);
    let (quad, _texture) = seed_quad(&scene, Some(&group));
    scene
        .call(
            "raise_groups",
            &[value(ConfigValue::Array(vec![ConfigValue::String(
                group.clone(),
            )]))],
        )
        .expect("a known group can be raised");
    scene
        .call(
            "set_hit",
            &[
                string("panel"),
                value(ConfigValue::Array(vec![rect(1.0, 2.0, 3.0, 4.0)])),
                string(&group),
            ],
        )
        .expect("a valid hit region is recorded");
    scene
        .call("set_position", &[string(&quad), number(5.0), number(6.0)])
        .expect("position is accepted");
    scene
        .call(
            "set_rect",
            &[
                string(&quad),
                number(1.0),
                number(2.0),
                number(3.0),
                number(4.0),
            ],
        )
        .expect("rect is accepted");
    scene
        .call("set_tint", &[string(&quad), string("#abcdef")])
        .expect("tint is accepted");
    scene
        .call(
            "set_group_clip",
            &[string(&group), value(rect(0.0, 0.0, 10.0, 10.0))],
        )
        .expect("clip is accepted");
    scene
        .call(
            "set_group_offset",
            &[string(&group), number(7.0), number(8.0)],
        )
        .expect("offset is accepted");
    scene
        .call(
            "set_group_visible",
            &[string(&group), value(ConfigValue::Bool(false))],
        )
        .expect("visibility is accepted");
    scene
        .call("destroy_quad", &[string(&quad)])
        .expect("quad is destroyed");
    scene
        .call("destroy_group", &[string(&group)])
        .expect("group is destroyed");
    assert_eq!(
        *log.lock().unwrap_or_else(PoisonError::into_inner),
        [
            "create_group g1",
            "load ui/font/glyphs/U+0061.png",
            "create q1 ui/font/glyphs/U+0061.png 1 2 3 4",
            "set_hit panel 1 2 3 4",
            "set_position q1 5 6",
            "set_rect q1 1 2 3 4",
            "set_group_clip g1 Table({\"height\": Float(10.0), \"width\": Float(10.0), \"x\": Float(0.0), \"y\": Float(0.0)})",
            "set_group_offset g1 7 8",
            "set_group_visible g1 false",
            "destroy q1",
            "destroy_group g1",
        ]
    );
    assert_eq!(
        *tints.lock().unwrap_or_else(PoisonError::into_inner),
        ["set_tint q1 #abcdef"]
    );
}
