//! Vehicles, expedition plans, carrier packing, pace calculation, and movement progression.

use super::{BTreeMap, Hours, Leg, Mode, Rules, whole};

/// The most units of one good a plan may take, bring back or carry as supplies: with a good's smallest weight a cart's load is far
/// below it, and it bounds the search for what fits (11c.2 rule 5) to a few million amounts at the most.
pub const MOST_UNITS: u64 = 1 << 22;

/// The most units, up to `most`, for which `fits` holds, where `fits` is not known to hold below the largest amount that does: a
/// first-fit assignment can take three units of a good and refuse two, and the amounts that fit can be runs with gaps between them
/// (11c.2 rule 5 makes the placement depend on the amounts). So the amounts are tried from `most` down, one by one, until one fits:
/// the first to do so is the largest, exactly. No plan holds more than [`MOST_UNITS`] of a good, which bounds the
/// amounts tried; `most` above it is brought down to it.
#[must_use]
pub fn max_fitting(most: u128, fits: &dyn Fn(u128) -> bool) -> u128 {
    let most = most.min(u128::from(MOST_UNITS));
    let mut units = most;
    loop {
        if fits(units) {
            return units;
        }
        match units.checked_sub(1) {
            Some(less) => units = less,
            None => return 0,
        }
    }
}

/// What a vehicle in an expedition is: its number, its kind and the hours of travel it has worn since its last unit of wear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpeditionVehicle {
    /// The vehicle's number, which stays that of the vehicle at home.
    pub number: u64,
    /// Its kind, an index into the rules' vehicles.
    pub kind: u32,
    /// The hours it has moved since it last used up a unit of its wear.
    pub worn_hours: Hours,
}

/// The plan an expedition is carried out from (11b.4): the place it goes to and how, who goes and what is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The destination's place index.
    pub destination: u32,
    /// The way out, clipped at both ends (11b.3 rule 10).
    pub out: Vec<Leg>,
    /// The way back, clipped the same way, from the first point 2 km from the destination.
    pub back: Vec<Leg>,
    /// The vehicles by number (empty on foot), all of the trader's.
    pub vehicles: Vec<u64>,
    /// The people by pop at home, `(pop, count)`, the trader's own first where it sends any; no pop twice.
    pub people: Vec<(u32, u64)>,
    /// What is taken to trade, in rules order; a live animal is the animal's own good.
    pub cargo: Vec<u64>,
    /// What the trip is to bring back, in rules order.
    pub wanted: Vec<u64>,
    /// Trading noons included when the return journey was costed.
    pub market_days: u16,
    /// Return load used for timing; absent only on a hand-written plan.
    pub back_load: Option<Vec<u64>>,
    /// The supplies for the round trip: food and the goods the vehicles wear, in rules order (T25).
    pub supplies: Vec<u64>,
    /// The selection and weights used when sizing this plan's food load.
    pub planning_food: crate::food_expedition::FoodRoster,
    /// Kcal required by the planning roster over the planned noons.
    pub planned_food_kcal: u128,
    /// The point the way out ends at (where the expedition waits at the destination), in fixed-point map units, frozen with the way:
    /// what it stands at when the way out has no leg to end on (a trip that starts within the visiting radius).
    pub arrival: Option<[i64; 2]>,
}

/// Where an expedition is in its trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Going to the destination.
    Outbound,
    /// At the destination, to take part in a noon's exchange.
    Waiting,
    /// Coming home.
    Homeward,
}

/// What sets an expedition's pace (for the panel and for the chip's icon).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limiter {
    /// A moving vehicle, by kind.
    Vehicle(u32),
    /// A driven species.
    Species(u32),
    /// People on foot.
    Walkers,
    /// Nothing limits it: there is nobody to slow it.
    Nothing,
}

/// A group of an expedition's people: all of one pop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The pop's slot at home.
    pub pop: u32,
    /// How many.
    pub count: u64,
    /// The building each is taken from, as in [`crate::trade_data::Hands`]: their absence is counted against it.
    pub by_building: Vec<(u32, u64)>,
    /// Sex, held job and condition memberships of these people.
    pub rows: Vec<crate::away::AwayRow>,
    /// What the pop was paid, as `(good, units)`, empty for the trader's own people.
    pub paid: Vec<(u32, u64)>,
}

/// An expedition on its way (T23).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expedition {
    /// Its number, in the order expeditions are made.
    pub number: u64,
    /// The sending pop's slot at home.
    pub trader: u32,
    /// The plan it was made from.
    pub plan: Plan,
    /// Its people, by pop.
    pub groups: Vec<Group>,
    /// Its vehicles.
    pub vehicles: Vec<ExpeditionVehicle>,
    /// What it holds to trade, and, once it has traded, what it brings home: in rules order, live animals included.
    pub cargo: Vec<u64>,
    /// Saved spoilage age of the live cargo, in whole-good units.
    pub cargo_spoilage: crate::spoilage::Ages,
    /// Fleece carried by live cargo, keyed by species.
    pub fleece: BTreeMap<String, u64>,
    /// How the live cargo stands, by species. It does not change on the way yet (CK-886).
    pub conditions: crate::herd_condition::Conditions,
    /// Goods already acquired during the current stay.
    pub received: Vec<u64>,
    /// The unsold purchased goods still aboard during the stay.
    pub received_live: Vec<u64>,
    /// Saved spoilage age of the live purchased goods.
    pub received_spoilage: crate::spoilage::Ages,
    /// Outbound units sold or paid out during the stay.
    pub sold: Vec<u64>,
    /// Cargo loaded when the return journey began, before any later loss.
    pub homeward_load: Vec<u64>,
    /// Bought load and supplies as assigned at the latest successful market admission.
    pub market_packed_cargo: Vec<u64>,
    /// Supplies included in the saved market assignment.
    pub market_packed_supplies: Vec<u64>,
    /// Unsold outbound cargo appended at departure without moving purchases.
    pub market_appended: Vec<u64>,
    /// Bought cargo and supplies still aboard when the return load was packed.
    pub market_departure_bought: Vec<u64>,
    /// Supplies still aboard when the return load was packed.
    pub market_departure_supplies: Vec<u64>,
    /// Fleece carried by acquired live animals.
    pub received_fleece: BTreeMap<String, u64>,
    /// How the acquired live animals stand, by species.
    pub received_conditions: crate::herd_condition::Conditions,
    /// What it holds of supplies, in rules order.
    pub supplies: Vec<u64>,
    /// The dispatched people and their food and weight ledger.
    pub food: crate::food_expedition::FoodRoster,
    /// Whether its supplies are gone.
    pub gone: bool,
    /// The hour of the last noon it ate at, which with the supplies aboard says whether they are gone: they are exactly when it has eaten
    /// and nothing edible is left (a saved state is refused otherwise).
    pub fed: Option<u64>,
    /// Where it is in its trip.
    pub phase: Phase,
    /// Whether it has traded at the destination.
    pub traded: bool,
    /// The leg it is on, of the way out or of the way back as `phase` says.
    pub leg: u32,
    /// How much of that leg is done, from 0 up to but not including 1.
    pub done: Hours,
    /// Its pace on the leg, in per-mille of walking pace (11b.3 rule 7).
    pub pace_pm: u32,
    /// What sets it.
    pub limiter: Limiter,
    /// The supplies aboard when the pace was last reckoned, which the pace is reckoned from and which only fall after it: kept so the
    /// pace and its limiter can be checked against the load that gave them (a saved state is refused otherwise).
    pub reckoned: Vec<u64>,
    /// Cargo aboard when the current pace was last reckoned.
    pub reckoned_cargo: Vec<u64>,
    /// The kind of leg the pace was last reckoned for.
    pub reckoned_mode: Mode,
    /// The hour it left home.
    pub left: u64,
    /// The hour it arrived at the destination, once it has.
    pub arrived: Option<u64>,
    /// Whether it left in a noon's daily step, and so moved and ate in that very noon, rather than in an hour's step (11c.1).
    pub daily: bool,
    /// The supplies as they were when it was last loaded: leaving home, or turning for home with the return load. Every assignment of
    /// its load is the packing of these, less what has been eaten or worn since, so the assignment in use never fails as supplies fall
    /// (first-fit is not monotone: a smaller load can fail to pack where the larger one packed).
    pub loaded: Vec<u64>,
}

/// What one leg carries and who moves it (11b.3 rule 9, 11c.2 rules 5 and 6, 11d.1 rule 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assigned {
    /// The moving vehicles as `(index in the expedition's vehicles, crew, weight carried in grams)`, in carrier order.
    pub moving: Vec<(usize, u64, u128)>,
    /// The people not in a moving vehicle's crew and not drovers, who walk (on land) or ride.
    pub walkers: u64,
    /// The drovers.
    pub drovers: u64,
    /// The driven species aboard on land, by herd species index.
    pub driven: Vec<usize>,
    /// The weight and space of what rides in each carrier or pack, for the panel: `(weight_g, space_ml)` by carrier.
    pub loads: Vec<(u128, u128)>,
    /// Carried vehicle and its carrier, as indices into the expedition's vehicles.
    pub carried: Vec<(usize, usize)>,
}

/// A carrier with what it has room for.
pub(crate) struct Room {
    pub(crate) weight_g: u128,
    pub(crate) space_ml: u128,
}

/// A kind of thing to place: so many identical units that each weigh and take up so much. Vehicles come first, then animals, then
/// goods (`rank`), each by decreasing space, then decreasing weight, then `key` (kind order and number, or the good's order).
pub(crate) struct Item {
    pub(crate) rank: u8,
    pub(crate) space_ml: u128,
    pub(crate) weight_g: u128,
    pub(crate) key: usize,
    pub(crate) units: u64,
}

impl Item {
    /// The order in which things are placed, whatever number there is of each.
    pub(super) fn placed_before(&self, other: &Self) -> std::cmp::Ordering {
        self.rank
            .cmp(&other.rank)
            .then(other.space_ml.cmp(&self.space_ml))
            .then(other.weight_g.cmp(&self.weight_g))
            .then(self.key.cmp(&other.key))
    }
}

/// Puts `units` of an item into the first carrier of `rooms` that has room for each, as many as fit before the next, in whole units.
/// Returns the carrier each batch went to as `(carrier, units)`, or `None` if some unit has no carrier.
pub(crate) fn first_fit(rooms: &mut [Room], item: &Item) -> Option<Vec<(usize, u64)>> {
    let mut left = u128::from(item.units);
    let mut batches = Vec::new();
    for (index, room) in rooms.iter_mut().enumerate() {
        if left == 0 {
            break;
        }
        let by_weight = room
            .weight_g
            .checked_div(item.weight_g)
            .unwrap_or(u128::MAX);
        let by_space = room
            .space_ml
            .checked_div(item.space_ml)
            .unwrap_or(u128::MAX);
        let fit = by_weight.min(by_space).min(left);
        if fit == 0 {
            continue;
        }
        room.weight_g -= fit * item.weight_g;
        room.space_ml -= fit * item.space_ml;
        left -= fit;
        batches.push((index, u64::try_from(fit).ok()?));
    }
    (left == 0).then_some(batches)
}

/// Which species index an animal good is, if it is one.
#[must_use]
#[inline]
pub fn species_of(rules: &Rules, good: usize) -> Option<usize> {
    let id = &rules.goods.get(good)?.id;
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == *id)
}

/// The expedition's vehicles in carrier order: by kind in the rules' order, then by number (11c.2 rule 5).
fn kind_order(vehicles: &[ExpeditionVehicle]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..vehicles.len()).collect();
    order.sort_by_key(|index| (vehicles[*index].kind, vehicles[*index].number));
    order
}

/// Works out who moves on a leg and what each carries, for the load `cargo` and `supplies` (both in rules order), or `None` when the
/// leg cannot be made with these vehicles, people and load.
///
/// On land the vehicles that move are the ones with a pace on land; a boat is carried whole in one of them. On water the boats move
/// and the land vehicles and live animals are carried. On foot each person's pack is a carrier and no vehicle moves (r161).
/// People are assigned the fewest crew of each moving vehicle first, then the drovers, then spare people up to full crews, and anyone
/// left walks (11d.1).
#[must_use]
pub fn assign_leg(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    cargo: &[u64],
    supplies: &[u64],
    mode: Mode,
) -> Option<Assigned> {
    assign_partly(rules, vehicles, people, cargo, supplies, &[], mode)
}

/// What each carrier holds on a leg when the supplies `loaded` have since lost `eaten` (by good; none where the slice is short): the
/// load is packed as it was loaded and the eaten units are taken out of the last carriers that hold the good, so a load that packed
/// still packs after food is eaten and wear is spent, which a fresh first-fit of the smaller load does not promise (11b.3 rule 9).
pub(crate) fn assign_partly(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    cargo: &[u64],
    supplies: &[u64],
    eaten: &[u64],
    mode: Mode,
) -> Option<Assigned> {
    assign_partly_with_cargo_losses(
        rules,
        vehicles,
        people,
        cargo,
        supplies,
        eaten,
        &[],
        &[],
        &[],
        &[],
        &[],
        mode,
    )
}

pub(super) struct LegLoad<'a> {
    order: Vec<usize>,
    pub(super) kinds: Vec<&'a crate::VehicleKind>,
    pub(super) moving: Vec<usize>,
    pub(super) rooms: Vec<Room>,
    pub(super) items: Vec<Item>,
    driven: Vec<(usize, u64)>,
}

pub(super) fn cargo_item(
    rules: &Rules,
    good: usize,
    item: &crate::Good,
    species: Option<usize>,
    units: u64,
) -> Option<Item> {
    let (rank, space_ml) = if let Some(species) = species {
        let animal = &rules.herd_species[species].animal;
        (1, rules.expedition.driven(animal)?.aboard_ml)
    } else {
        (2, item.volume_ml)
    };
    Some(Item {
        rank,
        space_ml: u128::from(space_ml),
        weight_g: u128::from(item.weight_g),
        key: good,
        units,
    })
}

/// The grams and millilitres one unit of a good takes up as cargo; none for an animal no trip can load.
#[must_use]
pub fn unit_load(rules: &Rules, good: usize) -> Option<(u128, u128)> {
    let definition = rules.goods.get(good)?;
    let unit = cargo_item(rules, good, definition, species_of(rules, good), 1)?;
    Some((unit.weight_g, unit.space_ml))
}

/// The carriers, riding vehicles, packed goods and driven stock of a leg.
pub(super) fn leg_load<'a>(
    rules: &'a Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    cargo: &[u64],
    supplies: &[u64],
    mode: Mode,
) -> Option<LegLoad<'a>> {
    let order = kind_order(vehicles);
    let kinds: Vec<&crate::VehicleKind> = vehicles
        .iter()
        .map(|vehicle| rules.vehicles.get(vehicle.kind as usize))
        .collect::<Option<_>>()?;
    let on_foot = vehicles.is_empty();
    if on_foot && mode == Mode::Water {
        return None;
    }
    let moves = |kind: &crate::VehicleKind| match mode {
        Mode::Land => kind.land_pace_pm.is_some(),
        Mode::Water => kind.water.is_some(),
    };
    let moving: Vec<usize> = order.iter().copied().filter(|i| moves(kinds[*i])).collect();
    if !on_foot && moving.is_empty() {
        return None;
    }
    // The carriers are the moving vehicles or, on foot, the people's packs.
    let rooms: Vec<Room> = if on_foot {
        (0..people)
            .map(|_| Room {
                weight_g: u128::from(rules.expedition.pack_g),
                space_ml: u128::from(rules.expedition.pack_ml),
            })
            .collect()
    } else {
        moving
            .iter()
            .map(|i| Room {
                weight_g: u128::from(kinds[*i].carries_g),
                space_ml: u128::from(kinds[*i].carries_ml),
            })
            .collect()
    };
    let mut items: Vec<Item> = Vec::new();
    // A vehicle that does not move on this leg rides whole, and one nothing can carry cannot make the leg (T15).
    for (position, index) in order.iter().enumerate() {
        if moves(kinds[*index]) {
            continue;
        }
        let (Some(weight), Some(space)) = (kinds[*index].carried_g, kinds[*index].carried_ml)
        else {
            return None;
        };
        items.push(Item {
            rank: 0,
            space_ml: u128::from(space),
            weight_g: u128::from(weight),
            key: position,
            units: 1,
        });
    }
    let mut driven: Vec<(usize, u64)> = Vec::new();
    for (good, item) in rules.goods.iter().enumerate() {
        let cargo_units = cargo.get(good).copied().unwrap_or(0);
        let supply_units = supplies.get(good).copied().unwrap_or(0);
        let total = cargo_units.checked_add(supply_units)?;
        if total == 0 {
            continue;
        }
        if let Some(species) = species_of(rules, good) {
            if supply_units != 0 {
                return None;
            }
            if mode == Mode::Land {
                driven.push((species, cargo_units));
            } else {
                items.push(cargo_item(rules, good, item, Some(species), total)?);
            }
        } else {
            items.push(cargo_item(rules, good, item, None, total)?);
        }
    }
    Some(LegLoad {
        order,
        kinds,
        moving,
        rooms,
        items,
        driven,
    })
}

/// How many more units of one good the carriers' summed room could take.
#[must_use]
pub fn room_for_more(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    cargo: &[u64],
    supplies: &[u64],
    mode: Mode,
    good: usize,
) -> u64 {
    let species = species_of(rules, good);
    if mode == Mode::Land && species.is_some() {
        // Driven animals use drovers, not the carriers' room.
        return u64::MAX;
    }
    let Some(unit) = cargo_item(rules, good, &rules.goods[good], species, 1) else {
        return 0;
    };
    let Some(load) = leg_load(rules, vehicles, people, cargo, supplies, mode) else {
        return 0;
    };
    let mut weight = load.rooms.iter().map(|room| room.weight_g).sum::<u128>();
    let mut space = load.rooms.iter().map(|room| room.space_ml).sum::<u128>();
    for item in load.items {
        let Some(left) = weight.checked_sub(item.weight_g * u128::from(item.units)) else {
            return 0;
        };
        weight = left;
        let Some(left) = space.checked_sub(item.space_ml * u128::from(item.units)) else {
            return 0;
        };
        space = left;
    }
    let by_weight = weight.checked_div(unit.weight_g).unwrap_or(u128::MAX);
    let by_space = space.checked_div(unit.space_ml).unwrap_or(u128::MAX);
    u64::try_from(by_weight.min(by_space)).unwrap_or(u64::MAX)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The original load and each type of loss determine the saved carrier slots."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The carriers, saved slots and crews are fixed in one ordered pass."
)]
fn assign_partly_with_cargo_losses(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    cargo: &[u64],
    supplies: &[u64],
    eaten: &[u64],
    cargo_lost: &[u64],
    after_eaten: &[u64],
    after_cargo_lost: &[u64],
    appended: &[u64],
    appended_lost: &[u64],
    mode: Mode,
) -> Option<Assigned> {
    let LegLoad {
        order,
        kinds,
        moving,
        mut rooms,
        mut items,
        mut driven,
    } = leg_load(rules, vehicles, people, cargo, supplies, mode)?;
    let on_foot = vehicles.is_empty();
    items.sort_by(Item::placed_before);
    let mut loads = vec![(0_u128, 0_u128); rooms.len()];
    let mut carried = Vec::new();
    // Where each batch of goods went, to take what has been eaten out of the last of them.
    let mut placed: Vec<(usize, usize, u128, u128, &Item)> = Vec::new();
    let mut cargo_unplaced = vec![0; rules.goods.len()];
    for (target, value) in cargo_unplaced.iter_mut().zip(cargo) {
        *target = *value;
    }
    for item in &items {
        for (carrier, count) in first_fit(&mut rooms, item)? {
            if item.rank == 0 {
                carried.push((order[item.key], moving[carrier]));
            }
            let count = u128::from(count);
            loads[carrier].0 += count * item.weight_g;
            loads[carrier].1 += count * item.space_ml;
            if item.rank == 2 {
                let cargo_left = cargo_unplaced.get_mut(item.key)?;
                let cargo_count = count.min(u128::from(*cargo_left));
                *cargo_left -= u64::try_from(cargo_count).ok()?;
                placed.push((item.key, carrier, cargo_count, count - cargo_count, item));
            }
        }
    }
    for (losses, cargo_kind) in [(eaten, false), (cargo_lost, true)] {
        for (good, gone) in losses.iter().enumerate() {
            let mut gone = u128::from(*gone);
            for (_, carrier, cargo_count, supply_count, item) in
                placed.iter().rev().filter(|batch| batch.0 == good)
            {
                let available = if cargo_kind {
                    *cargo_count
                } else {
                    *supply_count
                };
                let taken = gone.min(available);
                loads[*carrier].0 -= taken * item.weight_g;
                loads[*carrier].1 -= taken * item.space_ml;
                rooms[*carrier].weight_g += taken * item.weight_g;
                rooms[*carrier].space_ml += taken * item.space_ml;
                gone -= taken;
            }
            if gone != 0 {
                return None;
            }
        }
    }
    // Add unsold cargo into vacant slots without moving the bought load.
    let mut extra = Vec::new();
    for (good, &units) in appended.iter().enumerate() {
        if units == 0 {
            continue;
        }
        let item = rules.goods.get(good)?;
        if let Some(species) = species_of(rules, good) {
            if mode == Mode::Land {
                let lost = appended_lost.get(good).copied().unwrap_or(0);
                driven.push((species, units.checked_sub(lost)?));
                continue;
            }
            let aboard = rules
                .expedition
                .driven(&rules.herd_species[species].animal)?;
            extra.push(Item {
                rank: 1,
                space_ml: u128::from(aboard.aboard_ml),
                weight_g: u128::from(item.weight_g),
                key: good,
                units,
            });
        } else {
            extra.push(Item {
                rank: 2,
                space_ml: u128::from(item.volume_ml),
                weight_g: u128::from(item.weight_g),
                key: good,
                units,
            });
        }
    }
    extra.sort_by(Item::placed_before);
    let mut extra_placed = Vec::new();
    for item in &extra {
        for (carrier, count) in first_fit(&mut rooms, item)? {
            let count = u128::from(count);
            loads[carrier].0 += count * item.weight_g;
            loads[carrier].1 += count * item.space_ml;
            extra_placed.push((item.key, carrier, count, item));
        }
    }
    // Later losses vacate their original slots after appended cargo has been placed.
    for (before, losses, cargo_kind) in [
        (eaten, after_eaten, false),
        (cargo_lost, after_cargo_lost, true),
    ] {
        for (good, gone) in losses.iter().enumerate() {
            let mut skip = u128::from(before.get(good).copied().unwrap_or(0));
            let mut gone = u128::from(*gone);
            for (_, carrier, cargo_count, supply_count, item) in
                placed.iter().rev().filter(|batch| batch.0 == good)
            {
                let count = if cargo_kind {
                    *cargo_count
                } else {
                    *supply_count
                };
                let skipped = skip.min(count);
                skip -= skipped;
                let taken = gone.min(count - skipped);
                loads[*carrier].0 -= taken * item.weight_g;
                loads[*carrier].1 -= taken * item.space_ml;
                gone -= taken;
            }
            if gone != 0 {
                return None;
            }
        }
    }
    for (good, gone) in appended_lost.iter().enumerate() {
        if mode == Mode::Land && species_of(rules, good).is_some() {
            continue;
        }
        let mut gone = u128::from(*gone);
        for (_, carrier, count, item) in extra_placed.iter().rev().filter(|batch| batch.0 == good) {
            let taken = gone.min(*count);
            loads[*carrier].0 -= taken * item.weight_g;
            loads[*carrier].1 -= taken * item.space_ml;
            gone -= taken;
        }
        if gone != 0 {
            return None;
        }
    }
    // The crew (11d.1): the fewest of each moving vehicle, then the drovers, then spare people up to the full crews.
    let driven_total = driven
        .iter()
        .try_fold(0_u64, |sum, (_, units)| sum.checked_add(*units))?;
    let drovers = driven_total.div_ceil(rules.expedition.animals_per_drover);
    let mut crews = vec![0_u64; moving.len()];
    let mut left = people;
    for (slot, index) in moving.iter().enumerate().filter(|_| !on_foot) {
        let fewest = kinds[*index].crew_fewest;
        left = left.checked_sub(fewest)?;
        crews[slot] = fewest;
    }
    left = left.checked_sub(drovers)?;
    for (slot, index) in moving.iter().enumerate().filter(|_| !on_foot) {
        let added = (kinds[*index].crew_full - crews[slot]).min(left);
        crews[slot] += added;
        left -= added;
    }
    Some(Assigned {
        moving: moving
            .iter()
            .enumerate()
            .map(|(slot, index)| (*index, crews[slot], loads[slot].0))
            .collect(),
        walkers: left,
        drovers,
        driven: driven.into_iter().map(|(species, _)| species).collect(),
        loads,
        carried,
    })
}

/// How a load that has lost goods since it was packed lies on the vehicles, or `None` where it does not fit.
#[expect(
    clippy::too_many_arguments,
    reason = "The saved cargo and supplies are each compared with their remaining amounts."
)]
#[must_use]
pub fn assign_after_losses(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    packed_cargo: &[u64],
    cargo: &[u64],
    loaded: &[u64],
    supplies: &[u64],
    mode: Mode,
) -> Option<Assigned> {
    if packed_cargo.len() != cargo.len() || loaded.len() != supplies.len() {
        return None;
    }
    let cargo_lost = packed_cargo
        .iter()
        .zip(cargo)
        .map(|(packed, now)| packed.checked_sub(*now))
        .collect::<Option<Vec<_>>>()?;
    let eaten = loaded
        .iter()
        .zip(supplies)
        .map(|(packed, now)| packed.checked_sub(*now))
        .collect::<Option<Vec<_>>>()?;
    assign_partly_with_cargo_losses(
        rules,
        vehicles,
        people,
        packed_cargo,
        loaded,
        &eaten,
        &cargo_lost,
        &[],
        &[],
        &[],
        &[],
        mode,
    )
}

/// How a load bought at the market lies on the vehicles for the way home, or `None` where it does not fit.
#[expect(
    clippy::too_many_arguments,
    reason = "Both saved lots and their current balances determine the return packing."
)]
#[must_use]
pub fn assign_market_load(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    bought: &[u64],
    appended: &[u64],
    cargo: &[u64],
    loaded: &[u64],
    supplies: &[u64],
    departure: Option<(&[u64], &[u64])>,
    mode: Mode,
) -> Option<Assigned> {
    if bought.len() != cargo.len()
        || appended.len() != cargo.len()
        || loaded.len() != supplies.len()
    {
        return None;
    }
    let mut bought_lost = Vec::with_capacity(cargo.len());
    let mut after_bought_lost = Vec::with_capacity(cargo.len());
    let mut appended_lost = Vec::with_capacity(cargo.len());
    for (good, ((base, extra), current)) in bought.iter().zip(appended).zip(cargo).enumerate() {
        if *base != 0 && *extra != 0 {
            return None;
        }
        if *base != 0 {
            let at_departure =
                departure.map_or(Some(*current), |(goods, _)| goods.get(good).copied())?;
            bought_lost.push(base.checked_sub(at_departure)?);
            after_bought_lost.push(at_departure.checked_sub(*current)?);
            appended_lost.push(0);
        } else {
            bought_lost.push(0);
            after_bought_lost.push(0);
            appended_lost.push(extra.checked_sub(*current)?);
        }
    }
    let at_departure = departure.map_or(supplies, |(_, supplies)| supplies);
    if at_departure.len() != supplies.len() {
        return None;
    }
    let eaten = loaded
        .iter()
        .zip(at_departure)
        .map(|(packed, then)| packed.checked_sub(*then))
        .collect::<Option<Vec<_>>>()?;
    let after_eaten = at_departure
        .iter()
        .zip(supplies)
        .map(|(then, now)| then.checked_sub(*now))
        .collect::<Option<Vec<_>>>()?;
    assign_partly_with_cargo_losses(
        rules,
        vehicles,
        people,
        bought,
        loaded,
        &eaten,
        &bought_lost,
        &after_eaten,
        &after_bought_lost,
        appended,
        &appended_lost,
        mode,
    )
}

/// A moving vehicle's pace: its base pace times its load factor, rounded down, times its crew factor, rounded down (11c.2 rule 4).
pub(crate) fn vehicle_pace(
    rules: &Rules,
    kind: &crate::VehicleKind,
    mode: Mode,
    crew: u64,
    weight_g: u128,
) -> u32 {
    let base = match mode {
        Mode::Land => kind.land_pace_pm.unwrap_or(0),
        // A boat's own speeds are its profile's; its pace is the walking pace's thousand.
        Mode::Water => rules.expedition.walking_pace_pm,
    };
    let slowing = u128::from(rules.expedition.full_load_slowing_pm);
    let load = 1000
        - (slowing * weight_g)
            .checked_div(u128::from(kind.carries_g))
            .unwrap_or(0)
            .min(slowing);
    let paced = u128::from(base) * load / 1000;
    let crew_factor = if kind.crew_full > kind.crew_fewest {
        let spread = u128::from(rules.expedition.short_crew_slowing_pm);
        let short = u128::from(kind.crew_full - crew.min(kind.crew_full));
        1000 - (spread * short) / u128::from(kind.crew_full - kind.crew_fewest)
    } else {
        1000
    };
    u32::try_from(paced * crew_factor / 1000).unwrap_or(u32::MAX)
}

/// The pace of an expedition on a leg, and what sets it (11c.2 rule 4): the least of its moving vehicles' paces (each already lowered
/// by its load and crew), its walkers' pace and its driven species' paces, then lowered again by half when its supplies are gone.
#[must_use]
pub fn pace_of(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    assigned: &Assigned,
    mode: Mode,
    gone: bool,
    on_foot: bool,
) -> (u32, Limiter) {
    let mut best: Option<(u32, Limiter)> = None;
    let mut offer = |pace: u32, limiter: Limiter| {
        if best.is_none_or(|(least, _)| pace < least) {
            best = Some((pace, limiter));
        }
    };
    for (index, crew, weight) in &assigned.moving {
        let vehicle = &vehicles[*index];
        let Some(kind) = rules.vehicles.get(vehicle.kind as usize) else {
            continue;
        };
        offer(
            vehicle_pace(rules, kind, mode, *crew, *weight),
            Limiter::Vehicle(vehicle.kind),
        );
    }
    if mode == Mode::Land && (assigned.walkers > 0 || on_foot) {
        offer(rules.expedition.walking_pace_pm, Limiter::Walkers);
    }
    if mode == Mode::Land {
        for species in &assigned.driven {
            if let Some(animal) = rules
                .herd_species
                .get(*species)
                .and_then(|item| rules.expedition.driven(&item.animal))
            {
                offer(
                    animal.pace_pm,
                    Limiter::Species(u32::try_from(*species).unwrap_or(u32::MAX)),
                );
            }
        }
    }
    let (pace, limiter) = best.unwrap_or((rules.expedition.walking_pace_pm, Limiter::Nothing));
    if gone {
        let pace =
            u32::try_from(u64::from(pace) * u64::from(rules.expedition.no_supplies_pace_pm) / 1000)
                .unwrap_or(u32::MAX);
        return (pace.max(1), limiter);
    }
    (pace.max(1), limiter)
}

/// How far `budget` hours of travel take an expedition along `legs` from `leg` and `done`, at a pace that may change at the next
/// leg: returns the new leg, the new fraction and whether the end was reached, with the pace for each leg given by `pace_at`.
///
/// A leg that takes no time is crossed at once. Reaching the end of the last leg is arriving; the hours the budget has left over are
/// then not used.
///
/// A leg gated by the tide (CK-493) is entered only with travel left in the budget and while `open` says the hour's tide leaves it open:
/// a party that stands at its start (no progress) otherwise waits there, the whole budget spent as an hour of the trip, and one that
/// has entered goes on whatever the tide does. Entering skips the delay planning counted at the start, the wait the tide really gave
/// having been waited out.
pub fn advance<F, S, O>(
    legs: &[Leg],
    leg: &mut usize,
    done: &mut Hours,
    mut budget: Hours,
    mut pace_at: F,
    mut spent: S,
    open: O,
) -> bool
where
    F: FnMut(usize) -> u32,
    S: FnMut(usize, &Hours),
    O: Fn(&Leg) -> bool,
{
    loop {
        let Some(current) = legs.get(*leg) else {
            return true;
        };
        let pace = pace_at(*leg);
        if current.tide.is_some() && *done == whole(0) {
            if budget == whole(0) {
                return false;
            }
            if !open(current) {
                spent(*leg, &budget);
                return false;
            }
            *done = current.entry();
        }
        let remaining = current.hours_left(done, pace);
        if remaining <= budget {
            spent(*leg, &remaining);
            budget -= remaining;
            *leg += 1;
            *done = whole(0);
            continue;
        }
        spent(*leg, &budget);
        *done = current.progress_after(done, &budget, pace);
        return false;
    }
}
