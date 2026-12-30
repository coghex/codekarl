//! Geometry helpers, itinerary formatting and the `travel` CLI command.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{LandWay, TravelRules};
use std::collections::BTreeMap;

use super::{Routes, TravelPlanner, TripKind};

pub(in crate::game) fn centre(
    scenario: &ck_map::Scenario,
    cell: [i32; 2],
) -> (ExactRatio, ExactRatio) {
    let origin = scenario.map.data.crop.origin;
    (
        ExactRatio::from((i64::from(origin.x) + i64::from(cell[0])) * 32768 + 16384),
        ExactRatio::from((i64::from(origin.y) + i64::from(cell[1])) * 32768 + 16384),
    )
}

pub(in crate::game) fn joint_position(
    scenario: &ck_map::Scenario,
    joint: usize,
) -> Option<(ExactRatio, ExactRatio)> {
    let n = scenario.network.as_ref()?;
    let reach = n
        .reaches
        .iter()
        .find(|reach| reach.usable && (reach.from == joint || reach.to == joint))?;
    let point = n.water().position_along(
        reach,
        if reach.from == joint {
            0
        } else {
            reach.length_mm
        },
    )?;
    Some((ExactRatio::from(point.x), ExactRatio::from(point.y)))
}

pub(in crate::game) fn land_step_length(
    scenario: &ck_map::Scenario,
    from: [i32; 2],
    to: [i32; 2],
) -> Option<ExactRatio> {
    let n = scenario.network.as_ref()?;
    let a = *n.cell_side_mm.get(usize::try_from(from[1]).ok()?)?;
    let b = *n.cell_side_mm.get(usize::try_from(to[1]).ok()?)?;
    ck_sim::travel::land_step_mm(
        a,
        b,
        i64::from(to[0]) - i64::from(from[0]),
        i64::from(to[1]) - i64::from(from[1]),
    )
}

pub(in crate::game) fn thousandths(value: &ExactRatio) -> String {
    let scaled = (value.numer() * 2000 + value.denom()) / (value.denom() * 2);
    let whole = &scaled / 1000;
    let part = &scaled % 1000;
    format!("{whole}.{part:03}")
}

pub(super) fn format_itinerary(
    scenario: &ck_map::Scenario,
    ways: &[LandWay],
    routes: &Routes,
    node: u64,
    rules: &TravelRules,
) -> String {
    use std::fmt::Write;
    let Some(path) = routes.to(node) else {
        return "cannot be reached\n".to_owned();
    };
    let Some(legs) = routes.itinerary(scenario, ways, node, rules) else {
        return "cannot describe itinerary\n".to_owned();
    };
    let n = scenario.network.as_ref().expect("routes require network");
    let mut output = format!("total: {} h\n", ck_sim::travel::shown_hours(&path.hours));
    for leg in legs {
        let kind = match &leg.kind {
            TripKind::Land { way, backward } | TripKind::Tidal { way, backward } => {
                let way = &ways[*way];
                let kind = if matches!(leg.kind, TripKind::Tidal { .. }) {
                    "tidal"
                } else {
                    "land"
                };
                let wade_delay = ExactRatio::new(
                    num_bigint::BigInt::from(way.wades) * rules.wade_thousandths,
                    1000.into(),
                );
                let ford_delay = way.fords.iter().fold(ExactRatio::ZERO, |sum, width| {
                    sum + ExactRatio::from_signed(i128::from(rules.ford_thousandths), 1000)
                        + ExactRatio::new(
                            num_bigint::BigInt::from(*width) * rules.ford_per_metre_thousandths,
                            10_000.into(),
                        )
                });
                format!(
                    "{kind} stretch {} {} (wades {}: {} h, fords {}: {} h)",
                    way.id,
                    if *backward { "backward" } else { "forward" },
                    way.wades,
                    thousandths(&wade_delay),
                    way.fords.len(),
                    thousandths(&ford_delay)
                )
            }
            TripKind::Transfer {
                landing, boarding, ..
            } => match landing {
                Some(index) => format!(
                    "transfer {} landing {}",
                    if *boarding { "at" } else { "from" },
                    n.landings[*index].id
                ),
                None => "strait transfer".to_owned(),
            },
            TripKind::Water { from, to, pieces } => format!(
                "water landing {} to {} ({} steps)",
                n.landings[*from].id,
                n.landings[*to].id,
                pieces.len()
            ),
            TripKind::Strait { index, backward } => {
                let strait = &n.straits[*index];
                format!(
                    "strait {} {}",
                    strait.place,
                    if *backward { "backward" } else { "forward" }
                )
            }
        };
        let metres = &leg.length_mm / num_bigint::BigInt::from(1000);
        writeln!(
            output,
            "{kind}: {} m, {} h",
            thousandths(&metres),
            thousandths(&leg.hours)
        )
        .expect("string write");
    }
    output
}

pub(in crate::game) fn current_way_states(
    states: &BTreeMap<u64, crate::game::stretch::StretchState>,
) -> BTreeMap<u64, ck_sim::travel::WayState> {
    states
        .iter()
        .map(|(&id, state)| {
            (
                id,
                ck_sim::travel::WayState {
                    road: state.category == 1,
                    level: state.level,
                    condition: state.condition,
                },
            )
        })
        .collect()
}

pub(crate) fn command(arguments: impl IntoIterator<Item = String>) -> Result<String, String> {
    use std::fmt::Write;
    let args: Vec<String> = arguments.into_iter().collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768"))
        .map_err(|error| error.to_string())?;
    let rules = crate::game::setup::load_travel_rules(&root.join("assets"), &scenario)?;
    let profile_name = args.first().map_or("cart", String::as_str);
    let profile = rules
        .profiles
        .get(profile_name)
        .ok_or_else(|| format!("unknown profile {profile_name}"))?;
    let n = scenario.network.as_ref().ok_or("scenario has no network")?;
    let planner = TravelPlanner::new(&scenario, profile, &rules)?;
    let ways = planner.ways();
    let states = current_way_states(&crate::game::stretch::starting(Some(n)));
    let find = |name: &str| {
        n.place_node(name)
            .map(|node| node.id)
            .ok_or_else(|| format!("unknown place {name}"))
    };
    if let [_, from, to, flag, rest @ ..] = args.as_slice()
        && flag == "--expedition"
    {
        let pace: u32 = rest
            .first()
            .map_or(Ok(1000), |pace| pace.parse())
            .map_err(|_| "pace must be a whole number of per-mille")?;
        let (from, to) = (find(from)?, find(to)?);
        return crate::game::expedition_route::report(
            &scenario,
            &rules,
            profile,
            &states,
            [(from, to), (to, from)],
            pace,
        );
    }
    if args.len() == 1 || args.is_empty() {
        let mut output = String::new();
        for (from, to) in [
            ("tara", "clonmacnoise"),
            ("clonmacnoise", "clonfert"),
            ("tara", "killeany"),
            ("tara", "inishmacsaint"),
        ] {
            let routes = planner.routes_from(&scenario, &states, find(from)?)?;
            let answer = routes.to(find(to)?).map_or_else(
                || "unreachable".to_owned(),
                |path| format!("{} h", ck_sim::travel::shown_hours(&path.hours)),
            );
            writeln!(output, "{from} -> {to}: {answer}").expect("string write");
        }
        return Ok(output);
    }
    let start = find(&args[1])?;
    let routes = planner.routes_from(&scenario, &states, start)?;
    match args.as_slice() {
        [_, _, destination] => Ok(format_itinerary(
            &scenario,
            ways,
            &routes,
            find(destination)?,
            &rules,
        )),
        [_, _, flag, hours] if flag == "--within" => {
            let hours: u64 = hours.parse().map_err(|_| "limit must be whole hours")?;
            let mut output = String::new();
            for (name, time) in routes.places_within(&scenario, hours) {
                writeln!(output, "{name}: {} h", ck_sim::travel::shown_hours(&time))
                    .expect("string write");
            }
            Ok(output)
        }
        _ => Err(
            "usage: travel-times [PROFILE [FROM [TO [--expedition [PACE]] | --within HOURS]]]"
                .into(),
        ),
    }
}
