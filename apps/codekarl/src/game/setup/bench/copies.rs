//! The checks of a scenario made of separate copies of one country (CK-648, `tools/scenario_copies.py`), on what the game loaded and
//! worked from it: a cost per place is only comparable with one copy's when no copy is anything to another.

use std::collections::{BTreeMap, BTreeSet};

use ck_economy::NearbyPlace;

use super::super::{Prepared, SchedulerInputs, nearby_places};

/// The active places of Ireland in 768, the country that is copied.
pub(super) const IRELAND_PLACES: usize = 123;

/// The copy an id belongs to: `_c2` and so on at its end, and none for the first.
fn copy_of(id: &str) -> u32 {
    id.rsplit_once("_c")
        .and_then(|(_, number)| number.parse().ok())
        .unwrap_or(1)
}

fn first_copy_id(id: &str) -> &str {
    match copy_of(id) {
        1 => id,
        _ => id.rsplit_once("_c").map_or(id, |(own, _)| own),
    }
}

/// Checks that a prepared game is `copies` separate copies, each with the same `active` places.
///
/// # Errors
/// The first thing that is not as it must be.
pub(super) fn check(
    prepared: &Prepared,
    inputs: &SchedulerInputs,
    copies: u32,
    active: usize,
) -> Result<(), String> {
    let places = &prepared.simulation.state().economy.places;
    same_places(places.iter().map(|place| place.id.as_str()), copies, active)?;
    let trade = inputs
        .trade_routes
        .as_ref()
        .ok_or("the scenario has no travel network")?;
    let looked_at_m = trade.reach().store_m().unwrap_or_default();
    let traders = nearby_places(
        &prepared.scenario,
        u32::try_from(looked_at_m).unwrap_or(u32::MAX),
    );
    for (relation, table) in [
        ("trades beside", &inputs.trade_by_place),
        ("recruits from", &inputs.nearby_by_place),
        ("marries into", &inputs.reach_by_place),
        ("catches disease by road from", &inputs.joint_maps.roads),
        ("catches disease by sea from", &inputs.joint_maps.seas),
        ("sends its traders to look at", &traders),
    ] {
        apart(relation, table)?;
    }
    let network = prepared
        .scenario
        .network
        .as_ref()
        .ok_or("the scenario has no travel network")?;
    let crop = prepared.scenario.map.data.crop;
    routes_apart(network, [crop.width, crop.height])
}

/// Every copy has the same places, `active` of them, each once.
fn same_places<'a>(
    ids: impl Iterator<Item = &'a str>,
    copies: u32,
    active: usize,
) -> Result<(), String> {
    let mut by_copy = BTreeMap::<u32, BTreeSet<&str>>::new();
    for id in ids {
        let places = by_copy.entry(copy_of(id)).or_default();
        if !places.insert(first_copy_id(id)) {
            return Err(format!("the scenario has the active place {id} twice"));
        }
    }
    let found: Vec<u32> = by_copy.keys().copied().collect();
    if found != (1..=copies).collect::<Vec<_>>() {
        return Err(format!(
            "the scenario's active places are of the copies {found:?}, and {copies} were expected"
        ));
    }
    if let Some((copy, places)) = by_copy.iter().find(|(_, places)| places.len() != active) {
        return Err(format!(
            "copy {copy} has {} active places, and {active} were expected",
            places.len()
        ));
    }
    let first = &by_copy[&1];
    match by_copy.iter().find(|(_, places)| *places != first) {
        Some((copy, _)) => Err(format!(
            "the {active} active places of copy {copy} are not the same ones as copy 1's"
        )),
        None => Ok(()),
    }
}

/// No place of a table of neighbours has one in another copy.
fn apart(relation: &str, table: &BTreeMap<String, Vec<NearbyPlace>>) -> Result<(), String> {
    for (id, neighbours) in table {
        if let Some(other) = neighbours
            .iter()
            .find(|other| copy_of(&other.id) != copy_of(id))
        {
            return Err(format!(
                "{id} {relation} {} in another copy, {} m away",
                other.id, other.distance_m
            ));
        }
    }
    Ok(())
}

/// What the ways join.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Spot {
    Node(u64),
    /// A body of water of one kind of boat.
    Water(usize, usize),
}

/// No way by land, water or both leads from a place of one copy to a place of another, whatever the state of the roads, the boat and
/// the changes between them.
fn routes_apart(network: &ck_map::LandNetwork, [width, height]: [u32; 2]) -> Result<(), String> {
    let mut joined = BTreeMap::<Spot, Vec<Spot>>::new();
    let mut join = |a: Spot, b: Spot| {
        joined.entry(a).or_default().push(b);
        joined.entry(b).or_default().push(a);
    };
    for stretch in &network.stretches {
        join(Spot::Node(stretch.from), Spot::Node(stretch.to));
    }
    for strait in &network.straits {
        join(Spot::Node(strait.from), Spot::Node(strait.to));
    }
    let water = network.water();
    for class in 0..network.classes.len() {
        for landing in &network.landings {
            if let Some(body) = landing
                .bodies
                .get(class)
                .and_then(|body| usize::try_from(*body).ok())
            {
                join(Spot::Node(landing.node), Spot::Water(class, body));
            }
        }
        // A boat's moves over open water stay in its body, unless the two rules of the map come to differ.
        for y in 0..height.cast_signed() {
            for x in 0..width.cast_signed() {
                let Some(body) = water.cell_body(class, [x, y]) else {
                    continue;
                };
                for next in water.moves(class, [x, y]) {
                    if let Some(other) = water.cell_body(class, next)
                        && other != body
                    {
                        join(Spot::Water(class, body), Spot::Water(class, other));
                    }
                }
            }
        }
    }
    let places: BTreeMap<Spot, &str> = network
        .nodes
        .iter()
        .filter_map(|node| Some((Spot::Node(node.id), node.place.as_deref()?)))
        .collect();
    let mut seen = BTreeSet::new();
    for (start, home) in &places {
        if !seen.insert(*start) {
            continue;
        }
        let mut open = vec![*start];
        while let Some(spot) = open.pop() {
            if let Some(place) = places.get(&spot)
                && copy_of(place) != copy_of(home)
            {
                return Err(format!(
                    "a way leads from {home} to {place} in another copy"
                ));
            }
            for next in joined.get(&spot).into_iter().flatten() {
                if seen.insert(*next) {
                    open.push(*next);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
