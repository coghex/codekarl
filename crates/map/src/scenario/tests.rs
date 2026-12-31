use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{
    BuildingKind, Confidence, HouseStyle, Location, LocationKind, LocationKinds, PreparedLocations,
    ScenarioStart, compute_catchments, ground_scales, load_scenario, prepare_locations,
    prepare_markers,
};
use crate::{Cell, Crop, MapData, Rgba8, STEP_SIZE, Surface, TerrainStyle, WorldPixel};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    scenario: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("ck-map-scenario-{}-{id}", std::process::id()));
        let scenario = root.join("scenarios/test_768");
        let map = root.join("map/fixture");
        fs::create_dir_all(&scenario).expect("create scenario directory");
        fs::create_dir_all(&map).expect("create shared map directory");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-data/valid");
        for name in [
            "map.toml",
            "terrain.toml",
            "rivers.toml",
            "terrain.png",
            "fertility.png",
            "elevation.png",
            "climate_temperature.png",
            "climate_half_range.png",
            "climate_sea_nearness.png",
            "climate_gdd.png",
            "climate_rainfall.png",
            "climate_glacier.png",
        ] {
            fs::copy(source.join(name), map.join(name)).expect("copy map fixture");
        }
        fs::write(
            scenario.join("scenario.toml"),
            "id = \"test_768\"
start_seed = 768
map = \"fixture\"
locations = \"locations.toml\"
[start]
year = 768
month = 10
day = 9
hour = 0
",
        )
        .expect("write scenario");
        fs::write(
            map.join("location_kinds.toml"),
            "[[kind]]
id = \"town\"
sizes = [1, 2]
catchment_m = [839, 2000]
houses = { count = [2, 3], radius_cells_x256 = [256, 512] }
glyph = [\".#.\", \"#d#\", \".#.\"]
light = \"#d7c89b\"
dark = \"#66583c\"
[[building]]
id = \"church\"
glyph = [\"#\"]
light = \"#ffffff\"
dark = \"#000000\"
[house]
roof = \"#a9563b\"
light = \"#ece3cb\"
dark = \"#2a2119\"
",
        )
        .expect("write kinds");
        let land = lat_lon_for_cell(23_884, 23_883);
        let mountain = lat_lon_for_cell(23_884, 23_884);
        fs::write(scenario.join("locations.toml"), format!("[[location]]\nid = \"town_a\"\nname = \"Test Place\"\nlat = {}\nlon = {}\nkind = \"town\"\nsize = 1\nbuildings = [\"church\"]\nsource = \"fixture\"\nconfidence = \"high\"\n\n[[location]]\nid = \"town_b\"\nname = \"Mountain Place\"\nlat = {}\nlon = {}\nkind = \"town\"\nsize = 2\nbuildings = []\nsource = \"fixture\"\nconfidence = \"medium\"\n", land.0, land.1, mountain.0, mountain.1)).expect("write locations");
        Self { root, scenario }
    }

    fn path(&self) -> &Path {
        &self.scenario
    }
    fn root(&self) -> &Path {
        &self.root
    }
    fn map_path(&self, name: &str) -> PathBuf {
        self.root.join("map").join(name)
    }
    fn copy_map_as(&self, name: &str) {
        let destination = self.map_path(name);
        fs::create_dir_all(&destination).expect("create named map directory");
        for file in [
            "map.toml",
            "terrain.toml",
            "rivers.toml",
            "terrain.png",
            "fertility.png",
            "elevation.png",
            "climate_temperature.png",
            "climate_half_range.png",
            "climate_sea_nearness.png",
            "climate_gdd.png",
            "climate_rainfall.png",
            "climate_glacier.png",
            "location_kinds.toml",
        ] {
            fs::copy(self.map_path("fixture").join(file), destination.join(file))
                .expect("copy named map fixture");
        }
    }
    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.scenario.join(path)).expect("read fixture text")
    }
    fn write(&self, path: &str, text: &str) {
        fs::write(self.scenario.join(path), text).expect("write fixture text");
    }
    fn map_text(&self, path: &str) -> String {
        fs::read_to_string(self.map_path("fixture").join(path)).expect("read map fixture text")
    }
    fn write_map(&self, path: &str, text: &str) {
        fs::write(self.map_path("fixture").join(path), text).expect("write map fixture text");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn lat_lon_for_cell(x: i32, y: i32) -> (f64, f64) {
    let radius = 6_378_137.0_f64;
    let half = std::f64::consts::PI * radius;
    let x_metres = (f64::from(x) + 0.5) * 839.0;
    let y_metres = (f64::from(y) + 0.5) * 839.0;
    let longitude = ((x_metres - half) / radius).to_degrees();
    let latitude = 2.0 * ((half - y_metres) / radius).exp().atan() - std::f64::consts::FRAC_PI_2;
    (latitude.to_degrees(), longitude)
}

mod catchments_and_markers;
mod ireland_and_weather;
mod loading_and_validation;
mod readback_and_precedence;

use self::catchments_and_markers::{kind, location};
use self::readback_and_precedence::crop;
