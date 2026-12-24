//! Return packing and exact division of load capacity and value.

use super::{ExpeditionVehicle, Leg, Mode, Rules, forecast, species_of};

#[expect(
    clippy::too_many_arguments,
    reason = "The original load, proposed load and their route each constrain return packing."
)]
pub(super) fn pack_return(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    legs: &[Leg],
    supplies: &[u64],
    prices: &[u64],
    received: &[u64],
    cargo: &[u64],
    given: &[u64],
    fits: impl Fn(&Rules, &[ExpeditionVehicle], u64, &[u64], &[u64], Mode) -> Option<crate::Assigned>,
) -> Vec<u64> {
    let bulk: Vec<_> = rules.goods.iter().map(|good| good.volume_ml).collect();
    let modes = [Mode::Land, Mode::Water]
        .into_iter()
        .filter(|mode| legs.iter().any(|leg| leg.mode == *mode));
    forecast::pack(
        received,
        cargo,
        given,
        prices,
        &bulk,
        |good, loaded| {
            modes
                .clone()
                .map(|mode| {
                    let alone = carrier_bound(rules, vehicles, people, good, mode)
                        .saturating_sub(loaded[good]);
                    alone.min(crate::expedition::room_for_more(
                        rules, vehicles, people, loaded, supplies, mode, good,
                    ))
                })
                .min()
                .unwrap_or(u64::MAX)
        },
        |trial| {
            modes
                .clone()
                .all(|mode| fits(rules, vehicles, people, trial, supplies, mode).is_some())
        },
    )
}

/// The most units of a good the carriers of a leg could hold at all (a bound, not a fit: the supplies and the other goods take room too):
/// each carrier takes at most what its weight and its space allow of the good, and a unit no carrier can hold is none. A live animal is
/// driven on land and carried aboard on water, by the packer's own rules ([`crate::expedition::assign_leg`]): on land the people left after
/// each moving vehicle's fewest crew drive at most `animals_per_drover` animals each, and on water each boat holds what its weight and the
/// species' space aboard allow, so the sweep never tries sizes the packer would refuse.
pub(crate) fn carrier_bound(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    good: usize,
    mode: Mode,
) -> u64 {
    if let Some(species) = species_of(rules, good) {
        return animal_bound(rules, vehicles, people, good, species, mode);
    }
    let item = &rules.goods[good];
    let (weight, space) = (u128::from(item.weight_g), u128::from(item.volume_ml));
    let per = |room_g: u128, room_ml: u128| -> u128 {
        let by_weight = room_g.checked_div(weight).unwrap_or(u128::MAX);
        let by_space = room_ml.checked_div(space).unwrap_or(u128::MAX);
        by_weight.min(by_space)
    };
    let mut total = 0_u128;
    if vehicles.is_empty() {
        if mode == Mode::Water {
            return 0;
        }
        let each = per(
            u128::from(rules.expedition.pack_g),
            u128::from(rules.expedition.pack_ml),
        );
        total = each.saturating_mul(u128::from(people));
    } else {
        for vehicle in vehicles {
            let Some(kind) = rules.vehicles.get(vehicle.kind as usize) else {
                continue;
            };
            let moves = match mode {
                Mode::Land => kind.land_pace_pm.is_some(),
                Mode::Water => kind.water.is_some(),
            };
            if moves {
                total = total
                    .saturating_add(per(u128::from(kind.carries_g), u128::from(kind.carries_ml)));
            }
        }
    }
    u64::try_from(total.min(u128::from(crate::expedition::MOST_UNITS))).unwrap_or(0)
}

/// The most head of a live good the carriers of a leg could hold at all (see [`carrier_bound`]).
fn animal_bound(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    good: usize,
    species: usize,
    mode: Mode,
) -> u64 {
    let most = u128::from(crate::expedition::MOST_UNITS);
    let total = match mode {
        Mode::Land => {
            // The fewest crew of each vehicle that moves on land come first; the people left drive.
            let crew = vehicles
                .iter()
                .filter_map(|vehicle| rules.vehicles.get(vehicle.kind as usize))
                .filter(|kind| kind.land_pace_pm.is_some())
                .fold(0_u64, |sum, kind| sum.saturating_add(kind.crew_fewest));
            u128::from(people.saturating_sub(crew))
                .saturating_mul(u128::from(rules.expedition.animals_per_drover))
        }
        Mode::Water => {
            let Some(aboard) = rules.expedition.driven(&rules.herd_species[species].animal) else {
                return 0;
            };
            let (weight, space) = (
                u128::from(rules.goods[good].weight_g),
                u128::from(aboard.aboard_ml),
            );
            vehicles
                .iter()
                .filter_map(|vehicle| rules.vehicles.get(vehicle.kind as usize))
                .filter(|kind| kind.water.is_some())
                .fold(0_u128, |sum, kind| {
                    let by_weight = u128::from(kind.carries_g)
                        .checked_div(weight)
                        .unwrap_or(u128::MAX);
                    let by_space = u128::from(kind.carries_ml)
                        .checked_div(space)
                        .unwrap_or(u128::MAX);
                    sum.saturating_add(by_weight.min(by_space))
                })
        }
    };
    u64::try_from(total.min(most)).unwrap_or(0)
}

/// The weight scale of a share of target (parts in a billion).
const SHARE_SCALE: u128 = 1_000_000_000;

/// The weight of a good in a division of worth: its deficit as a share of its target (a good with no target counts whole).
pub(crate) fn share_weight(deficit: u128, target: u128) -> u128 {
    if target == 0 {
        SHARE_SCALE
    } else {
        (deficit.saturating_mul(SHARE_SCALE) / target).max(1)
    }
}

/// The carrying capacity shared like a payment (r5 3.5 item 3), exactly over whole units: the load grows one unit at a time, each time
/// by the good whose worth so far is the smallest share of its weight (so the worths stay in the ratio of the weights as closely as whole
/// units allow, and a tie goes to the biggest weight, then the first good), each cut to its limit.
///
/// What fits is whatever `fits` says, and the packing it asks (first-fit, carrier by carrier) is not monotone: a load that does not fit
/// can be followed by a bigger one that does (four goods on four identical packs: `[3, 3, 4, 1]` is refused and `[3, 3, 5, 1]` is
/// taken), and a unit refused now can fit after another good has grown. So a refusal retires a good only from the unit steps; after
/// them every good is tried at every size up to its limit, the largest that fits is taken, and the steps go on from there, until a pass
/// takes nothing. The load that is left is one to which no good can add any number of units.
///
/// `room` says how many more units of a good the carriers' summed room could take. No larger number can fit, so the sweep starts there.
pub(crate) fn fit_shares(
    weights: &[(usize, u128)],
    limits: &[u64],
    unit_price: impl Fn(usize) -> u128,
    room: &impl Fn(&[u64], usize) -> u64,
    fits: &impl Fn(&[u64]) -> bool,
) -> Vec<u64> {
    let mut load = vec![0_u64; limits.len()];
    // The worth of a good's units so far, over its weight: compared by cross-multiplication.
    let worth = |load: &[u64], good: usize| u128::from(load[good]) * unit_price(good);
    loop {
        // The unit steps: a good that cannot take one more is out of them until the sweep below.
        let mut open: Vec<(usize, u128)> = weights
            .iter()
            .copied()
            .filter(|(good, _)| load[*good] < limits[*good])
            .collect();
        while !open.is_empty() {
            let mut best = 0;
            for index in 1..open.len() {
                let (good, weight) = open[index];
                let (held, held_weight) = open[best];
                let left = worth(&load, good).saturating_mul(held_weight);
                let right = worth(&load, held).saturating_mul(weight);
                if left < right || (left == right && weight > held_weight) {
                    best = index;
                }
            }
            let (good, _) = open[best];
            load[good] += 1;
            if fits(&load) {
                if load[good] == limits[good] {
                    open.remove(best);
                }
            } else {
                load[good] -= 1;
                open.remove(best);
            }
        }
        // The sweep: every good, every size, the largest that fits.
        let mut order: Vec<(usize, u128)> = weights.to_vec();
        order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut grew = false;
        for (good, _) in order {
            let held = load[good];
            let most = limits[good].saturating_sub(held).min(room(&load, good));
            for more in (1..=most).rev() {
                load[good] = held + more;
                if fits(&load) {
                    grew = true;
                    break;
                }
                load[good] = held;
            }
        }
        if !grew {
            return load;
        }
    }
}

/// Divides the worth `total` among the goods in the ratio of their deficits, each cut to what can be had (`limits`) with what that frees
/// going to the others in the same ratio, in whole units; value left over by rounding goes to the biggest deficit first (r5 3.5 item 3).
pub(super) fn divide_worth(
    total: i128,
    deficits: &[(usize, u128)],
    limits: &[u64],
    unit_price: impl Fn(usize) -> u128,
) -> Vec<u64> {
    let mut units = vec![0_u64; limits.len()];
    let mut open: Vec<(usize, u128)> = deficits.to_vec();
    let mut left = total.max(0);
    // A good whose share would pass what can be had is cut to it, and the rest shared again.
    loop {
        let weight: u128 = open.iter().map(|(_, deficit)| *deficit).sum();
        if weight == 0 || open.is_empty() {
            break;
        }
        let mut cut = None;
        for (index, (good, deficit)) in open.iter().enumerate() {
            let share = u128::try_from(left).unwrap_or(0) * deficit / weight;
            let price = unit_price(*good).max(1);
            if share / price > u128::from(limits[*good]) {
                cut = Some(index);
                break;
            }
        }
        if let Some(index) = cut {
            let (good, _) = open.remove(index);
            units[good] = limits[good];
            let spent =
                i128::try_from(u128::from(limits[good]) * unit_price(good)).unwrap_or(i128::MAX);
            left = left.saturating_sub(spent);
        } else {
            for (good, deficit) in &open {
                let share = u128::try_from(left).unwrap_or(0) * deficit / weight;
                units[*good] = u64::try_from(share / unit_price(*good).max(1)).unwrap_or(0);
            }
            break;
        }
    }
    // What rounding left over goes to the biggest deficit first, as whole units that fit under the limits.
    let spent: i128 = units
        .iter()
        .enumerate()
        .map(|(good, count)| {
            i128::try_from(u128::from(*count) * unit_price(good)).unwrap_or(i128::MAX)
        })
        .fold(0_i128, i128::saturating_add);
    let mut over = total.max(0).saturating_sub(spent);
    let mut order: Vec<(usize, u128)> = deficits.to_vec();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (good, _) in order {
        let price = i128::try_from(unit_price(good).max(1)).unwrap_or(i128::MAX);
        let room = limits[good].saturating_sub(units[good]);
        let more = u64::try_from(over / price).unwrap_or(0).min(room);
        units[good] += more;
        over -= i128::from(more) * price;
    }
    units
}
