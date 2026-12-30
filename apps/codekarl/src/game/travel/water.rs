//! Water graph construction, way measurement and tidal wait helpers.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{
    Edge, LandCell, LandMeasure, LandWay, TravelProfile, TravelRules, cell_step_mm, half_cell_mm,
    measure_course, water_travel_hours,
};
use std::sync::Arc;

/// A directed piece of a water way.
#[derive(Clone, Debug)]
pub enum WaterStep {
    /// A stored river reach.
    Reach {
        /// Reach index.
        reach: usize,
        /// Whether the reach is travelled downstream.
        downstream: bool,
    },
    /// A zero-length join between surveyed stretches.
    ReachJoin {
        /// Starting joint index.
        from: usize,
        /// Ending joint index.
        to: usize,
    },
    /// A joint-to-open-cell join.
    CellJoin {
        /// Joint index.
        joint: usize,
        /// Open cell coordinates.
        cell: [i32; 2],
        /// Whether travelling from the joint to the cell.
        to_cell: bool,
    },
    /// A legal move between two open cells.
    Open {
        /// Starting cell.
        from: [i32; 2],
        /// Ending cell.
        to: [i32; 2],
    },
}

pub(super) struct WaterGraph {
    pub(super) edges: Vec<Edge>,
    pub(super) steps: Arc<Vec<WaterStep>>,
}

impl WaterStep {
    pub(in crate::game) fn length(&self, scenario: &ck_map::Scenario) -> Option<ExactRatio> {
        let n = scenario.network.as_ref()?;
        match self {
            Self::Reach { reach, .. } => Some(ExactRatio::from_integer(
                n.reaches.get(*reach)?.length_mm.into(),
            )),
            Self::ReachJoin { .. } => Some(ExactRatio::ZERO),
            Self::CellJoin { cell, .. } => Some(half_cell_mm(
                *n.cell_side_mm.get(usize::try_from(cell[1]).ok()?)?,
            )),
            Self::Open { from, to } => Some(cell_step_mm(
                *n.cell_side_mm.get(usize::try_from(from[1]).ok()?)?,
                *n.cell_side_mm.get(usize::try_from(to[1]).ok()?)?,
                from[0] != to[0] && from[1] != to[1],
            )),
        }
    }
    /// Position at a fraction of a water step, in global fixed-point cell units.
    pub(in crate::game) fn position(
        &self,
        scenario: &ck_map::Scenario,
        proportion: &ExactRatio,
    ) -> Option<(ExactRatio, ExactRatio)> {
        let n = scenario.network.as_ref()?;
        let centre = |cell: [i32; 2]| {
            let origin = scenario.map.data.crop.origin;
            (
                ExactRatio::from((i64::from(origin.x) + i64::from(cell[0])) * 32768 + 16384),
                ExactRatio::from((i64::from(origin.y) + i64::from(cell[1])) * 32768 + 16384),
            )
        };
        let joint_point = |joint: usize| {
            let reach = n
                .reaches
                .iter()
                .find(|reach| reach.usable && (reach.from == joint || reach.to == joint))?;
            let distance = if reach.from == joint {
                0
            } else {
                reach.length_mm
            };
            let point = n.water().position_along(reach, distance)?;
            Some((ExactRatio::from(point.x), ExactRatio::from(point.y)))
        };
        match self {
            Self::Reach { reach, downstream } => {
                let reach = n.reaches.get(*reach)?;
                let p = if *downstream {
                    proportion.clone()
                } else {
                    ExactRatio::ONE - proportion
                };
                let distance =
                    u64::try_from((p * ExactRatio::from(reach.length_mm)).to_integer()).ok()?;
                let point = n.water().position_along(reach, distance)?;
                Some((ExactRatio::from(point.x), ExactRatio::from(point.y)))
            }
            Self::ReachJoin { from, to } => {
                let _ = joint_point(*to)?;
                joint_point(*from)
            }
            Self::CellJoin {
                joint,
                cell,
                to_cell,
            } => {
                let j = joint_point(*joint)?;
                let c = centre(*cell);
                Some(if *to_cell {
                    ck_sim::travel::interpolate(&j, &c, proportion)
                } else {
                    ck_sim::travel::interpolate(&c, &j, proportion)
                })
            }
            Self::Open { from, to } => Some(ck_sim::travel::interpolate(
                &centre(*from),
                &centre(*to),
                proportion,
            )),
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "All stored reaches, joins and legal open-water moves form one directed graph."
)]
pub(super) fn water_graph(
    scenario: &ck_map::Scenario,
    profile: &TravelProfile,
) -> Result<WaterGraph, String> {
    let n = scenario.network.as_ref().ok_or("scenario has no network")?;
    let class_name = profile
        .water_class
        .as_ref()
        .ok_or("party has no water class")?;
    let class = n
        .classes
        .iter()
        .position(|item| &item.id == class_name)
        .ok_or("unknown water class")?;
    let river = profile.river.ok_or("missing river speed")?;
    let lake = profile.lough.ok_or("missing lough speed")?;
    let sea = profile.sea.ok_or("missing sea speed")?;
    let width = usize::try_from(scenario.map.data.crop.width).map_err(|_| "width too large")?;
    let height = usize::try_from(scenario.map.data.crop.height).map_err(|_| "height too large")?;
    let offset = u64::try_from(n.joints.len()).map_err(|_| "too many joints")?;
    let cell_id = |cell: [i32; 2]| -> Result<u64, String> {
        let x = usize::try_from(cell[0]).map_err(|_| "negative cell column")?;
        let y = usize::try_from(cell[1]).map_err(|_| "negative cell row")?;
        if x >= width || y >= height {
            return Err("cell outside map".into());
        }
        offset
            .checked_add(u64::try_from(y * width + x).map_err(|_| "cell index too large")?)
            .ok_or_else(|| "node ID overflow".into())
    };
    let speed = |cell: [i32; 2]| -> Result<u64, String> {
        let x = usize::try_from(cell[0]).map_err(|_| "negative cell column")?;
        let y = usize::try_from(cell[1]).map_err(|_| "negative cell row")?;
        match scenario.map.data.cells.get(y * width + x) {
            Some(ck_map::Surface::Lake) => Ok(lake),
            Some(ck_map::Surface::Sea { .. }) => Ok(sea),
            _ => Err("water move enters land".into()),
        }
    };
    let mut graph = WaterGraph {
        edges: Vec::new(),
        steps: Arc::new(Vec::new()),
    };
    let mut push = |from: u64, to: u64, hours: ExactRatio, step: WaterStep| -> Result<(), String> {
        let id = u64::try_from(graph.steps.len()).map_err(|_| "too many water steps")?;
        graph.edges.push(Edge {
            from,
            to,
            id,
            hours,
        });
        Arc::get_mut(&mut graph.steps)
            .expect("water graph is not shared while building")
            .push(step);
        Ok(())
    };
    for reach in n.reaches.iter().filter(|reach| reach.usable) {
        let speed = match reach.kind {
            ck_map::ReachKind::River => river,
            ck_map::ReachKind::Lough => lake,
            ck_map::ReachKind::Tidal => sea,
        };
        let hours = water_travel_hours(&ExactRatio::from(reach.length_mm), speed, profile.slowing);
        let a = u64::try_from(reach.from).map_err(|_| "joint ID too large")?;
        let b = u64::try_from(reach.to).map_err(|_| "joint ID too large")?;
        push(
            a,
            b,
            hours.clone(),
            WaterStep::Reach {
                reach: reach.id,
                downstream: true,
            },
        )?;
        push(
            b,
            a,
            hours,
            WaterStep::Reach {
                reach: reach.id,
                downstream: false,
            },
        )?;
    }
    for join in &n.water_joins {
        if !join.classes.contains(class_name) {
            continue;
        }
        let first = &n.reaches[join.reach];
        if let Some(other) = join.to_reach {
            let from = first.to;
            let to = n.reaches[other].from;
            let zero = ExactRatio::ZERO;
            push(
                u64::try_from(from).map_err(|_| "joint too large")?,
                u64::try_from(to).map_err(|_| "joint too large")?,
                zero.clone(),
                WaterStep::ReachJoin { from, to },
            )?;
            push(
                u64::try_from(to).map_err(|_| "joint too large")?,
                u64::try_from(from).map_err(|_| "joint too large")?,
                zero,
                WaterStep::ReachJoin { from: to, to: from },
            )?;
        } else if let Some(cell) = join.cell {
            let joint = first.from;
            let row = usize::try_from(cell[1]).map_err(|_| "negative row")?;
            let length = half_cell_mm(n.cell_side_mm[row]);
            let hours = water_travel_hours(&length, speed(cell)?, profile.slowing);
            let j = u64::try_from(joint).map_err(|_| "joint too large")?;
            let c = cell_id(cell)?;
            push(
                j,
                c,
                hours.clone(),
                WaterStep::CellJoin {
                    joint,
                    cell,
                    to_cell: true,
                },
            )?;
            push(
                c,
                j,
                hours,
                WaterStep::CellJoin {
                    joint,
                    cell,
                    to_cell: false,
                },
            )?;
        }
    }
    let mut open_hours: std::collections::HashMap<(u64, u64, bool, u64, u64), ExactRatio> =
        std::collections::HashMap::new();
    for y in 0..height {
        for x in 0..width {
            let cell = [
                i32::try_from(x).map_err(|_| "column too large")?,
                i32::try_from(y).map_err(|_| "row too large")?,
            ];
            for next in n.water().moves(class, cell) {
                let from_speed = speed(cell)?;
                let to_speed = speed(next)?;
                let row = usize::try_from(next[1]).map_err(|_| "negative row")?;
                let diagonal = cell[0] != next[0] && cell[1] != next[1];
                // The hours of a move depend only on the sides of the two cells' rows, whether it is diagonal and the two speeds, of
                // which there are few: each is worked once (CK-455).
                let hours = open_hours
                    .entry((
                        n.cell_side_mm[y],
                        n.cell_side_mm[row],
                        diagonal,
                        from_speed,
                        to_speed,
                    ))
                    .or_insert_with(|| {
                        let length = cell_step_mm(n.cell_side_mm[y], n.cell_side_mm[row], diagonal);
                        ck_sim::travel::mixed_water_hours(
                            &length,
                            from_speed,
                            to_speed,
                            profile.slowing,
                        )
                    })
                    .clone();
                push(
                    cell_id(cell)?,
                    cell_id(next)?,
                    hours,
                    WaterStep::Open {
                        from: cell,
                        to: next,
                    },
                )?;
            }
        }
    }
    Ok(graph)
}

/// Precompute land geometry without reading the changing way state.
/// Measure each land stretch in both directions, once after loading its network.
///
/// # Errors
/// Returns a message if a cell, terrain, length or stretch is inconsistent.
pub fn measure_ways(
    scenario: &ck_map::Scenario,
    rules: &TravelRules,
) -> Result<Vec<LandWay>, String> {
    let network = scenario.network.as_ref().ok_or("scenario has no network")?;
    let map = &scenario.map;
    let width = usize::try_from(map.data.crop.width).map_err(|_| "crop width is too large")?;
    let tide = rules.tide();
    let start = tide_sample_start(scenario)?;
    let mut result = Vec::new();
    for way in &network.stretches {
        let (forward, backward) = if way.tidal {
            let empty = LandMeasure::from_steps(&[], rules.climb_thousandths);
            (empty.clone(), empty)
        } else {
            let mut cells = Vec::with_capacity(way.cells.len());
            for [x, y] in &way.cells {
                let row = usize::try_from(*y).map_err(|_| "negative row")?;
                let column = usize::try_from(*x).map_err(|_| "negative column")?;
                let index = row
                    .checked_mul(width)
                    .and_then(|n| n.checked_add(column))
                    .ok_or("cell index overflow")?;
                let terrain_index =
                    usize::from(map.grid_a.pixels.get(index).ok_or("cell outside map")?[0]);
                let terrain = map
                    .terrain_types
                    .get(terrain_index)
                    .ok_or("terrain index outside map")?;
                let ground = *rules
                    .ground
                    .get(&terrain.name)
                    .ok_or_else(|| format!("missing travel ground for {}", terrain.name))?;
                let elevation_m = i32::from(
                    *map.data
                        .elevations
                        .get(index)
                        .ok_or("elevation outside map")?,
                ) - 11_000;
                let side_mm = *network.cell_side_mm.get(row).ok_or("missing row side")?;
                cells.push(LandCell {
                    x: *x,
                    y: *y,
                    side_mm,
                    elevation_m,
                    ground,
                });
            }
            (
                measure_course(&cells, false, rules.climb_thousandths)
                    .ok_or("unsupported land step")?,
                measure_course(&cells, true, rules.climb_thousandths)
                    .ok_or("unsupported land step")?,
            )
        };
        let mut land_passable = way.crossings.as_ref().is_none_or(|crossings| {
            crossings
                .iter()
                .all(|crossing| crossing.kind == ck_map::LandCrossingKind::Ford)
        });
        // The worst wait the tide of the place a tidal stretch serves can give over the sample from the scenario's start (CK-493 rule 6);
        // a stretch shut in every hour of the sample cannot be crossed in planning.
        let mut tidal_wait_hours = 0;
        if way.tidal {
            match tidal_worst_wait(scenario, &tide, way, start)? {
                Some(wait) => tidal_wait_hours = wait,
                None => land_passable = false,
            }
        }
        result.push(LandWay {
            id: way.id,
            from: way.from,
            to: way.to,
            forward,
            backward,
            wades: way.wades.len(),
            fords: way.crossings.as_ref().map_or_else(Vec::new, |crossings| {
                crossings
                    .iter()
                    .map(|crossing| crossing.width_tenths_m)
                    .collect()
            }),
            land_passable,
            tidal_length_m: way.tidal.then_some(way.length_m),
            tidal_wait_hours,
        });
    }
    result.sort_by_key(|way| way.id);
    Ok(result)
}

/// The hour of the game's clock the scenario starts at, which its tidal stretches' samples begin at (CK-493 rule 6).
pub(crate) fn tide_sample_start(scenario: &ck_map::Scenario) -> Result<u64, String> {
    let start = scenario.start;
    ck_sim::GameTime::from_date(ck_sim::Date {
        year: start.year,
        month: start.month,
        day: start.day,
        hour: start.hour,
    })
    .map(ck_sim::GameTime::hours)
    .map_err(|error| format!("scenario start: {error:?}"))
}

/// The place a tidal stretch serves: the place its connector ends at.
pub(crate) fn tidal_place<'a>(
    scenario: &'a ck_map::Scenario,
    way: &ck_map::LandStretch,
) -> Result<&'a ck_map::Location, String> {
    let network = scenario.network.as_ref().ok_or("scenario has no network")?;
    let id = network
        .nodes
        .iter()
        .find(|node| node.id == way.to)
        .and_then(|node| node.place.as_deref())
        .ok_or("a tidal stretch ends at no place")?;
    scenario
        .locations
        .iter()
        .find(|location| location.id == id)
        .ok_or_else(|| format!("a tidal stretch serves the unknown place {id}"))
}

/// The worst wait of a tidal stretch over the sample from `start`; `None` when it is shut in every hour of the sample.
pub(super) fn tidal_worst_wait(
    scenario: &ck_map::Scenario,
    tide: &ck_sim::tide::Tide,
    way: &ck_map::LandStretch,
    start: u64,
) -> Result<Option<u64>, String> {
    let place = tidal_place(scenario, way)?;
    Ok(tide.worst_wait(&tide.place(place.latitude_e4, place.longitude_e4), start))
}
