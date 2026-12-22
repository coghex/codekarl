//! Strict file loading for the backend-neutral map model.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use crate::{
    Cell, Crop, FixedPoint, MapData, Rgba8, RiverLine, RiverNetwork, RiverRiver, RiverStretch,
    RiverStretchKind, Surface, TerrainStyle, project,
};

/// Maximum supported crop width or height, in cells.
pub const MAX_CROP_DIMENSION: u32 = 8192;
const ENCODED_ELEVATION_OFFSET: u16 = 11_000;

/// A map terrain class, indexed by the byte stored in packed grid A.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainKind {
    /// Sea cells, with depth read from the elevation grid.
    Sea,
    /// Lake cells.
    Lake,
    /// Ordinary land cells.
    Land,
    /// Mountain cells: land with its own palette (the look no longer sets them apart by elevation).
    Mountain,
}

/// Terrain metadata aligned with the index stored in packed grid A.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedTerrain {
    /// Terrain name from the map rules.
    pub name: String,
    /// The six-digit RGB key used by terrain.png.
    pub key: [u8; 3],
    /// Water or land classification for this terrain index.
    pub kind: TerrainKind,
    /// Solid colour for minimal map rendering; water entries use their water colour.
    pub palette_colour: Rgba8,
    /// Index into `MapData::terrains` for land and mountain entries.
    pub style_index: Option<u16>,
}

/// An RGBA8 row-major grid matching the map crop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedGrid {
    /// Crop width in cells.
    pub width: u32,
    /// Crop height in cells.
    pub height: u32,
    /// Row-major RGBA pixels; alpha is always 255.
    pub pixels: Vec<[u8; 4]>,
}

/// Fully decoded map inputs and the two packed RGBA8 grids used by the GPU lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedMap {
    /// Coordinate and reference-colour inputs.
    pub data: MapData,
    /// The terrain table and palette, indexed by grid A's red byte.
    pub terrain_types: Vec<LoadedTerrain>,
    /// Grid A: terrain index, thresholded fertility bit, zero, opaque alpha.
    pub grid_a: PackedGrid,
    /// Grid B: encoded elevation high byte, low byte, zero, opaque alpha.
    pub grid_b: PackedGrid,
    /// River lines projected into fixed-point world coordinates.
    pub rivers: Vec<RiverLine>,
    /// Optional format-2 river network. Legacy files leave this absent.
    pub river_network: Option<RiverNetwork>,
}

/// A loading or validation error with the source file and, when applicable, entry or pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadError {
    message: String,
}

#[derive(Clone, Debug)]
struct ParsedTerrain {
    loaded: LoadedTerrain,
    style: Option<TerrainStyle>,
}

#[derive(Clone, Debug)]
struct KeyImage {
    pixels: Vec<[u8; 3]>,
}

impl LoadError {
    pub(crate) fn new(file: &str, detail: impl Display) -> Self {
        Self {
            message: format!("{file}: {detail}"),
        }
    }

    pub(crate) fn at(file: &str, location: impl Display, detail: impl Display) -> Self {
        Self {
            message: format!("{file} {location}: {detail}"),
        }
    }
}

impl Display for LoadError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for LoadError {}

/// Load and strictly validate one map directory.
///
/// PNG decoding uses the samples as stored; the decoder does not apply gamma or ICC profile transforms.
///
/// # Errors
/// Returns a source-qualified error for unreadable files, malformed TOML/PNG,
/// invalid table values, invalid pixels, and crop or projection mismatches.
// Keep the ordered validation pipeline together so source context stays beside each check.
#[expect(
    clippy::too_many_lines,
    reason = "keep source-qualified validation adjacent to each check"
)]
pub fn load_map(directory: impl AsRef<Path>) -> Result<LoadedMap, LoadError> {
    let directory = directory.as_ref();
    let map_file: MapFile = read_toml(directory, "map.toml")?;
    if map_file.projection != "spherical_mercator" {
        return Err(LoadError::at(
            "map.toml",
            "projection",
            format!(
                "expected spherical_mercator, found {:?}",
                map_file.projection
            ),
        ));
    }
    if map_file.cell_metres != crate::CELL_METRES {
        return Err(LoadError::at(
            "map.toml",
            "cell_metres",
            format!(
                "expected {}, found {}",
                crate::CELL_METRES,
                map_file.cell_metres
            ),
        ));
    }
    let crop = Crop {
        origin: Cell {
            x: map_file.crop.origin[0],
            y: map_file.crop.origin[1],
        },
        width: map_file.crop.width,
        height: map_file.crop.height,
    };
    let pixel_count = validate_crop(crop)?;

    let terrain_file: TerrainFile = read_toml(directory, &map_file.layers.terrain_rules)?;
    let parsed_terrains = parse_terrain_types(&terrain_file, &map_file.layers.terrain_rules)?;
    if parsed_terrains.len() > 256 {
        return Err(LoadError::at(
            &map_file.layers.terrain_rules,
            "terrain",
            format!(
                "has {} terrain types; maximum is 256",
                parsed_terrains.len()
            ),
        ));
    }
    unique_kind_index(
        &parsed_terrains,
        TerrainKind::Sea,
        "sea",
        &map_file.layers.terrain_rules,
    )?;
    unique_kind_index(
        &parsed_terrains,
        TerrainKind::Lake,
        "lake",
        &map_file.layers.terrain_rules,
    )?;
    if terrain_file.shallow_threshold == 0 {
        return Err(LoadError::at(
            &map_file.layers.terrain_rules,
            "shallow_threshold",
            "must be greater than zero",
        ));
    }
    let water = parse_water(&terrain_file.water, &map_file.layers.terrain_rules)?;
    let ice = parse_ice(&terrain_file.ice, &map_file.layers.terrain_rules)?;
    let (light, d0) = parse_look(&terrain_file.look, &map_file.layers.terrain_rules)?;

    let terrain_image =
        decode_key_image(directory, &map_file.layers.terrain, crop.width, crop.height)?;
    let fertility_image = decode_gray8_image(
        directory,
        &map_file.layers.fertility,
        crop.width,
        crop.height,
    )?;
    let mut materials = BTreeMap::new();
    for (name, path) in [
        ("clay", &map_file.layers.material_clay),
        ("fieldstone", &map_file.layers.material_fieldstone),
        ("quality_stone", &map_file.layers.material_quality_stone),
        ("limestone", &map_file.layers.material_limestone),
        ("iron_ore", &map_file.layers.material_iron_ore),
    ] {
        if let Some(path) = path {
            let bytes = decode_gray8_image(directory, path, crop.width, crop.height)?;
            materials.insert(
                name.to_owned(),
                bytes.into_iter().map(material_value).collect(),
            );
        }
    }
    let elevation_image = decode_elevation_image(
        directory,
        &map_file.layers.elevation,
        crop.width,
        crop.height,
    )?;
    let temperature_image = decode_gray16_image(
        directory,
        &map_file.layers.climate_temperature,
        crop.width,
        crop.height,
    )?;
    let half_range_image = decode_gray16_image(
        directory,
        &map_file.layers.climate_half_range,
        crop.width,
        crop.height,
    )?;
    let nearness_image = decode_gray16_image(
        directory,
        &map_file.layers.climate_sea_nearness,
        crop.width,
        crop.height,
    )?;
    if map_file.climate.warmest_month_phase_hundredths > 1199 {
        return Err(LoadError::at(
            "map.toml",
            "climate.warmest_month_phase_hundredths",
            "must be in 0..=1199",
        ));
    }
    let gdd_image = decode_gray16_image(
        directory,
        &map_file.layers.climate_gdd,
        crop.width,
        crop.height,
    )?;
    let rainfall_image = decode_gray16_image(
        directory,
        &map_file.layers.climate_rainfall,
        crop.width,
        crop.height,
    )?;
    let glacier_image = decode_gray8_image(
        directory,
        &map_file.layers.climate_glacier,
        crop.width,
        crop.height,
    )?;
    if terrain_image.pixels.len() != pixel_count
        || fertility_image.len() != pixel_count
        || elevation_image.len() != pixel_count
        || temperature_image.len() != pixel_count
        || gdd_image.len() != pixel_count
        || rainfall_image.len() != pixel_count
        || glacier_image.len() != pixel_count
    {
        return Err(LoadError::new(
            "map.toml",
            "image sample count does not match crop",
        ));
    }

    let mut key_to_index = BTreeMap::new();
    for (index, terrain) in parsed_terrains.iter().enumerate() {
        if key_to_index.insert(terrain.loaded.key, index).is_some() {
            return Err(LoadError::at(
                &map_file.layers.terrain_rules,
                format!("terrain[{index}].key"),
                format!("duplicate key colour {}", hex_colour(terrain.loaded.key)),
            ));
        }
    }

    let mut terrain_types = Vec::with_capacity(parsed_terrains.len());
    let mut styles = Vec::new();
    for mut parsed in parsed_terrains {
        if let Some(style) = parsed.style.take() {
            parsed.loaded.style_index = Some(u16::try_from(styles.len()).map_err(|_| {
                LoadError::new(&map_file.layers.terrain_rules, "too many land styles")
            })?);
            styles.push(style);
        }
        terrain_types.push(parsed.loaded);
    }

    let mut cells = Vec::with_capacity(pixel_count);
    let mut packed_a = Vec::with_capacity(pixel_count);
    let mut packed_b = Vec::with_capacity(pixel_count);
    let mut fertility = Vec::with_capacity(pixel_count);
    let mut climate_temperature_tenths = Vec::with_capacity(pixel_count);
    let mut glacier = Vec::with_capacity(pixel_count);
    let crop_width = usize::try_from(crop.width)
        .map_err(|_| LoadError::at("map.toml", "crop.width", "does not fit address space"))?;
    for (pixel_index, &raw_elevation) in elevation_image.iter().enumerate() {
        let x = u32::try_from(pixel_index % crop_width).unwrap_or_default();
        let y = u32::try_from(pixel_index / crop_width).unwrap_or_default();
        let Some(&terrain_index) = key_to_index.get(&terrain_image.pixels[pixel_index]) else {
            return Err(LoadError::at(
                &map_file.layers.terrain,
                format!("pixel ({x}, {y})"),
                format!(
                    "unknown terrain key {}",
                    hex_colour(terrain_image.pixels[pixel_index])
                ),
            ));
        };
        let fertility_sample = fertility_image[pixel_index];
        if fertility_sample > 250 {
            return Err(LoadError::at(
                &map_file.layers.fertility,
                format!("pixel ({x}, {y})"),
                format!("stored fertility {fertility_sample} exceeds 250"),
            ));
        }
        let fertility_pm = u32::from(fertility_sample).checked_mul(4).ok_or_else(|| {
            LoadError::at(
                &map_file.layers.fertility,
                format!("pixel ({x}, {y})"),
                "fertility overflow",
            )
        })?;
        let temperature = temperature_image[pixel_index];
        if !(400..=1500).contains(&temperature) {
            return Err(LoadError::at(
                &map_file.layers.climate_temperature,
                format!("pixel ({x}, {y})"),
                format!("stored temperature {temperature} is outside 400..=1500"),
            ));
        }
        for (name, value, limit) in [
            (
                &map_file.layers.climate_half_range,
                half_range_image[pixel_index],
                300,
            ),
            (
                &map_file.layers.climate_sea_nearness,
                nearness_image[pixel_index],
                1000,
            ),
        ] {
            if value > limit {
                return Err(LoadError::at(
                    name,
                    format!("pixel ({x}, {y})"),
                    format!("value {value} exceeds {limit}"),
                ));
            }
        }
        let gdd = gdd_image[pixel_index];
        if gdd > 12_000 {
            return Err(LoadError::at(
                &map_file.layers.climate_gdd,
                format!("pixel ({x}, {y})"),
                format!("stored GDD {gdd} exceeds 12000"),
            ));
        }
        let rainfall = rainfall_image[pixel_index];
        if rainfall > 15_000 {
            return Err(LoadError::at(
                &map_file.layers.climate_rainfall,
                format!("pixel ({x}, {y})"),
                format!("stored rainfall {rainfall} exceeds 15000"),
            ));
        }
        let glacier_value = glacier_image[pixel_index];
        if glacier_value != 0 && glacier_value != 255 {
            return Err(LoadError::at(
                &map_file.layers.climate_glacier,
                format!("pixel ({x}, {y})"),
                format!("stored glacier flag {glacier_value} must be 0 or 255"),
            ));
        }
        let terrain = &terrain_types[terrain_index];
        let is_water = matches!(terrain.kind, TerrainKind::Sea | TerrainKind::Lake);
        let is_glacier = glacier_value == 255;
        if is_water && fertility_pm != 0 {
            return Err(LoadError::at(
                &map_file.layers.fertility,
                format!("pixel ({x}, {y})"),
                "water cell must have zero fertility",
            ));
        }
        if is_water && is_glacier {
            return Err(LoadError::at(
                &map_file.layers.climate_glacier,
                format!("pixel ({x}, {y})"),
                "water cell cannot be a glacier",
            ));
        }
        if is_glacier && fertility_pm != 0 {
            return Err(LoadError::at(
                &map_file.layers.fertility,
                format!("pixel ({x}, {y})"),
                "glacier cell must have zero fertility",
            ));
        }
        fertility.push(u16::try_from(fertility_pm).map_err(|_| {
            LoadError::at(
                &map_file.layers.fertility,
                format!("pixel ({x}, {y})"),
                "fertility does not fit u16",
            )
        })?);
        climate_temperature_tenths.push(i16::try_from(i32::from(temperature) - 1000).map_err(
            |_| {
                LoadError::at(
                    &map_file.layers.climate_temperature,
                    format!("pixel ({x}, {y})"),
                    "temperature does not fit i16",
                )
            },
        )?);
        glacier.push(is_glacier);
        if !is_water && (x == 0 || y == 0 || x + 1 == crop.width || y + 1 == crop.height) {
            return Err(LoadError::at(
                &map_file.layers.terrain,
                format!("pixel ({x}, {y})"),
                "crop edge must be water",
            ));
        }
        let surface = match terrain.kind {
            TerrainKind::Sea => Surface::Sea {
                depth: ENCODED_ELEVATION_OFFSET.saturating_sub(raw_elevation),
            },
            TerrainKind::Lake => Surface::Lake,
            TerrainKind::Land | TerrainKind::Mountain => Surface::Land {
                terrain: terrain.style_index.ok_or_else(|| {
                    LoadError::at(
                        &map_file.layers.terrain_rules,
                        format!("terrain[{terrain_index}]"),
                        "land terrain has no style",
                    )
                })?,
                usable: fertility_pm > 0,
            },
        };
        cells.push(surface);
        // Grid A: the terrain index; fertility ÷ 4 (0 to 250), or 255 for a glacier; the hillside strength + 128 (filled in below, once
        // every elevation is known).
        packed_a.push([
            u8::try_from(terrain_index).unwrap_or_default(),
            if is_glacier {
                255
            } else {
                u8::try_from(fertility_pm / 4).unwrap_or_default()
            },
            128,
            255,
        ]);
        packed_b.push([
            u8::try_from(raw_elevation >> 8).unwrap_or_default(),
            u8::try_from(raw_elevation & 0xff).unwrap_or_default(),
            0,
            255,
        ]);
    }

    for terrain in &mut terrain_types {
        terrain.palette_colour = match terrain.kind {
            TerrainKind::Sea => water.sea,
            TerrainKind::Lake => water.lake,
            TerrainKind::Land | TerrainKind::Mountain => {
                let index = usize::from(terrain.style_index.ok_or_else(|| {
                    LoadError::new(&map_file.layers.terrain_rules, "land terrain has no style")
                })?);
                styles[index].solid
            }
        };
    }
    // The hillside strength of every cell, packed into grid A's blue channel (+ 128).
    let hillside = crate::look::hillside_strengths(
        crop,
        &elevation_image,
        &cells,
        &crate::scenario::ground_scales(crop),
        light,
        d0,
    );
    for (pixel, strength) in packed_a.iter_mut().zip(&hillside) {
        pixel[2] = u8::try_from(i16::from(*strength) + 128).unwrap_or(128);
    }
    let data = MapData {
        crop,
        cells,
        elevations: elevation_image,
        fertility,
        materials,
        climate_temperature_tenths,
        climate_half_range: half_range_image,
        climate_sea_nearness: nearness_image,
        climate_phase: map_file.climate.warmest_month_phase_hundredths,
        climate_gdd: gdd_image,
        climate_rainfall_mm: rainfall_image,
        glacier,
        hillside,
        ice: ice.0,
        ice_second: ice.1,
        terrains: styles,
        sea: water.sea,
        shallow_sea: water.shallow_sea,
        lake: water.lake,
        river: water.river,
        shallow_threshold: terrain_file.shallow_threshold,
    };
    data.validate()
        .map_err(|error| LoadError::new("map.toml", error))?;
    let (rivers, river_network) = load_rivers(directory, &map_file.layers.rivers, &data)?;
    // Validate the optional map-wide marker table whenever a map is loaded.
    let _location_kinds = crate::scenario::load_location_kinds(directory)?;
    Ok(LoadedMap {
        data,
        terrain_types,
        grid_a: PackedGrid {
            width: crop.width,
            height: crop.height,
            pixels: packed_a,
        },
        grid_b: PackedGrid {
            width: crop.width,
            height: crop.height,
            pixels: packed_b,
        },
        rivers,
        river_network,
    })
}

fn material_value(byte: u8) -> u16 {
    u16::try_from(u32::from(byte) * 1000 / 255).expect("decoded material fits u16")
}

#[cfg(test)]
#[test]
fn material_bytes_decode_to_thousandths() {
    assert_eq!([255, 128, 127].map(material_value), [1000, 501, 498]);
}

fn validate_crop(crop: Crop) -> Result<usize, LoadError> {
    if crop.width == 0 || crop.height == 0 {
        return Err(LoadError::at(
            "map.toml",
            "crop",
            "width and height must be nonzero",
        ));
    }
    if crop.width > MAX_CROP_DIMENSION || crop.height > MAX_CROP_DIMENSION {
        return Err(LoadError::at(
            "map.toml",
            "crop",
            format!(
                "{}x{} exceeds the {}x{} cell limit",
                crop.width, crop.height, MAX_CROP_DIMENSION, MAX_CROP_DIMENSION
            ),
        ));
    }
    if crop.origin.x < 0 || crop.origin.y < 0 {
        return Err(LoadError::at(
            "map.toml",
            "crop.origin",
            "must lie in the nonnegative projected world",
        ));
    }
    let min = i64::from(i32::MIN);
    let max = i64::from(i32::MAX);
    let left = i64::from(crop.origin.x) * crate::FIXED_PER_CELL;
    let top = i64::from(crop.origin.y) * crate::FIXED_PER_CELL;
    let right = (i64::from(crop.origin.x) + i64::from(crop.width)) * crate::FIXED_PER_CELL;
    let bottom = (i64::from(crop.origin.y) + i64::from(crop.height)) * crate::FIXED_PER_CELL;
    if left < min || top < min || right > max || bottom > max {
        return Err(LoadError::at(
            "map.toml",
            "crop",
            "fixed-point bounds exceed world-coordinate range",
        ));
    }
    let width = usize::try_from(crop.width)
        .map_err(|_| LoadError::at("map.toml", "crop", "width does not fit address space"))?;
    let height = usize::try_from(crop.height)
        .map_err(|_| LoadError::at("map.toml", "crop", "height does not fit address space"))?;
    width
        .checked_mul(height)
        .ok_or_else(|| LoadError::at("map.toml", "crop", "pixel count overflows address space"))
}

pub(crate) fn read_toml<T: for<'de> Deserialize<'de>>(
    directory: &Path,
    relative_name: &str,
) -> Result<T, LoadError> {
    let path = input_path(directory, relative_name)?;
    let source = fs::read_to_string(&path).map_err(|error| LoadError::new(relative_name, error))?;
    toml::from_str(&source).map_err(|error| LoadError::new(relative_name, error))
}

fn input_path(directory: &Path, name: &str) -> Result<PathBuf, LoadError> {
    let path = Path::new(name);
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(LoadError::new(
            "map.toml",
            format!("input path {name:?} must stay within the map directory"),
        ));
    }
    Ok(directory.join(path))
}

fn parse_terrain_types(
    file: &TerrainFile,
    filename: &str,
) -> Result<Vec<ParsedTerrain>, LoadError> {
    if file.terrain.is_empty() {
        return Err(LoadError::at(
            filename,
            "terrain",
            "must contain at least one terrain type",
        ));
    }
    let mut names = std::collections::BTreeSet::new();
    file.terrain
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let location = format!("terrain[{index}]");
            if entry.name.trim().is_empty() {
                return Err(LoadError::at(
                    filename,
                    format!("{location}.name"),
                    "must not be empty",
                ));
            }
            if !names.insert(entry.name.to_lowercase()) {
                return Err(LoadError::at(
                    filename,
                    format!("{location}.name"),
                    format!("duplicate terrain name {:?}", entry.name),
                ));
            }
            let key = parse_colour(&entry.key, filename, &format!("{location}.key"))?;
            let kind = match entry.kind.as_str() {
                "sea" => TerrainKind::Sea,
                "lake" => TerrainKind::Lake,
                "land" => TerrainKind::Land,
                "mountain" => TerrainKind::Mountain,
                other => {
                    return Err(LoadError::at(
                        filename,
                        format!("{location}.kind"),
                        format!("unknown terrain kind {other:?}"),
                    ));
                }
            };
            let style = match kind {
                TerrainKind::Sea | TerrainKind::Lake => None,
                TerrainKind::Land | TerrainKind::Mountain => {
                    let solid = colour_field(entry.solid.as_deref(), filename, &location, "solid")?;
                    let second =
                        colour_field(entry.second.as_deref(), filename, &location, "second")?;
                    let dark = colour_field(entry.dark.as_deref(), filename, &location, "dark")?;
                    // `dark_second` is the source of `dark_lit` (`dark + 2 x (dark_second - dark)`): both are written out.
                    colour_field(
                        entry.dark_second.as_deref(),
                        filename,
                        &location,
                        "dark_second",
                    )?;
                    let dark_lit =
                        colour_field(entry.dark_lit.as_deref(), filename, &location, "dark_lit")?;
                    Some(TerrainStyle {
                        solid,
                        second,
                        dark,
                        dark_lit,
                    })
                }
            };
            let palette_colour = style.map_or(Rgba8::opaque(0, 0, 0), |s| s.solid);
            Ok(ParsedTerrain {
                loaded: LoadedTerrain {
                    name: entry.name.clone(),
                    key,
                    kind,
                    palette_colour,
                    style_index: None,
                },
                style,
            })
        })
        .collect()
}

fn unique_kind_index(
    terrains: &[ParsedTerrain],
    kind: TerrainKind,
    name: &str,
    filename: &str,
) -> Result<usize, LoadError> {
    let mut matches = terrains
        .iter()
        .enumerate()
        .filter(|(_, terrain)| terrain.loaded.kind == kind);
    let first = matches.next().map(|(index, _)| index).ok_or_else(|| {
        LoadError::at(
            filename,
            "terrain",
            format!("requires exactly one {name} type; found none"),
        )
    })?;
    if matches.next().is_some() {
        return Err(LoadError::at(
            filename,
            "terrain",
            format!("requires exactly one {name} type; found multiple"),
        ));
    }
    Ok(first)
}

fn parse_ice(ice: &IceFile, filename: &str) -> Result<(Rgba8, Rgba8), LoadError> {
    Ok((
        to_rgba(parse_colour(&ice.colour, filename, "ice.colour")?),
        to_rgba(parse_colour(&ice.second, filename, "ice.second")?),
    ))
}

/// The hillside light (a vector of at most unit length in ten-thousandths, not zero) and the curve constant `n / d` (both positive).
fn parse_look(look: &LookFile, filename: &str) -> Result<([i32; 2], [u32; 2]), LoadError> {
    let [x, y] = look.light;
    if x.unsigned_abs() > 10_000 || y.unsigned_abs() > 10_000 || (x == 0 && y == 0) {
        return Err(LoadError::at(
            filename,
            "look.light",
            "must be a nonzero vector with each part within -10000..=10000",
        ));
    }
    if look.d0[0] == 0 || look.d0[1] == 0 {
        return Err(LoadError::at(
            filename,
            "look.d0",
            "must be a ratio of two positive numbers",
        ));
    }
    Ok((look.light, look.d0))
}

fn parse_water(water: &WaterFile, filename: &str) -> Result<WaterColours, LoadError> {
    let sea = parse_colour(&water.sea, filename, "water.sea")?;
    Ok(WaterColours {
        sea: to_rgba(sea),
        shallow_sea: to_rgba(parse_colour(
            &water.shallow_sea,
            filename,
            "water.shallow_sea",
        )?),
        lake: to_rgba(parse_colour(&water.lake, filename, "water.lake")?),
        river: to_rgba(parse_colour(&water.river, filename, "water.river")?),
    })
}

#[derive(Clone, Copy)]
struct WaterColours {
    sea: Rgba8,
    shallow_sea: Rgba8,
    lake: Rgba8,
    river: Rgba8,
}

fn colour_field(
    value: Option<&str>,
    filename: &str,
    entry: &str,
    field: &str,
) -> Result<Rgba8, LoadError> {
    let value = value.ok_or_else(|| {
        LoadError::at(
            filename,
            format!("{entry}.{field}"),
            "required field is missing",
        )
    })?;
    Ok(to_rgba(parse_colour(
        value,
        filename,
        &format!("{entry}.{field}"),
    )?))
}

fn parse_colour(value: &str, file: &str, entry: &str) -> Result<[u8; 3], LoadError> {
    if value.len() != 6 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(LoadError::at(
            file,
            entry,
            "colour must be exactly six hexadecimal digits",
        ));
    }
    let channel = |offset| u8::from_str_radix(&value[offset..offset + 2], 16).unwrap_or_default();
    Ok([channel(0), channel(2), channel(4)])
}

fn to_rgba(rgb: [u8; 3]) -> Rgba8 {
    Rgba8::opaque(rgb[0], rgb[1], rgb[2])
}

fn hex_colour(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

// Format branches stay together so rejected samples retain their pixel locations.
#[expect(
    clippy::too_many_lines,
    reason = "format branches report errors at the offending pixel"
)]
fn decode_key_image(
    directory: &Path,
    filename: &str,
    width: u32,
    height: u32,
) -> Result<KeyImage, LoadError> {
    let path = input_path(directory, filename)?;
    let file = File::open(&path).map_err(|error| LoadError::new(filename, error))?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .map_err(|error| LoadError::new(filename, error))?;
    let info = reader.info();
    if info.width != width || info.height != height {
        return Err(LoadError::at(
            filename,
            "dimensions",
            format!(
                "expected {width}x{height}, found {}x{}",
                info.width, info.height
            ),
        ));
    }
    if info.color_type == png::ColorType::Indexed && info.bit_depth != png::BitDepth::Eight {
        return Err(LoadError::new(
            filename,
            format!(
                "indexed key image is {}-bit; save as 8-bit indexed or RGB/RGBA",
                bit_depth_bits(info.bit_depth)
            ),
        ));
    }
    if info.bit_depth != png::BitDepth::Eight
        || !matches!(
            info.color_type,
            png::ColorType::Rgb | png::ColorType::Rgba | png::ColorType::Indexed
        )
    {
        return Err(LoadError::new(
            filename,
            "key image must be 8-bit RGB, RGBA, or indexed",
        ));
    }
    let colour_type = info.color_type;
    let palette = info.palette.as_deref().map(ToOwned::to_owned);
    if colour_type == png::ColorType::Indexed && palette.is_none() {
        return Err(LoadError::new(filename, "indexed key image has no palette"));
    }
    let transparency = info.trns.as_deref().map(ToOwned::to_owned);
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| LoadError::new(filename, "decoded image size overflows address space"))?;
    let mut output = vec![0; size];
    let frame = reader
        .next_frame(&mut output)
        .map_err(|error| LoadError::new(filename, error))?;
    let bytes = &output[..frame.buffer_size()];
    let count = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .ok_or_else(|| LoadError::new(filename, "pixel count overflows address space"))?;
    let mut pixels = Vec::with_capacity(count);
    match colour_type {
        png::ColorType::Rgb => {
            for pixel in bytes.chunks_exact(3) {
                pixels.push([pixel[0], pixel[1], pixel[2]]);
            }
        }
        png::ColorType::Rgba => {
            for (index, pixel) in bytes.chunks_exact(4).enumerate() {
                if pixel[3] != 255 {
                    let x = u32::try_from(index % usize::try_from(width).unwrap_or(1))
                        .unwrap_or_default();
                    let y = u32::try_from(index / usize::try_from(width).unwrap_or(1))
                        .unwrap_or_default();
                    return Err(LoadError::at(
                        filename,
                        format!("pixel ({x}, {y})"),
                        "RGBA key image alpha must be 255",
                    ));
                }
                pixels.push([pixel[0], pixel[1], pixel[2]]);
            }
        }
        png::ColorType::Indexed => {
            let palette = palette.as_deref().unwrap_or_default();
            if transparency
                .as_deref()
                .is_some_and(|alpha| alpha.iter().any(|&value| value != 255))
            {
                return Err(LoadError::new(
                    filename,
                    "indexed key image palette must be fully opaque",
                ));
            }
            for (index, &palette_index) in bytes.iter().enumerate() {
                let start = usize::from(palette_index) * 3;
                if start + 2 >= palette.len() {
                    let x = u32::try_from(index % usize::try_from(width).unwrap_or(1))
                        .unwrap_or_default();
                    let y = u32::try_from(index / usize::try_from(width).unwrap_or(1))
                        .unwrap_or_default();
                    return Err(LoadError::at(
                        filename,
                        format!("pixel ({x}, {y})"),
                        "palette index is out of range",
                    ));
                }
                pixels.push([palette[start], palette[start + 1], palette[start + 2]]);
            }
        }
        _ => {
            return Err(LoadError::new(
                filename,
                "unsupported key image colour type",
            ));
        }
    }
    Ok(KeyImage { pixels })
}

fn bit_depth_bits(depth: png::BitDepth) -> u8 {
    match depth {
        png::BitDepth::One => 1,
        png::BitDepth::Two => 2,
        png::BitDepth::Four => 4,
        png::BitDepth::Eight => 8,
        png::BitDepth::Sixteen => 16,
    }
}

fn decode_elevation_image(
    directory: &Path,
    filename: &str,
    width: u32,
    height: u32,
) -> Result<Vec<u16>, LoadError> {
    decode_layer_image(directory, filename, width, height)
}

/// Decode one channel of 16 bits at an exact size, refusing any other sample format.
pub(crate) fn decode_layer_image(
    directory: &Path,
    filename: &str,
    width: u32,
    height: u32,
) -> Result<Vec<u16>, LoadError> {
    let path = input_path(directory, filename)?;
    let file = File::open(&path).map_err(|error| LoadError::new(filename, error))?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .map_err(|error| LoadError::new(filename, error))?;
    let info = reader.info();
    if info.width != width || info.height != height {
        return Err(LoadError::at(
            filename,
            "dimensions",
            format!(
                "expected {width}x{height}, found {}x{}",
                info.width, info.height
            ),
        ));
    }
    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Sixteen {
        return Err(LoadError::new(
            filename,
            "image must be one channel of 16-bit grayscale",
        ));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| LoadError::new(filename, "decoded image size overflows address space"))?;
    let mut output = vec![0; size];
    let frame = reader
        .next_frame(&mut output)
        .map_err(|error| LoadError::new(filename, error))?;
    let bytes = &output[..frame.buffer_size()];
    Ok(bytes
        .chunks_exact(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect())
}

pub(crate) fn decode_gray8_image(
    directory: &Path,
    filename: &str,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, LoadError> {
    let path = input_path(directory, filename)?;
    let file = File::open(&path).map_err(|error| LoadError::new(filename, error))?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .map_err(|error| LoadError::new(filename, error))?;
    let info = reader.info();
    if info.width != width || info.height != height {
        return Err(LoadError::at(
            filename,
            "dimensions",
            format!(
                "expected {width}x{height}, found {}x{}",
                info.width, info.height
            ),
        ));
    }
    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        return Err(LoadError::new(filename, "image must be 8-bit grayscale"));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| LoadError::new(filename, "decoded image size overflows address space"))?;
    let mut output = vec![0; size];
    let frame = reader
        .next_frame(&mut output)
        .map_err(|error| LoadError::new(filename, error))?;
    Ok(output[..frame.buffer_size()].to_vec())
}

pub(crate) fn decode_gray16_image(
    directory: &Path,
    filename: &str,
    width: u32,
    height: u32,
) -> Result<Vec<u16>, LoadError> {
    let path = input_path(directory, filename)?;
    let file = File::open(&path).map_err(|error| LoadError::new(filename, error))?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .map_err(|error| LoadError::new(filename, error))?;
    let info = reader.info();
    if info.width != width || info.height != height {
        return Err(LoadError::at(
            filename,
            "dimensions",
            format!(
                "expected {width}x{height}, found {}x{}",
                info.width, info.height
            ),
        ));
    }
    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Sixteen {
        return Err(LoadError::new(filename, "image must be 16-bit grayscale"));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| LoadError::new(filename, "decoded image size overflows address space"))?;
    let mut output = vec![0; size];
    let frame = reader
        .next_frame(&mut output)
        .map_err(|error| LoadError::new(filename, error))?;
    Ok(output[..frame.buffer_size()]
        .chunks_exact(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect())
}

fn load_rivers(
    directory: &Path,
    filename: &str,
    data: &MapData,
) -> Result<(Vec<RiverLine>, Option<RiverNetwork>), LoadError> {
    let text = fs::read_to_string(directory.join(filename))
        .map_err(|error| LoadError::new(filename, error))?;
    let value: toml::Value =
        toml::from_str(&text).map_err(|error| LoadError::new(filename, error))?;
    if value.get("format").is_some() {
        let version = value.get("format").and_then(toml::Value::as_integer);
        if version != Some(2) {
            return Err(LoadError::at(
                filename,
                "format",
                format!(
                    "unsupported version {}; expected 2",
                    version.map_or_else(|| "(invalid)".into(), |v| v.to_string())
                ),
            ));
        }
        let file: NetworkFile = value
            .try_into()
            .map_err(|error| LoadError::new(filename, error))?;
        return load_river_network(filename, &file, data)
            .map(|network| (Vec::new(), Some(network)));
    }
    let file: RiversFile = value
        .try_into()
        .map_err(|error| LoadError::new(filename, error))?;
    let crop = data.crop;
    let mut lines = Vec::with_capacity(file.river.len());
    let mut names = std::collections::BTreeSet::new();
    for (line_index, river) in file.river.iter().enumerate() {
        if river.name.trim().is_empty() {
            return Err(LoadError::at(
                filename,
                format!("river[{line_index}].name"),
                "must not be empty",
            ));
        }
        if !names.insert(river.name.to_lowercase()) {
            return Err(LoadError::at(
                filename,
                format!("river[{line_index}].name"),
                format!("duplicate river name {:?}", river.name),
            ));
        }
        if river.points.len() < 2 {
            return Err(LoadError::at(
                filename,
                format!("river[{line_index}].points"),
                "requires at least two points",
            ));
        }
        let mut points = Vec::with_capacity(river.points.len());
        for (point_index, point) in river.points.iter().enumerate() {
            let position = project(point.latitude, point.longitude).ok_or_else(|| {
                LoadError::at(
                    filename,
                    format!("river[{line_index}].points[{point_index}]"),
                    "latitude and longitude must be finite and projectable",
                )
            })?;
            let cell = crate::cell_of(position);
            if !crop.contains(cell) {
                return Err(LoadError::at(
                    filename,
                    format!("river[{line_index}].points[{point_index}]"),
                    format!("projects outside crop at cell ({}, {})", cell.x, cell.y),
                ));
            }
            points.push(position);
        }
        lines.push(RiverLine { points });
    }
    Ok((lines, None))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    reason = "keep the format-2 schema checks adjacent to their source-qualified failures"
)]
fn load_river_network(
    filename: &str,
    file: &NetworkFile,
    data: &MapData,
) -> Result<RiverNetwork, LoadError> {
    let stretch_location =
        |index: usize, key: &str| format!("stretch[{index}] ({}).{key}", file.stretch[index].id);
    let tiers = file.tiers.show_from_step.clone();
    if tiers.len() != 3
        || tiers.iter().any(|step| *step > 75)
        || tiers.windows(2).any(|pair| pair[0] > pair[1])
    {
        return Err(LoadError::at(
            filename,
            "tiers.show_from_step",
            "requires three nondecreasing steps in 0..=75",
        ));
    }
    let id_ok = |id: &str| {
        !id.is_empty()
            && id.len() <= 48
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let mut river_ids = BTreeMap::new();
    let mut names = std::collections::BTreeSet::new();
    for (i, river) in file.river.iter().enumerate() {
        if !id_ok(&river.id) || river.id == "sea" {
            return Err(LoadError::at(
                filename,
                format!("river[{i}].id"),
                "must be 1..=48 lowercase letters, digits or hyphens, and not sea",
            ));
        }
        if river_ids.insert(river.id.clone(), i).is_some() {
            return Err(LoadError::at(
                filename,
                format!("river[{i}].id"),
                "duplicate river id",
            ));
        }
        if river.name.trim().is_empty() || !names.insert(river.name.to_lowercase()) {
            return Err(LoadError::at(
                filename,
                format!("river[{i}].name"),
                "must be nonempty and unique ignoring case",
            ));
        }
        if !(1..=3).contains(&river.tier) {
            return Err(LoadError::at(
                filename,
                format!("river[{i}].tier"),
                "must be 1, 2 or 3",
            ));
        }
    }
    let mut stretch_ids = BTreeMap::new();
    for (i, stretch) in file.stretch.iter().enumerate() {
        if !id_ok(&stretch.id) || stretch.id == "sea" {
            return Err(LoadError::at(
                filename,
                format!("stretch[{i}] ({}).id", stretch.id),
                "must be 1..=48 lowercase letters, digits or hyphens, and not sea",
            ));
        }
        if stretch_ids.insert(stretch.id.clone(), i).is_some() {
            return Err(LoadError::at(
                filename,
                format!("stretch[{i}] ({}).id", stretch.id),
                "duplicate stretch id",
            ));
        }
    }
    let mut rivers = Vec::new();
    for (i, river) in file.river.iter().enumerate() {
        if !file.stretch.iter().any(|stretch| stretch.river == river.id) {
            return Err(LoadError::at(
                filename,
                format!("river[{i}].id"),
                "river has no stretch",
            ));
        }
        rivers.push(RiverRiver {
            id: river.id.clone(),
            name: river.name.clone(),
            tier: river.tier,
        });
    }
    let mut stretches = Vec::new();
    for (i, stretch) in file.stretch.iter().enumerate() {
        let Some(&river) = river_ids.get(&stretch.river) else {
            return Err(LoadError::at(
                filename,
                stretch_location(i, "river"),
                "unknown river id",
            ));
        };
        if stretch.points.len() < 2 {
            return Err(LoadError::at(
                filename,
                stretch_location(i, "points"),
                "requires at least two points",
            ));
        }
        let kind = match stretch.kind.as_str() {
            "river" => RiverStretchKind::River,
            "tidal" => RiverStretchKind::Tidal,
            "lough" => RiverStretchKind::Lough,
            _ => {
                return Err(LoadError::at(
                    filename,
                    stretch_location(i, "kind"),
                    "must be river, tidal or lough",
                ));
            }
        };
        if stretch.width_m.len() != 2
            || stretch
                .width_m
                .iter()
                .any(|w| !w.is_finite() || *w <= 0.0 || *w > 10_000.0)
        {
            return Err(LoadError::at(
                filename,
                stretch_location(i, "width_m"),
                "requires two finite widths in (0, 10000] metres",
            ));
        }
        let mut points = Vec::new();
        for (p, pair) in stretch.points.iter().enumerate() {
            let point = project(pair[0], pair[1]).ok_or_else(|| {
                LoadError::at(
                    filename,
                    stretch_location(i, &format!("points[{p}]")),
                    "latitude and longitude must be finite and projectable",
                )
            })?;
            if !data.crop.contains(crate::cell_of(point)) {
                return Err(LoadError::at(
                    filename,
                    stretch_location(i, &format!("points[{p}]")),
                    "projects outside crop",
                ));
            }
            if points.last() == Some(&point) {
                return Err(LoadError::at(
                    filename,
                    stretch_location(i, &format!("points[{p}]")),
                    "same fixed point as previous point",
                ));
            }
            points.push(point);
        }
        let width = |metres: f64, point: FixedPoint| -> i64 {
            let scale = f64::from(crate::ground_scale_for_row(i64::from(
                crate::cell_of(point).y,
            )));
            (metres * 2_147_483_648.0 / (839.0 * scale)).round() as i64
        };
        let widths = [
            width(stretch.width_m[0], points[0]),
            width(stretch.width_m[1], *points.last().expect("two points")),
        ];
        let ends = if stretch.ends == "sea" {
            None
        } else {
            Some(*stretch_ids.get(&stretch.ends).ok_or_else(|| {
                LoadError::at(filename, stretch_location(i, "ends"), "names no stretch")
            })?)
        };
        if ends == Some(i) {
            return Err(LoadError::at(
                filename,
                stretch_location(i, "ends"),
                "cannot end at itself",
            ));
        }
        if let Some(other) = ends
            && points.last()
                != file.stretch[other]
                    .points
                    .first()
                    .and_then(|p| project(p[0], p[1]))
                    .as_ref()
        {
            return Err(LoadError::at(
                filename,
                stretch_location(i, "ends"),
                "join must equal the other stretch's first projected point",
            ));
        }
        stretches.push(RiverStretch {
            id: stretch.id.clone(),
            river,
            kind,
            points,
            width_first: widths[0],
            width_last: widths[1],
            ends,
            drawn_first: widths[0],
            drawn_last: widths[1],
        });
    }
    for i in 0..stretches.len() {
        let mut seen = std::collections::BTreeSet::new();
        let mut at = Some(i);
        while let Some(index) = at {
            if !seen.insert(index) {
                return Err(LoadError::at(
                    filename,
                    stretch_location(i, "ends"),
                    "river network contains a cycle",
                ));
            }
            at = stretches[index].ends;
        }
    }
    crate::apply_confluence_widths(&mut stretches);
    for (i, stretch) in stretches.iter().enumerate() {
        if stretch.ends.is_none() {
            let end = *stretch.points.last().expect("validated points");
            let cell = crate::cell_of(end);
            for y in cell.y - 2..=cell.y + 2 {
                for x in cell.x - 2..=cell.x + 2 {
                    let c = Cell { x, y };
                    if data.crop.contains(c) {
                        let idx = usize::try_from(
                            i64::from(y - data.crop.origin.y) * i64::from(data.crop.width)
                                + i64::from(x - data.crop.origin.x),
                        )
                        .unwrap_or(usize::MAX);
                        if !matches!(data.cells.get(idx), Some(Surface::Sea { .. })) {
                            return Err(LoadError::at(
                                filename,
                                stretch_location(i, "ends"),
                                "sea end must be in open sea with a 5x5 sea-cell neighbourhood",
                            ));
                        }
                    }
                }
            }
        }
        if stretch.kind == RiverStretchKind::Lough
            && !stretch.points.windows(2).any(|pair| {
                let m = FixedPoint {
                    x: i32::try_from((i64::from(pair[0].x) + i64::from(pair[1].x)).div_euclid(2))
                        .unwrap_or_default(),
                    y: i32::try_from((i64::from(pair[0].y) + i64::from(pair[1].y)).div_euclid(2))
                        .unwrap_or_default(),
                };
                let c = crate::cell_of(m);
                let idx = usize::try_from(
                    i64::from(c.y - data.crop.origin.y) * i64::from(data.crop.width)
                        + i64::from(c.x - data.crop.origin.x),
                )
                .unwrap_or(usize::MAX);
                matches!(data.cells.get(idx), Some(Surface::Lake))
            })
        {
            return Err(LoadError::at(
                filename,
                stretch_location(i, "kind"),
                "lough stretch has no segment midpoint in a lake cell",
            ));
        }
    }
    Ok(RiverNetwork {
        show_from_step: [tiers[0], tiers[1], tiers[2]],
        rivers,
        stretches,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapFile {
    projection: String,
    cell_metres: f64,
    crop: CropFile,
    climate: ClimateFile,
    layers: LayersFile,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CropFile {
    origin: [i32; 2],
    width: u32,
    height: u32,
}
#[derive(Deserialize)]
struct ClimateFile {
    warmest_month_phase_hundredths: u16,
}
#[derive(Deserialize)]
struct LayersFile {
    terrain: String,
    fertility: String,
    material_clay: Option<String>,
    material_fieldstone: Option<String>,
    material_quality_stone: Option<String>,
    material_limestone: Option<String>,
    material_iron_ore: Option<String>,
    elevation: String,
    climate_temperature: String,
    climate_half_range: String,
    climate_sea_nearness: String,
    climate_gdd: String,
    climate_rainfall: String,
    climate_glacier: String,
    terrain_rules: String,
    rivers: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TerrainFile {
    shallow_threshold: u16,
    water: WaterFile,
    ice: IceFile,
    look: LookFile,
    terrain: Vec<TerrainEntry>,
}
/// The glacier's two tones.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IceFile {
    colour: String,
    second: String,
}
/// The hillside light and the soft curve's constant, as integers so that no trigonometry runs at load.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LookFile {
    light: [i32; 2],
    d0: [u32; 2],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaterFile {
    sea: String,
    shallow_sea: String,
    lake: String,
    river: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TerrainEntry {
    name: String,
    kind: String,
    key: String,
    solid: Option<String>,
    second: Option<String>,
    dark: Option<String>,
    dark_second: Option<String>,
    dark_lit: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkFile {
    #[serde(rename = "format")]
    _format: u8,
    tiers: TiersFile,
    river: Vec<NetworkRiverFile>,
    stretch: Vec<NetworkStretchFile>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TiersFile {
    show_from_step: Vec<u8>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkRiverFile {
    id: String,
    name: String,
    tier: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkStretchFile {
    id: String,
    river: String,
    kind: String,
    width_m: Vec<f64>,
    ends: String,
    points: Vec<[f64; 2]>,
    #[serde(rename = "note")]
    _note: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RiversFile {
    river: Vec<RiverEntry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RiverEntry {
    name: String,
    points: Vec<LatLon>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LatLon {
    latitude: f64,
    longitude: f64,
}
