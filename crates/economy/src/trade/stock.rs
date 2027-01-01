//! Waiting-job demand, goods and animals, and build orders.

use super::{Job, JobKind, convert, last_hour};
use crate::animal_lots::{AnimalLot, Stand};
use crate::herd_condition::HerdTransfer;
use crate::{
    DataError, EconomyState, PlaceState, Rules, building_market_sells,
    choose::VehicleParts,
    food_lots::{FoodStore, PlaceFood},
    herd_levels, herd_maximums, herd_standard_level,
    home_goods::HomeParts,
    missing_data, resolve_owner_shares,
    stored_feed::parts_of,
    swap::wide_shares,
};
use std::collections::BTreeMap;

/// The place's whole lacks, as `(goods by pop, animals by pop)`: what the pops' waiting jobs want and have not got, which is added to
/// their buy orders (r5 3.4) and to what they seek in the exchange.
pub(crate) fn lacks(rules: &Rules, place: &PlaceState) -> (Vec<Vec<u64>>, Vec<Vec<u64>>) {
    let mut goods = vec![vec![0_u64; rules.goods.len()]; place.pops.len()];
    let mut animals = vec![vec![0_u64; rules.herd_species.len()]; place.pops.len()];
    for job in &place.trade.jobs {
        let pop = job.pop as usize;
        for (good, total) in goods[pop].iter_mut().enumerate() {
            *total = total.saturating_add(job.lack(good));
        }
        for (species, total) in animals[pop].iter_mut().enumerate() {
            *total = total.saturating_add(job.animal_lack(species));
        }
    }
    (goods, animals)
}

/// The units of a good a pop's waiting jobs still lack in all: what a swap may deliver straight into their stockpiles, beyond what the
/// pop's own store has room for (r5 3.4: the job's stockpile is its own receiving account).
pub(crate) fn lack_of(place: &PlaceState, pop: usize, good: usize) -> u64 {
    place
        .trade
        .jobs
        .iter()
        .filter(|job| job.pop as usize == pop)
        .fold(0, |sum, job| sum.saturating_add(job.lack(good)))
}

/// Delivers goods a pop received for its jobs straight into the oldest of its jobs that lack them, never through its store, and
/// returns how many units went in (r5 3.4: goods got for a job go to the job).
pub(crate) fn deliver_good(place: &mut PlaceState, pop: usize, good: usize, units: u64) -> u64 {
    let mut left = units;
    let mut moved = 0;
    for job in &mut place.trade.jobs {
        if left == 0 {
            break;
        }
        if job.pop as usize != pop {
            continue;
        }
        let take = job.lack(good).min(left);
        job.stock[good] += take;
        left -= take;
        moved += take;
    }
    moved
}

/// Where an arriving head goes (11b.1 rule 1): to the trader's oldest job that still lacks that species, else to the first herd of
/// that species, by building order, that the trader owns and that is below its standard level, else to the first such herd below its
/// maximum. Returns the heads that found no place.
pub(crate) fn place_head(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    species: usize,
    mut arriving: HerdTransfer,
) -> Result<HerdTransfer, DataError> {
    let mut starved = 0;
    for job in &mut place.trade.jobs {
        let take = job.animal_lack(species).min(arriving.heads);
        if job.pop as usize == pop && take > 0 {
            starved += job.herd(rules, species).put(arriving.split(take)?)?;
        }
    }
    let ownership = (0..place.buildings.len())
        .map(|index| resolve_owner_shares(place, index))
        .collect::<Result<Vec<_>, _>>()?;
    // What goes to one herd goes there at once, whether below its standard level or above it.
    let mut coming = vec![HerdTransfer::default(); place.buildings.len()];
    for to_standard in [true, false] {
        for (index, building) in place.buildings.iter().enumerate() {
            if arriving.heads == 0 {
                break;
            }
            if ownership[index].get(pop).copied().unwrap_or(0) == 0 {
                continue;
            }
            let Some(maximum) = herd_maximums(rules, building)?[species] else {
                continue;
            };
            let limit = if to_standard {
                herd_standard_level(rules, maximum)
            } else {
                maximum
            };
            let room = limit.saturating_sub(building.herds[species] + coming[index].heads);
            let taken = room.min(arriving.heads);
            coming[index].join(arriving.split(taken)?)?;
        }
    }
    for (building, coming) in place.buildings.iter_mut().zip(coming) {
        if coming.heads > 0 {
            starved += building.put_heads(rules, species, coming)?;
        }
    }
    crate::herd_condition::record_starved(rules, place, Some(pop), species, starved)?;
    Ok(arriving)
}

/// What `take` got for a job.
pub(crate) struct Taken {
    pub(crate) goods: Vec<u64>,
    /// The animals by species, with their fleece and how they stand.
    pub(crate) herds: Vec<HerdTransfer>,
    /// The building, good and units of each draw on a building's own stock.
    drawn: Vec<(usize, usize, u64)>,
}

impl Taken {
    /// The heads by species.
    pub(crate) fn animals(&self) -> Vec<u64> {
        self.herds.iter().map(|herd| herd.heads).collect()
    }
}

/// Takes from a pop what it holds of the given needs, for a job: its store first, then its storehouse accounts, then its part of the
/// spare stock of the buildings it owns, animals from the herds it owns above their standard levels (r5 3.4). Returns what was got.
/// Forecasts call it on a copy, so it records no workshop earnings; the job that really loads does. A vehicle order (`for_vehicle`) may
/// take the household's own animals whatever its standing asks and the herd normally keeps (CK-731). Food in the buildings comes from
/// its owner's own lots in `store`, above what the home counts on, and is taken off them (CK-810).
///
/// Grain that must be milled is taken last, against what the home needs of it then: the food that the job takes feeds nobody (CK-894).
#[expect(
    clippy::too_many_arguments,
    reason = "The job's existing holding and age are needed for each source transfer."
)]
pub(crate) fn take(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    pop: usize,
    goods: &[u64],
    animals: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    job_stock: &[u64],
    job_age: &mut crate::spoilage::Ages,
    for_vehicle: bool,
    store: &mut FoodStore<'_>,
) -> Result<Taken, DataError> {
    let none = crate::food_plan::Kept::default();
    if !wants_grain(rules, goods) {
        return take_part(
            rules,
            place,
            prices,
            pop,
            goods,
            animals,
            locks,
            job_stock,
            job_age,
            for_vehicle,
            store,
            &none,
        );
    }
    let part = |grain: bool| -> Vec<u64> {
        let rows = goods.iter().zip(&rules.goods);
        rows.map(|(&units, good)| {
            if good.is_unmilled() == grain {
                units
            } else {
                0
            }
        })
        .collect()
    };
    let mut taken = take_part(
        rules,
        place,
        prices,
        pop,
        &part(false),
        animals,
        locks,
        job_stock,
        job_age,
        for_vehicle,
        store,
        &none,
    )?;
    let kept = {
        let view = locks
            .supply_view(place, rules)
            .ok_or_else(|| missing_data("trade.take".into(), "invalid estate locks"))?;
        crate::food_plan::kept_with(rules, &view, pop, &store.lots)?
    };
    let no_animals = vec![0; animals.len()];
    let grain = take_part(
        rules,
        place,
        prices,
        pop,
        &part(true),
        &no_animals,
        locks,
        job_stock,
        job_age,
        for_vehicle,
        store,
        &kept,
    )?;
    for (sum, units) in taken.goods.iter_mut().zip(grain.goods) {
        *sum += units;
    }
    taken.drawn.extend(grain.drawn);
    Ok(taken)
}

/// Whether any of `goods` is grain that must be milled.
fn wants_grain(rules: &Rules, goods: &[u64]) -> bool {
    let mut rows = goods.iter().zip(&rules.goods);
    rows.any(|(&units, good)| units > 0 && good.is_unmilled())
}

#[expect(
    clippy::too_many_lines,
    reason = "Collection keeps each locked source and its transfer together."
)]
#[expect(
    clippy::too_many_arguments,
    reason = "The job's existing holding and age are needed for each source transfer."
)]
fn take_part(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    pop: usize,
    goods: &[u64],
    animals: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    job_stock: &[u64],
    job_age: &mut crate::spoilage::Ages,
    for_vehicle: bool,
    store: &mut FoodStore<'_>,
    grain: &crate::food_plan::Kept,
) -> Result<Taken, DataError> {
    let mut drawn = Vec::new();
    let mut got = vec![0_u64; goods.len()];
    let mut head = vec![0_u64; animals.len()];
    let mut herds = vec![HerdTransfer::default(); animals.len()];
    for (good, &lack) in goods.iter().enumerate() {
        let parts = HomeParts::of(place, Some(locks), pop, good, lack, grain)?;
        parts.take(place, pop, good, job_stock[good], job_age)?;
        crate::fuel::debit_comfort_first(rules, &mut place.pops[pop], good, parts.store);
        got[good] = parts.units();
    }
    let locked_view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place, rules)
                .ok_or_else(|| missing_data("trade.take".into(), "invalid estate locks"))?,
        )
    };
    let sells = building_market_sells(rules, locked_view.as_ref().unwrap_or(&*place), prices)?;
    let ownership = (0..place.buildings.len())
        .map(|index| resolve_owner_shares(place, index))
        .collect::<Result<Vec<_>, _>>()?;
    let wanted = |good: usize| goods[good] > got[good];
    let foods = foods(rules);
    let own_food = if (0..goods.len()).any(|good| foods[good] && wanted(good)) {
        store.spare_of(rules, locked_view.as_ref().unwrap_or(&*place), pop)?
    } else {
        Vec::new()
    };
    let food = |building: usize, good: usize| {
        let units = own_food.get(building).map_or(0, |row| row[good]);
        foods[good].then_some(units)
    };
    let kept = kept_from_job(
        rules,
        place,
        locked_view.as_ref().unwrap_or(&*place),
        prices,
        pop,
        wanted,
        &sells,
        &ownership,
        food,
    )?;
    let mut harnessed: Vec<_> = (0..animals.len())
        .map(|species| in_harness(place, species))
        .collect();
    for b in 0..place.buildings.len() {
        let weights = &ownership[b];
        let owns = weights.get(pop).is_some_and(|owners| *owners > 0);
        let has_food = own_food
            .get(b)
            .is_some_and(|row| row.iter().any(|&units| units > 0));
        if !owns && !has_food {
            continue;
        }
        let status = crate::status::herd_plan_with_locks(rules, place, locks, true)
            .ok_or_else(|| missing_data("trade.take".into(), "invalid status herd plan"))?;
        let herd_view = if locks.is_empty() {
            std::borrow::Cow::Borrowed(&place.buildings[b])
        } else {
            locks
                .building_supply_view(place, b, rules)
                .ok_or_else(|| missing_data("trade.take".into(), "invalid estate locks"))?
        };
        let offers = herd_levels(rules, &herd_view)?;
        let available_heads = herd_view.herds.clone();
        drop(herd_view);
        let building = &mut place.buildings[b];
        for (good, lack) in goods.iter().enumerate() {
            let wanted = *lack - got[good];
            if wanted == 0 {
                continue;
            }
            let part = match food(b, good) {
                Some(units) => u128::from(units),
                None if owns => parts_of(building, good, sells[b][good], weights)
                    .map_err(|problem| missing_data("trade.take".to_owned(), problem))?[pop],
                None => 0,
            };
            let share = part - kept.get(&(b, good)).copied().unwrap_or(0);
            let moved = u64::try_from(share).unwrap_or(u64::MAX).min(wanted);
            if moved == 0 {
                continue;
            }
            let id = u32::try_from(good)
                .map_err(|_| missing_data("trade.take".into(), "good index overflow"))?;
            let reserved = locks
                .building_good_split(b, id)
                .ok_or_else(|| missing_data("trade.take".into(), "invalid building lock split"))?;
            let physical = building_draw_source(building, good)?;
            let source_age = if building.storehouse_accounts.is_some() {
                &mut building.recipe_state.communal_spoilage
            } else {
                &mut building.recipe_state.stock_spoilage
            };
            let destination = job_stock[good]
                .checked_add(got[good])
                .ok_or_else(|| missing_data("trade.spoilage".into(), "job stock overflow"))?;
            source_age
                .transfer(job_age, id, physical, moved, destination, 1)
                .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid building age"))?;
            crate::daily_production::debit_building(
                building,
                good,
                moved,
                reserved,
                crate::daily_production::DrawSource::Ordinary,
            )
            .ok_or_else(|| missing_data("trade.take".into(), "invalid building stock draw"))?;
            if foods[good] {
                store.lots.take(b, pop, good, moved)?;
            }
            drawn.push((b, good, moved));
            got[good] += moved;
        }
        if !owns {
            continue;
        }
        for (species, lack) in animals.iter().enumerate() {
            let wanted = *lack - head[species];
            if wanted == 0 {
                continue;
            }
            let unlocked = available_heads.get(species).copied().unwrap_or(0);
            let share = if for_vehicle {
                own_heads(unlocked, weights, &harnessed[species], pop)
            } else {
                let free = unlocked.saturating_sub(status.reserve[b][species]);
                wide_shares(u128::from(offers[species].0.min(free)), weights)
                    .map(|shares| shares[pop])
            }
            .map_err(|problem| missing_data("trade.take".to_owned(), problem))?;
            let moved = u64::try_from(share).unwrap_or(u64::MAX).min(wanted);
            if moved == 0 {
                continue;
            }
            herds[species].join(building.take_heads(rules, species, moved)?)?;
            head[species] += moved;
            harnessed[species][pop] = harnessed[species][pop].saturating_add(moved);
        }
    }
    Ok(Taken {
        goods: got,
        herds,
        drawn,
    })
}

/// The heads of a species each household has in harness: the living teams of its vehicles, at home or away, and the animals that its
/// standing orders hold for a vehicle (CK-731, CK-882).
pub(crate) fn in_harness(place: &PlaceState, species: usize) -> Vec<u64> {
    let mut heads = vec![0_u64; place.pops.len()];
    let vehicles = place.trade.vehicles.iter();
    let built = vehicles.map(|vehicle| (vehicle.pop, &vehicle.animals));
    let orders = place.trade.jobs.iter().filter(|job| job.for_harness());
    let ordered = orders.map(|job| (job.pop, &job.animals));
    for (pop, animals) in built.chain(ordered) {
        if let Some(sum) = heads.get_mut(pop as usize) {
            *sum = sum.saturating_add(animals.get(species).copied().unwrap_or(0));
        }
    }
    heads
}

/// A household's own heads of a herd, which it may put to a vehicle of its own (CK-731): its share of the unlocked heads and of those
/// the herd's owners have in harness, less those it has in harness itself, and never more than the unlocked heads.
fn own_heads(
    unlocked: u64,
    weights: &[u64],
    harnessed: &[u64],
    pop: usize,
) -> Result<u128, &'static str> {
    let owners = weights.iter().zip(harnessed);
    let all = owners
        .filter(|(weight, _)| **weight > 0)
        .fold(u128::from(unlocked), |sum, (_, heads)| {
            sum.saturating_add(u128::from(*heads))
        });
    let own = wide_shares(all, weights)?[pop].saturating_sub(u128::from(harnessed[pop]));
    Ok(own.min(u128::from(unlocked)))
}

/// The first `heads` that a household would put to a vehicle out of its herds, in the order in which [`take`] goes through them (CK-881).
pub(crate) fn own_lots(
    place: &PlaceState,
    ownership: &[Vec<u64>],
    unlocked: &[Vec<u64>],
    harnessed: &[u64],
    (pop, species): (usize, usize),
    mut heads: u64,
) -> Result<Vec<AnimalLot>, DataError> {
    let mut lots = Vec::new();
    let mut harnessed = harnessed.to_vec();
    for (building, (weights, herds)) in ownership.iter().zip(unlocked).enumerate() {
        let there = herds.get(species).copied().unwrap_or(0);
        if heads == 0 {
            break;
        }
        if there == 0 || weights.get(pop).is_none_or(|weight| *weight == 0) {
            continue;
        }
        let own = own_heads(there, weights, &harnessed, pop)
            .map_err(|problem| missing_data("trade.take".to_owned(), problem))?;
        let part = u64::try_from(own).unwrap_or(u64::MAX).min(heads);
        let conditions = &place.buildings[building].recipe_state.conditions;
        if part > 0 {
            lots.push(AnimalLot {
                from: Stand::Building(building),
                points: conditions.points(species),
                heads: part,
            });
        }
        harnessed[pop] = harnessed[pop].saturating_add(part);
        heads -= part;
    }
    Ok(lots)
}

/// By good, whether it is food that the owners' lots divide.
fn foods(rules: &Rules) -> Vec<bool> {
    let live = crate::live_species(rules);
    (0..rules.goods.len())
        .map(|good| crate::food_lots::is_market_food(rules, &live, good))
        .collect()
}

/// What a household's workshops keep for one another of the goods its job still lacks, by building and good (CK-712). `food` gives its
/// own part of a building's food.
#[expect(
    clippy::too_many_arguments,
    reason = "The reckoning takes the loading's own view, prices, offers and shares."
)]
fn kept_from_job(
    rules: &Rules,
    place: &PlaceState,
    view: &PlaceState,
    prices: &[u64],
    pop: usize,
    wanted: impl Fn(usize) -> bool,
    sells: &[Vec<u128>],
    ownership: &[Vec<u64>],
    food: impl Fn(usize, usize) -> Option<u64>,
) -> Result<BTreeMap<(usize, usize), u128>, DataError> {
    let part = |building: usize, good: usize| {
        if let Some(units) = food(building, good) {
            return Ok(u128::from(units));
        }
        if sells[building][good] == 0
            || ownership[building].get(pop).is_none_or(|share| *share == 0)
        {
            return Ok(0);
        }
        let here = &place.buildings[building];
        parts_of(here, good, sells[building][good], &ownership[building])
            .map(|shares| shares[pop])
            .map_err(|problem| missing_data("trade.take".into(), problem))
    };
    let mut parts = BTreeMap::new();
    for (building, state) in place.buildings.iter().enumerate() {
        if crate::is_craft_workshop(&state.kind) {
            for good in (0..rules.goods.len()).filter(|&good| wanted(good)) {
                parts.insert((building, good), part(building, good)?);
            }
        }
    }
    let part = |building, good| parts.get(&(building, good)).copied().unwrap_or(0);
    let claims =
        crate::own_workshops::Claims::standing(rules, place, view, prices, |building, good| {
            part(building, good) > 0
        })?;
    Ok(claims.kept_by(pop, part))
}

/// Whether any of `goods` is food that the owners' lots divide.
pub(crate) fn wants_food(rules: &Rules, goods: &[u64]) -> bool {
    foods(rules)
        .iter()
        .zip(goods)
        .any(|(&food, &units)| food && units > 0)
}

fn building_draw_source(building: &crate::BuildingState, good: usize) -> Result<u64, DataError> {
    building
        .storehouse_accounts
        .as_ref()
        .map_or_else(
            || building.stock.get(good).copied(),
            |accounts| accounts.communal.get(good).copied(),
        )
        .ok_or_else(|| missing_data("trade.take".into(), "invalid building stock draw"))
}

/// Validates and previews personal + multi-storehouse private-account withdrawals for `goods`
/// matching [`HomeParts::of`] + [`HomeParts::take`] without mutating `place`.
#[expect(
    clippy::type_complexity,
    reason = "Returns the previewed HomeParts, drawn totals, spoilage remainders, and per-storehouse account draws."
)]
fn preview_home_parts(
    place: &PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
    pop: usize,
    goods: &[u64],
) -> Result<
    (
        Vec<HomeParts>,
        Vec<u64>,
        Vec<u128>,
        BTreeMap<(usize, usize), u64>,
    ),
    DataError,
> {
    let mut own = Vec::with_capacity(goods.len());
    let mut got = vec![0_u64; goods.len()];
    let mut job_age = vec![0_u128; goods.len()];
    let mut account_drawn = BTreeMap::<(usize, usize), u64>::new();
    let age_fail = || missing_data("home.goods".into(), "invalid holding or its age");
    let short = || missing_data("home.goods".into(), "the home holds too little");
    for (good, &lack) in goods.iter().enumerate() {
        let parts = HomeParts::of(
            place,
            Some(locks),
            pop,
            good,
            lack,
            &crate::food_plan::Kept::default(),
        )?;
        if parts.units() > 0 {
            for (source, moved) in parts.sources(place, pop, good).ok_or_else(age_fail)? {
                let to = (got[good], job_age[good]);
                let after = crate::spoilage::transfer_remainders(source, to, moved, 1);
                job_age[good] = after.ok_or_else(age_fail)?.1;
                got[good] += moved;
            }
            if place.pops[pop].stock.get(good).copied().unwrap_or(0) < parts.store {
                return Err(short());
            }
            for &(house, units) in &parts.accounts {
                let building = place.buildings.get(house).ok_or_else(short)?;
                let held = building
                    .storehouse_accounts
                    .as_ref()
                    .and_then(|accounts| accounts.pops.get(pop)?.get(good).copied())
                    .ok_or_else(short)?;
                let lies = *building.stock.get(good).ok_or_else(short)?;
                if held.min(lies) < units {
                    return Err(short());
                }
                *account_drawn.entry((house, good)).or_default() += units;
            }
        }
        own.push(parts);
    }
    Ok((own, got, job_age, account_drawn))
}

fn validate_post_account_locks(
    locks: &crate::contracts::PlaceEstateLocks,
    supply_view: &PlaceState,
    account_drawn: &BTreeMap<(usize, usize), u64>,
) -> Result<(), DataError> {
    if !locks.is_empty() {
        for (&(house, good), &drawn) in account_drawn {
            if drawn > 0
                && supply_view.buildings[house]
                    .stock
                    .get(good)
                    .copied()
                    .is_none_or(|avail| drawn > avail)
            {
                return Err(missing_data("trade.take".into(), "invalid estate locks"));
            }
        }
    }
    Ok(())
}

fn communal_draw_invalidates_locks(
    locks: &crate::contracts::PlaceEstateLocks,
    building: &crate::BuildingState,
    supply_building: &crate::BuildingState,
    good: usize,
    total_house_draw: u64,
) -> bool {
    !locks.is_empty()
        && building.storehouse_accounts.is_some()
        && supply_building
            .stock
            .get(good)
            .copied()
            .is_none_or(|avail| total_house_draw > avail)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Checks personal/account deductions against the locked supply view and recomputes food spares."
)]
fn preview_food_after(
    rules: &Rules,
    supply_view: &PlaceState,
    pop: usize,
    goods: &[u64],
    foods: &[bool],
    own: &[HomeParts],
    got: &[u64],
    homes: &PlaceFood,
    taste: Option<&crate::TasteSnapshot<'_>>,
    all_caloric: bool,
) -> Result<Option<Vec<Vec<u64>>>, DataError> {
    let food_wanted = (0..goods.len()).any(|good| foods[good] && goods[good] > got[good]);
    // Outbound previews (`all_caloric == true`) mirror `trade::take`, where any withdrawn
    // positive-kcal good (including dual-purpose caloric/fuel goods) changes household food
    // holdings. Vehicle previews (`all_caloric == false`) preserve their prior `foods[good]` policy.
    let is_deducted = |good: usize| {
        if all_caloric {
            rules.goods[good].kcal > 0
        } else {
            foods[good]
        }
    };
    let caloric_drawn = (0..goods.len()).any(|good| is_deducted(good) && got[good] > 0);
    if !(food_wanted && caloric_drawn) {
        return Ok(None);
    }
    let short = || missing_data("home.goods".into(), "the home holds too little");
    let mut deductions = vec![HomeParts::default(); goods.len()];
    for good in (0..goods.len()).filter(|&good| is_deducted(good) && got[good] > 0) {
        let parts = &own[good];
        if supply_view.pops[pop]
            .stock
            .get(good)
            .copied()
            .is_none_or(|held| held < parts.store)
        {
            return Err(short());
        }
        for &(house, units) in &parts.accounts {
            let building = supply_view.buildings.get(house).ok_or_else(short)?;
            let held = building
                .storehouse_accounts
                .as_ref()
                .and_then(|accounts| accounts.pops.get(pop)?.get(good).copied())
                .ok_or_else(short)?;
            let lies = *building.stock.get(good).ok_or_else(short)?;
            if held.min(lies) < units {
                return Err(short());
            }
        }
        deductions[good].clone_from(parts);
    }
    Ok(Some(homes.spare_after_deductions(
        rules,
        supply_view,
        pop,
        taste,
        &deductions,
    )?))
}

/// What [`take`] gives a new job of these needs, and the ages of its goods, on a copy of the place. The previews use it where a job wants
/// grain that must be milled, which depends on what the other goods leave the home (CK-894).
#[expect(
    clippy::too_many_arguments,
    reason = "It takes what the two previews take."
)]
pub(crate) fn try_take(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
    pop: usize,
    goods: &[u64],
    animals: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    for_vehicle: bool,
    homes: &PlaceFood,
    taste: Option<&crate::TasteSnapshot<'_>>,
) -> Result<(Taken, crate::spoilage::Ages), DataError> {
    let mut place = place.clone();
    let mut ages = crate::spoilage::Ages::default();
    let taken = take(
        rules,
        &mut place,
        prices,
        pop,
        goods,
        animals,
        locks,
        &vec![0; goods.len()],
        &mut ages,
        for_vehicle,
        &mut homes.store(taste),
    )?;
    Ok((taken, ages))
}

/// Read-only preview of the spoilage ages [`take`] with `for_vehicle == false`, zero animals, and
/// zero `job_stock` would gather for `pop`, reusing precomputed per-place `sells`, `ownership`,
/// `homes`, and `supply_view` without cloning `PlaceState`.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Reuses precomputed per-place sells, resolved ownership and food lots while preserving take spoilage parity."
)]
pub(crate) fn preview_take_ages(
    rules: &Rules,
    place: &PlaceState,
    supply_view: &PlaceState,
    prices: &[u64],
    pop: usize,
    goods: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    sells: &[Vec<u128>],
    ownership: &[Vec<u64>],
    status_herd_plan_ok: bool,
    building_herd_checks: &[Option<DataError>],
    homes: &PlaceFood,
    taste: Option<&crate::TasteSnapshot<'_>>,
) -> Result<crate::spoilage::Ages, DataError> {
    if wants_grain(rules, goods) {
        let animals = vec![0; rules.herd_species.len()];
        let tried = try_take(
            rules, place, prices, pop, goods, &animals, locks, false, homes, taste,
        );
        return tried.map(|(_, ages)| ages);
    }
    let foods = foods(rules);
    let (own, mut got, mut job_age, account_drawn) = preview_home_parts(place, locks, pop, goods)?;
    // Mirror `trade::take`'s post-withdrawal `locks.supply_view` check before checking remaining
    // building needs: every account withdrawal reduces physical storehouse stock, which must still
    // cover all locked accounts and communal holds at that storehouse.
    validate_post_account_locks(locks, supply_view, &account_drawn)?;
    let any_goods_wanted = goods.iter().zip(&got).any(|(&lack, &g)| lack > g);
    let any_food_wanted =
        any_goods_wanted && (0..goods.len()).any(|good| foods[good] && goods[good] > got[good]);
    let after = if any_goods_wanted {
        preview_food_after(
            rules,
            supply_view,
            pop,
            goods,
            &foods,
            &own,
            &got,
            homes,
            taste,
            true,
        )?
    } else {
        None
    };
    let food = |building: usize, good: usize| {
        foods[good].then(|| match &after {
            Some(rows) => rows[building][good],
            None => homes.spare(building, pop, good),
        })
    };
    let kept = if any_goods_wanted {
        kept_from_job(
            rules,
            place,
            supply_view,
            prices,
            pop,
            |good| goods[good] > got[good],
            sells,
            ownership,
            food,
        )?
    } else {
        BTreeMap::new()
    };
    let mut locks_invalidated = false;
    for b in 0..place.buildings.len() {
        let weights = &ownership[b];
        let owns = weights.get(pop).is_some_and(|owners| *owners > 0);
        let has_food = any_food_wanted
            && (0..goods.len()).any(|good| foods[good] && food(b, good).is_some_and(|u| u > 0));
        if !owns && !has_food {
            continue;
        }
        if !status_herd_plan_ok {
            return Err(missing_data(
                "trade.take".into(),
                "invalid status herd plan",
            ));
        }
        if locks_invalidated {
            return Err(missing_data("trade.take".into(), "invalid estate locks"));
        }
        if let Some(error) = &building_herd_checks[b] {
            return Err(error.clone());
        }
        if !any_goods_wanted {
            continue;
        }
        let building = &place.buildings[b];
        for (good, &lack) in goods.iter().enumerate() {
            let wanted = lack - got[good];
            if wanted == 0 {
                continue;
            }
            let part = match food(b, good) {
                Some(units) => u128::from(units),
                None if owns && sells[b][good] > 0 => {
                    parts_of(building, good, sells[b][good], weights)
                        .map_err(|problem| missing_data("trade.take".to_owned(), problem))?[pop]
                }
                None => 0,
            };
            let share = part - kept.get(&(b, good)).copied().unwrap_or(0);
            let moved = u64::try_from(share).unwrap_or(u64::MAX).min(wanted);
            if moved == 0 {
                continue;
            }
            let id = u32::try_from(good)
                .map_err(|_| missing_data("trade.take".into(), "good index overflow"))?;
            let reserved = locks
                .building_good_split(b, id)
                .ok_or_else(|| missing_data("trade.take".into(), "invalid building lock split"))?;
            let physical = building_draw_source(building, good)?;
            let source_age = if building.storehouse_accounts.is_some() {
                building.recipe_state.communal_spoilage.get(id)
            } else {
                building.recipe_state.stock_spoilage.get(id)
            };
            let (_, dest_after) = crate::spoilage::transfer_remainders(
                (physical, source_age),
                (got[good], job_age[good]),
                moved,
                1,
            )
            .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid building age"))?;
            let prev_account = account_drawn.get(&(b, good)).copied().unwrap_or(0);
            let made = building.monthly_make.get(&id).copied().unwrap_or(0);
            crate::daily_production::draw_unlocked(
                physical,
                made,
                reserved.old,
                reserved.made,
                moved,
                crate::daily_production::DrawSource::Ordinary,
            )
            .and_then(|_| {
                building
                    .stock
                    .get(good)?
                    .checked_sub(prev_account)?
                    .checked_sub(moved)
            })
            .ok_or_else(|| missing_data("trade.take".into(), "invalid building stock draw"))?;
            let total_house_draw = prev_account.saturating_add(moved);
            if communal_draw_invalidates_locks(
                locks,
                building,
                &supply_view.buildings[b],
                good,
                total_house_draw,
            ) {
                locks_invalidated = true;
            }
            job_age[good] = dest_after;
            got[good] += moved;
        }
    }
    let mut ages = crate::spoilage::Ages::default();
    for (good, &remainder) in job_age.iter().enumerate() {
        if remainder > 0 {
            let key = u32::try_from(good)
                .map_err(|_| missing_data("trade.spoilage".into(), "good index overflow"))?;
            ages.set(key, remainder);
        }
    }
    Ok(ages)
}

/// Read-only preview of what [`take`] with `for_vehicle == true` would draw for `pop`, reusing
/// precomputed per-place `sells`, `ownership`, `unlocked_herds`, and `harnessed` without cloning
/// `PlaceState` or invalidating `SupplyCache`.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Reuses precomputed per-place sells, resolved ownership, unlocked herds and harness counts while preserving baseline take validation."
)]
pub(crate) fn preview_take_for_vehicle(
    rules: &Rules,
    place: &PlaceState,
    supply_view: &PlaceState,
    prices: &[u64],
    pop: usize,
    goods: &[u64],
    animals: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    sells: &[Vec<u128>],
    ownership: &[Vec<u64>],
    unlocked_herds: &[Vec<u64>],
    harnessed: &[Vec<u64>],
    homes: &PlaceFood,
    taste: Option<&crate::TasteSnapshot<'_>>,
) -> Result<(Vec<u64>, Vec<u64>), DataError> {
    if wants_grain(rules, goods) {
        let tried = try_take(
            rules, place, prices, pop, goods, animals, locks, true, homes, taste,
        );
        return tried.map(|(taken, _)| {
            let animals = taken.animals();
            (taken.goods, animals)
        });
    }
    let foods = foods(rules);
    let mut head = vec![0_u64; animals.len()];
    let mut fleece = BTreeMap::<usize, u64>::new();
    let (own, mut got, mut job_age, account_drawn) = preview_home_parts(place, locks, pop, goods)?;
    validate_post_account_locks(locks, supply_view, &account_drawn)?;
    // The barn keeps what the home counts on after the job has had the home's own food, as when a load is taken (CK-810).
    let after = preview_food_after(
        rules,
        supply_view,
        pop,
        goods,
        &foods,
        &own,
        &got,
        homes,
        taste,
        false,
    )?;
    let food = |building: usize, good: usize| {
        foods[good].then(|| match &after {
            Some(rows) => rows[building][good],
            None => homes.spare(building, pop, good),
        })
    };
    let any_goods_wanted = goods.iter().zip(&got).any(|(&lack, &g)| lack > g);
    let any_food_wanted =
        any_goods_wanted && (0..goods.len()).any(|good| foods[good] && goods[good] > got[good]);
    let kept = if any_goods_wanted {
        kept_from_job(
            rules,
            place,
            supply_view,
            prices,
            pop,
            |good| goods[good] > got[good],
            sells,
            ownership,
            food,
        )?
    } else {
        BTreeMap::new()
    };
    let any_animals_wanted = animals.iter().any(|&lack| lack > 0);
    let mut local_harnessed: Option<Vec<Vec<u64>>> = None;
    let mut locks_invalidated = false;
    for b in 0..place.buildings.len() {
        let weights = &ownership[b];
        let owns = weights.get(pop).is_some_and(|owners| *owners > 0);
        let has_food = any_food_wanted
            && (0..goods.len()).any(|good| foods[good] && food(b, good).is_some_and(|u| u > 0));
        if (owns || has_food) && locks_invalidated {
            return Err(missing_data("trade.take".into(), "invalid estate locks"));
        }
        let building = &place.buildings[b];
        if any_goods_wanted {
            for (good, &lack) in goods.iter().enumerate() {
                let wanted = lack - got[good];
                if wanted == 0 {
                    continue;
                }
                let part = match food(b, good) {
                    Some(units) => u128::from(units),
                    None if owns && sells[b][good] > 0 => {
                        parts_of(building, good, sells[b][good], weights)
                            .map_err(|problem| missing_data("trade.take".to_owned(), problem))?[pop]
                    }
                    None => 0,
                };
                let share = part - kept.get(&(b, good)).copied().unwrap_or(0);
                let moved = u64::try_from(share).unwrap_or(u64::MAX).min(wanted);
                if moved == 0 {
                    continue;
                }
                let id = u32::try_from(good)
                    .map_err(|_| missing_data("trade.take".into(), "good index overflow"))?;
                let reserved = locks.building_good_split(b, id).ok_or_else(|| {
                    missing_data("trade.take".into(), "invalid building lock split")
                })?;
                let physical = building_draw_source(building, good)?;
                let source_age = if building.storehouse_accounts.is_some() {
                    building.recipe_state.communal_spoilage.get(id)
                } else {
                    building.recipe_state.stock_spoilage.get(id)
                };
                let (_, dest_after) = crate::spoilage::transfer_remainders(
                    (physical, source_age),
                    (got[good], job_age[good]),
                    moved,
                    1,
                )
                .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid building age"))?;
                let prev_account = account_drawn.get(&(b, good)).copied().unwrap_or(0);
                let made = building.monthly_make.get(&id).copied().unwrap_or(0);
                crate::daily_production::draw_unlocked(
                    physical,
                    made,
                    reserved.old,
                    reserved.made,
                    moved,
                    crate::daily_production::DrawSource::Ordinary,
                )
                .and_then(|_| {
                    building
                        .stock
                        .get(good)?
                        .checked_sub(prev_account)?
                        .checked_sub(moved)
                })
                .ok_or_else(|| missing_data("trade.take".into(), "invalid building stock draw"))?;
                let total_house_draw = prev_account.saturating_add(moved);
                if communal_draw_invalidates_locks(
                    locks,
                    building,
                    &supply_view.buildings[b],
                    good,
                    total_house_draw,
                ) {
                    locks_invalidated = true;
                }
                job_age[good] = dest_after;
                got[good] += moved;
            }
        }
        if owns && any_animals_wanted {
            for (species, &lack) in animals.iter().enumerate() {
                let wanted = lack - head[species];
                if wanted == 0 {
                    continue;
                }
                let unlocked = unlocked_herds[b].get(species).copied().unwrap_or(0);
                if unlocked == 0 {
                    continue;
                }
                let h_slice = local_harnessed
                    .as_deref()
                    .map_or(&harnessed[species], |h| &h[species]);
                let share = own_heads(unlocked, weights, h_slice, pop)
                    .map_err(|problem| missing_data("trade.take".to_owned(), problem))?;
                let moved = u64::try_from(share).unwrap_or(u64::MAX).min(wanted);
                if moved == 0 {
                    continue;
                }
                let name = &rules.herd_species[species].animal;
                if let Some(&total) = building.recipe_state.fleece.get(name) {
                    let carried = crate::herd::fleece_share(total, building.herds[species], moved)?;
                    let entry = fleece.entry(species).or_default();
                    *entry = entry
                        .checked_add(carried)
                        .ok_or_else(|| missing_data("trade.fleece".into(), "fleece overflow"))?;
                }
                head[species] += moved;
                let h = local_harnessed.get_or_insert_with(|| harnessed.to_vec());
                h[species][pop] = h[species][pop].saturating_add(moved);
            }
        }
    }
    Ok((got, head))
}

/// Makes a job take, from its trader, what it lacks and the trader holds.
pub(crate) fn fill_job_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    index: usize,
    locks: &crate::contracts::PlaceEstateLocks,
    store: &mut FoodStore<'_>,
) -> Result<(), DataError> {
    let job = &place.trade.jobs[index];
    let pop = job.pop as usize;
    let goods: Vec<u64> = (0..rules.goods.len()).map(|good| job.lack(good)).collect();
    let animals: Vec<u64> = (0..rules.herd_species.len())
        .map(|species| job.animal_lack(species))
        .collect();
    if goods.iter().chain(&animals).all(|lack| *lack == 0) {
        return Ok(());
    }
    let number = job.number;
    let for_vehicle = job.for_harness();
    let job_stock = job.stock.clone();
    let mut job_age = place
        .trade
        .job_spoilage
        .get(&number)
        .cloned()
        .unwrap_or_default();
    let taken = take(
        rules,
        place,
        prices,
        pop,
        &goods,
        &animals,
        locks,
        &job_stock,
        &mut job_age,
        for_vehicle,
        store,
    )?;
    for (building, good, units) in taken.drawn {
        let building = &mut place.buildings[building];
        crate::workshop_earnings::income(rules, building, good, units, prices[good])?;
    }
    if job_age.is_empty() {
        place.trade.job_spoilage.remove(&number);
    } else {
        place.trade.job_spoilage.insert(number, job_age);
    }
    let job = &mut place.trade.jobs[index];
    for (stock, more) in job.stock.iter_mut().zip(taken.goods) {
        *stock += more;
    }
    let starved = taken
        .herds
        .into_iter()
        .enumerate()
        .map(|(species, arriving)| job.herd(rules, species).put(arriving))
        .collect::<Result<Vec<_>, _>>()?;
    for (species, dead) in starved.into_iter().enumerate() {
        crate::herd_condition::record_starved(rules, place, Some(pop), species, dead)?;
    }
    Ok(())
}

/// Each waiting job takes again what its trader has come to hold of what it lacks, the jobs of a trader oldest first (r5 3.4). Run
/// each noon before the exchange, at the prices the exchange begins with.
#[cfg(test)]
pub(crate) fn take_waiting(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
) -> Result<(), DataError> {
    let locks = crate::contracts::PlaceEstateLocks::default();
    let mut store = FoodStore::plain(rules, place, &locks, prices)?;
    take_waiting_with_locks(rules, place, prices, &locks, &mut store)
}

/// The same with the noon's locks, all jobs from the one `store` of food lots.
pub(crate) fn take_waiting_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    store: &mut FoodStore<'_>,
) -> Result<(), DataError> {
    for index in 0..place.trade.jobs.len() {
        if place.trade.jobs[index].waiting() {
            fill_job_with_locks(rules, place, prices, index, locks, store)?;
        }
    }
    Ok(())
}

pub(crate) fn good_index(rules: &Rules, id: &str) -> Result<usize, DataError> {
    rules
        .goods
        .iter()
        .position(|good| good.id == id)
        .ok_or_else(|| missing_data(format!("goods.{id}"), "good is missing"))
}

/// The good a category need is filled from: the qualifying good that costs least at the place's prices for the amount needed, equal
/// costs in the goods' order (r5 3.2). Returns it with the whole units needed.
fn fill_category(
    rules: &Rules,
    place: &PlaceState,
    category: &str,
    amount: u64,
) -> Result<(usize, u64), DataError> {
    let mut best: Option<(u128, usize, u128)> = None;
    for (index, good) in rules.goods.iter().enumerate() {
        let Some(units) = good.units_for_category(category, amount) else {
            continue;
        };
        let cost = units.saturating_mul(u128::from(place.prices_milli[index]));
        if best.is_none_or(|(least, _, _)| cost < least) {
            best = Some((cost, index, units));
        }
    }
    let (_, index, units) = best.ok_or_else(|| {
        missing_data(
            format!("categories.{category}"),
            "no good supplies the category",
        )
    })?;
    let units = u64::try_from(units)
        .map_err(|_| missing_data(format!("categories.{category}"), "units exceed u64"))?;
    Ok((index, units))
}

impl EconomyState {
    /// Orders a build: a job of the pop `pop` of the place `place` to build a vehicle of kind `vehicle` (the rules' vehicle id), made at
    /// game hour `now`. The order is given (by a test, and by part D's choosing); the job takes at once whatever its trader holds of
    /// what it needs (r5 3.4). Returns the job's number.
    ///
    /// # Errors
    /// An unknown place, pop or vehicle, or a pop whose culture may not build the vehicle (the currach is for Irish pops, r47),
    /// leaving the state unchanged.
    pub fn order_build(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        vehicle: &str,
        now: u64,
    ) -> Result<u64, DataError> {
        self.order_build_of(rules, place, pop, vehicle, (None, now), None)
    }

    /// Orders a build of exactly these `parts`, which a trader's look has worked out (CK-731); with none it is left to the order what
    /// each category is filled with. The home keeps the food that its orders for the sun of `latitude_e4` count on.
    pub(crate) fn order_build_of(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        vehicle: &str,
        (parts, now): (Option<&VehicleParts>, u64),
        latitude_e4: Option<i32>,
    ) -> Result<u64, DataError> {
        let entry = || format!("trade.order_build.{vehicle}");
        let kind = rules
            .vehicles
            .iter()
            .position(|kind| kind.id == vehicle)
            .ok_or_else(|| missing_data(entry(), "vehicle kind is missing"))?;
        if now > last_hour() {
            return Err(missing_data(entry(), "the hour is outside the calendar"));
        }
        let number = self
            .trade
            .jobs
            .checked_add(1)
            .ok_or_else(|| missing_data(entry(), "job numbers are used up"))?;
        let state = self
            .places
            .get(place)
            .ok_or_else(|| missing_data(entry(), "place is outside the economy"))?;
        let culture = state
            .pops
            .get(pop)
            .ok_or_else(|| missing_data(entry(), "pop is outside the place"))?
            .culture
            .clone();
        let definition = &rules.vehicles[kind];
        if !definition.cultures.is_empty() && !definition.cultures.contains(&culture) {
            return Err(missing_data(entry(), "the pop's culture may not build it"));
        }
        let mut chosen: super::BuildParts = vec![Vec::new(); definition.inputs.len()];
        match parts {
            Some(parts) => {
                for (line, part) in &parts.goods {
                    chosen[*line].push((convert(part.index), part.units));
                }
            }
            None => {
                for (line, input) in chosen.iter_mut().zip(&definition.inputs) {
                    let (good, units) = match (&input.category, &input.good) {
                        (Some(category), _) => fill_category(rules, state, category, input.amount)?,
                        (None, Some(good)) => (good_index(rules, good)?, input.amount),
                        (None, None) => {
                            return Err(missing_data(entry(), "an input names nothing"));
                        }
                    };
                    line.push((convert(good), units));
                }
            }
        }
        let need_goods = super::units_of(rules, &chosen)
            .ok_or_else(|| missing_data(entry(), "need overflow"))?;
        let need_animals = definition.team(rules);
        let job = Job {
            number,
            pop: convert(pop),
            kind: JobKind::Build {
                vehicle: convert(kind),
                trip: None,
                parts: chosen,
            },
            made: now,
            need_goods,
            need_animals,
            stock: vec![0; rules.goods.len()],
            animals: vec![0; rules.herd_species.len()],
            fleece: BTreeMap::default(),
            conditions: crate::herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        };
        self.place_order(rules, place, job, latitude_e4)?;
        Ok(number)
    }

    /// Adds a new job, which takes at once what its trader holds of what it needs. Its number is the last one issued from then on.
    ///
    /// # Errors
    /// A place whose stores or herds do not match the rules, leaving the state unchanged.
    pub(super) fn place_order(
        &mut self,
        rules: &Rules,
        place: usize,
        job: Job,
        latitude_e4: Option<i32>,
    ) -> Result<(), DataError> {
        let state = &mut self.places[place];
        let locks = crate::contracts::PlaceEstateLocks::snapshot(state, &self.contracts)
            .ok_or_else(|| missing_data("trade.order".into(), "invalid estate locks"))?;
        // The goods leave their stores, and what that earns a workshop is recorded, or the order changes nothing.
        let mut staged = state.clone();
        let number = job.number;
        staged.trade.jobs.push(job);
        let index = staged.trade.jobs.len() - 1;
        let prices = &state.prices_milli;
        let cultures = &self.culture_goods;
        let mut store = FoodStore::now(rules, state, &locks, prices, cultures, latitude_e4)?;
        fill_job_with_locks(rules, &mut staged, prices, index, &locks, &mut store)?;
        self.supper.interval_flow(
            &staged.id,
            "new job goods collected",
            &staged.trade.jobs[index].stock,
            false,
        )?;
        *state = staged;
        self.trade.jobs = number;
        Ok(())
    }
}
