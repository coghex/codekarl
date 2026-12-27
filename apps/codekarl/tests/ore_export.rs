//! The headless ore export at the real executable boundary.
#![expect(
    clippy::unwrap_used,
    reason = "Fixture setup and save decoding must fail the witness on errors."
)]

use std::{fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ck-ore-export-{}-{number}", std::process::id()));
        fs::create_dir(&path).expect("create unique fixture directory");
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture(scratch: &Scratch) -> PathBuf {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let map = scratch.0.join("assets/map/fixture");
    let scenario = scratch.0.join("assets/scenarios/fixture");
    let fonts = scratch.0.join("assets/ui/font");
    fs::create_dir_all(&map).unwrap();
    fs::create_dir_all(&scenario).unwrap();
    fs::create_dir_all(&fonts).unwrap();
    for entry in fs::read_dir(repo.join("tests/fixtures/map")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), map.join(entry.file_name())).unwrap();
    }
    fs::copy(map.join("fertility.png"), map.join("ore.png")).unwrap();
    let manifest = map.join("map.toml");
    let mut contents = fs::read_to_string(&manifest).unwrap();
    contents.push_str("material_iron_ore = \"ore.png\"\n");
    fs::write(manifest, contents).unwrap();
    fs::write(scenario.join("scenario.toml"), "id = \"fixture_768\"\nstart_seed = 768\nmap = \"fixture\"\nlocations = \"locations.toml\"\n[start]\nyear = 768\nmonth = 1\nday = 1\nhour = 0\n").unwrap();
    fs::write(scenario.join("locations.toml"), "").unwrap();
    for name in ["font.toml", "small.toml", "tiny.toml"] {
        fs::copy(
            repo.join("../../assets/ui/font").join(name),
            fonts.join(name),
        )
        .unwrap();
    }
    fs::copy(
        repo.join("../../assets/ui/theme.toml"),
        scratch.0.join("assets/ui/theme.toml"),
    )
    .unwrap();
    let config = scratch.0.join("config.toml");
    fs::write(
        &config,
        "[game]\nscenario = \"assets/scenarios/fixture\"\nsaves = \"saves\"\n",
    )
    .unwrap();
    config
}

#[test]
fn executable_exports_a_loaded_save_without_changing_it() {
    let scratch = Scratch::new();
    let config = fixture(&scratch);
    let save = scratch.0.join("game.cksave");
    let output = scratch.0.join("claims.png");
    let run = |args: &[&std::ffi::OsStr]| {
        Command::new(env!("CARGO_BIN_EXE_codekarl"))
            .args(args)
            .output()
            .unwrap()
    };
    let created = run(&[
        "--config".as_ref(),
        config.as_os_str(),
        "--headless".as_ref(),
        "--seed".as_ref(),
        "7".as_ref(),
        "--save".as_ref(),
        save.as_os_str(),
    ]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stdout)
    );
    let before = fs::read(&save).unwrap();
    let missing = run(&[
        "--config".as_ref(),
        config.as_os_str(),
        "--headless".as_ref(),
        "--export-ore-claims".as_ref(),
        output.as_os_str(),
    ]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(!output.exists());
    let overwrite = run(&[
        "--config".as_ref(),
        config.as_os_str(),
        "--headless".as_ref(),
        "--load".as_ref(),
        save.as_os_str(),
        "--export-ore-claims".as_ref(),
        save.as_os_str(),
    ]);
    assert_eq!(overwrite.status.code(), Some(2));
    assert_eq!(fs::read(&save).unwrap(), before);
    let bad_save = scratch.0.join("bad.cksave");
    fs::write(&bad_save, b"damaged").unwrap();
    let refused = run(&[
        "--config".as_ref(),
        config.as_os_str(),
        "--headless".as_ref(),
        "--load".as_ref(),
        bad_save.as_os_str(),
        "--export-ore-claims".as_ref(),
        output.as_os_str(),
    ]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(!output.exists());
    let exported = run(&[
        "--config".as_ref(),
        config.as_os_str(),
        "--headless".as_ref(),
        "--load".as_ref(),
        save.as_os_str(),
        "--export-ore-claims".as_ref(),
        output.as_os_str(),
    ]);
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stdout)
    );
    assert_eq!(fs::read(&save).unwrap(), before);
    let reader = png::Decoder::new(std::io::BufReader::new(fs::File::open(output).unwrap()))
        .read_info()
        .unwrap();
    assert_eq!((reader.info().width, reader.info().height), (4, 4));
}

// This fixture accepts only an empty stretch list and an empty list of lows and highs, as created by its tiny scenario.
struct SaveFixture {
    economy: ck_economy::EconomyState,
    characters: ck_characters::CharacterStore,
    stretches: std::collections::BTreeMap<u64, u8>,
    low_next: u64,
    lows: Vec<u8>,
    highs: Vec<u8>,
}
impl ck_sim::Canonical for SaveFixture {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.economy.encode(out)?;
        self.characters.encode(out)?;
        self.stretches.encode(out)?;
        self.low_next.encode(out)?;
        self.lows.encode(out)?;
        self.highs.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        Ok(Self {
            economy: ck_economy::EconomyState::decode(input)?,
            characters: ck_characters::CharacterStore::decode(input)?,
            stretches: std::collections::BTreeMap::decode(input)?,
            low_next: u64::decode(input)?,
            lows: Vec::decode(input)?,
            highs: Vec::decode(input)?,
        })
    }
}

fn add_location(scratch: &Scratch) {
    let map = scratch.0.join("assets/map/fixture");
    let terrain = fs::File::create(map.join("terrain.png")).unwrap();
    let mut terrain_png = png::Encoder::new(terrain, 4, 4);
    terrain_png.set_color(png::ColorType::Rgb);
    terrain_png.set_depth(png::BitDepth::Eight);
    let mut terrain_pixels = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            terrain_pixels.extend_from_slice(if (1..=2).contains(&x) && (1..=2).contains(&y) {
                &[0, 255, 0]
            } else {
                &[0, 0, 255]
            });
        }
    }
    terrain_png
        .write_header()
        .unwrap()
        .write_image_data(&terrain_pixels)
        .unwrap();
    let file = fs::File::create(map.join("ore.png")).unwrap();
    let mut png = png::Encoder::new(file, 4, 4);
    png.set_color(png::ColorType::Grayscale);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()
        .unwrap()
        .write_image_data(&[255; 16])
        .unwrap();
    fs::write(map.join("location_kinds.toml"), "[[kind]]\nid = \"town\"\nsizes = [1, 1]\ncatchment_m = [1]\nhouses = { count = [2], radius_cells_x256 = [256] }\nglyph = [\".#.\", \"#d#\", \".#.\"]\nlight = \"#d7c89b\"\ndark = \"#66583c\"\n[house]\nroof = \"#a9563b\"\nlight = \"#ece3cb\"\ndark = \"#2a2119\"\n").unwrap();
    let radius = 6_378_137.0_f64;
    let half = std::f64::consts::PI * radius;
    let longitude = (((23_884.0_f64 + 0.5) * 839.0 - half) / radius).to_degrees();
    let latitude = (2.0
        * ((half - (23_883.0_f64 + 0.5) * 839.0) / radius)
            .exp()
            .atan()
        - std::f64::consts::FRAC_PI_2)
        .to_degrees();
    let text = format!(
        "[[location]]\nid = \"town_a\"\nname = \"Test Place\"\nlat = {latitude}\nlon = {longitude}\nkind = \"town\"\nsize = 1\nbuildings = []\nsource = \"fixture\"\nconfidence = \"high\"\n"
    );
    fs::write(
        scratch.0.join("assets/scenarios/fixture/locations.toml"),
        text,
    )
    .unwrap();
}

fn economy_with_held_claim(
    rules: &ck_economy::Rules,
    location: &ck_map::Location,
    claim: &ck_economy::ore_claims::OreClaim,
) -> ck_economy::EconomyState {
    use std::collections::BTreeMap;
    let mut place = ck_economy::fixtures::place(rules, 1);
    place.id.clone_from(&location.id);
    ck_economy::fixtures::fishery(rules, &mut place);
    let method = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|item| item.id == "bog_ore_digging")
        .unwrap();
    let building = &mut place.buildings[0];
    building.units = 5;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.level_records.push(ck_economy::LevelRecord {
        ore_claim: Some(claim.saved().unwrap()),
        ore_factor_pm: claim.carry_factor_pm(),
        weight_pm: claim.carry_factor_pm(),
        boat: None,
        boat_wear: ck_economy::boat_wear::BoatWear::default(),
        paused: false,
        number: 0,
        method: u32::try_from(method).unwrap(),
        ground: None,
        paydays: 13,
        paydays_at_pause: None,
        paused_month: None,
        unpaid_work: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: ck_economy::upkeep::ShearMonth::default(),
        upkeep_year: BTreeMap::new(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
    });
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let (suitability, grazing) =
        ck_economy::derive_level_sums(rules, definition, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    let economy = ck_economy::fixtures::world(vec![place]);
    ck_economy::validate_level_records(rules, &economy).unwrap();
    economy
}

fn save_with_held_cell(scratch: &Scratch, path: &std::path::Path) -> usize {
    use ck_economy::ore_claims::{OreGrid, OreHolders, OreReach, OreSite};
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;
    let scenario = ck_map::load_scenario(scratch.0.join("assets/scenarios/fixture")).unwrap();
    let map = &scenario.map.data;
    let location = &scenario.locations[0];
    let ore = map.materials["iron_ore"].clone();
    let local = ore
        .iter()
        .zip(&scenario.catchment_owners)
        .zip(&map.cells)
        .filter(|((_, owner), cell)| {
            **owner == Some(0) && matches!(cell, ck_map::Surface::Land { .. })
        })
        .map(|((amount, _), _)| u64::from(*amount))
        .sum();
    let grid = Arc::new(OreGrid {
        width: map.crop.width,
        height: map.crop.height,
        ore_pm: ore,
        unowned_land: map
            .cells
            .iter()
            .zip(&scenario.catchment_owners)
            .map(|(cell, owner)| owner.is_none() && matches!(cell, ck_map::Surface::Land { .. }))
            .collect(),
        cut: ck_economy::ore_claims::free_ground::CutMap::default(),
    });
    let site = OreSite {
        x: u32::try_from(location.cell.x - map.crop.origin.x).unwrap(),
        y: u32::try_from(location.cell.y - map.crop.origin.y).unwrap(),
        row_scale: ck_map::ground_scale_for_row(i64::from(location.cell.y)),
        catchment_metres: 1,
    };
    let claim =
        ck_economy::ore_claims::choose_claim(local, &grid.nearby(site).unwrap(), &BTreeSet::new())
            .expect("fixture supplies one complete ore claim");
    let held = claim
        .cells
        .first()
        .expect("fixture needs an outside cell")
        .index;
    let rules = ck_economy::fixtures::shipped();
    let economy = economy_with_held_claim(&rules, location, &claim);
    let land = ck_economy::LandCounts {
        material_pm: BTreeMap::from([("iron_ore".into(), local)]),
        ore_reach: Some(OreReach {
            piece: None,
            across: None,
            grid,
            site,
            place: 0,
            holders: Arc::new(OreHolders::default()),
        }),
        ..ck_economy::LandCounts::default()
    };
    ck_economy::ore_claims::validate_saved_claims(
        &rules,
        &BTreeMap::from([(location.id.clone(), land)]),
        &economy,
    )
    .unwrap();
    replace_economy(scratch, path, economy);
    held
}

fn replace_economy(scratch: &Scratch, path: &std::path::Path, economy: ck_economy::EconomyState) {
    let bytes = fs::read(path).unwrap();
    let header = ck_sim::SaveHeader::read_from(&mut bytes.as_slice()).unwrap();
    let [scenario_hash, map_hash, scripts_hash, rules_hash] =
        header.content_hashes.map(Option::unwrap);
    let expected = ck_sim::Expected {
        build: header.build.unwrap(),
        scenario_hash,
        map_hash,
        scripts_hash,
        rules_hash,
    };
    let stage = scratch.0.join("read-sections");
    let (mut save, sections) = ck_sim::Save::<SaveFixture>::read_with_sections(
        &mut bytes.as_slice(),
        &expected,
        &stage,
        &[*b"ARCH", *b"LOGS"],
    )
    .unwrap();
    assert!(
        save.state.stretches.is_empty()
            && save.state.lows.is_empty()
            && save.state.highs.is_empty()
    );
    save.state.economy = economy;
    let mut arch = fs::File::open(&sections[0]).unwrap();
    let mut logs = fs::File::open(&sections[1]).unwrap();
    let mut output = Vec::new();
    save.write_with_sections(
        &mut output,
        &mut [
            (*b"ARCH", arch.metadata().unwrap().len(), &mut arch),
            (*b"LOGS", logs.metadata().unwrap().len(), &mut logs),
        ],
    )
    .unwrap();
    fs::write(path, output).unwrap();
}

#[test]
fn executable_colours_a_held_cell_from_the_saved_game() {
    let scratch = Scratch::new();
    let config = fixture(&scratch);
    add_location(&scratch);
    let save = scratch.0.join("held.cksave");
    let output = scratch.0.join("held.png");
    let run = |args: &[&std::ffi::OsStr]| {
        Command::new(env!("CARGO_BIN_EXE_codekarl"))
            .args(args)
            .output()
            .unwrap()
    };
    let created = run(&[
        "--config".as_ref(),
        config.as_os_str(),
        "--headless".as_ref(),
        "--seed".as_ref(),
        "7".as_ref(),
        "--save".as_ref(),
        save.as_os_str(),
    ]);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stdout)
    );
    let held = save_with_held_cell(&scratch, &save);
    let before = fs::read(&save).unwrap();
    let exported = run(&[
        "--config".as_ref(),
        config.as_os_str(),
        "--headless".as_ref(),
        "--load".as_ref(),
        save.as_os_str(),
        "--export-ore-claims".as_ref(),
        output.as_os_str(),
    ]);
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stdout)
    );
    assert_eq!(fs::read(&save).unwrap(), before);
    let mut reader = png::Decoder::new(std::io::BufReader::new(fs::File::open(output).unwrap()))
        .read_info()
        .unwrap();
    assert_eq!((reader.info().width, reader.info().height), (4, 4));
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    let pixel = &pixels[held * 3..held * 3 + 3];
    assert_eq!(
        pixel,
        &[125, 120, 168],
        "held cell has town_a's stable colour"
    );
    let marker = 18;
    assert_eq!(&pixels[marker..marker + 3], &[255, 255, 255]);
}
