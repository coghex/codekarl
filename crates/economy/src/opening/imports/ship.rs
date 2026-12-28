//! One ask and its shipment (design §8.3): the recipient's room, the seeded share, each maker's score, the exact shipment, the
//! winner and the landing.

use super::{Home, Run, error};
use crate::choose::Ways;
use crate::expedition::Hours;
use crate::food_energy::is_table_salt;
use crate::opening::{amount_of, clipped_hours, draw, opening_amount};
use crate::{DataError, EconomyState, spoilage};

/// Who is asking.
#[derive(Clone, Copy, Debug)]
pub(super) enum Who {
    Pop(usize),
    Building(usize),
}

/// One recipient's ask for one good.
pub(super) struct Ask {
    pub(super) who: Who,
    /// The recipient's travel limit in hours.
    pub(super) limit: u64,
    pub(super) good: usize,
    /// The target the amount is reckoned from.
    pub(super) target: u128,
    /// The units still wanted.
    pub(super) deficit: u64,
}

/// Where a shipment may be put: a pop's own store and its storehouse account, or a building.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) personal: u64,
    pub(super) account: u64,
}

/// The best maker's shipment so far.
pub(super) struct Candidate {
    pub(super) place: usize,
    pub(super) sent: u64,
    pub(super) arrived: u64,
    pub(super) age: u128,
    pub(super) hours: Hours,
    pub(super) left: u64,
}

/// The place's storehouse, if it has one.
fn storehouse(place: &crate::PlaceState) -> Option<usize> {
    place
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some())
}

fn storehouse_room(
    rules: &crate::Rules,
    building: &crate::BuildingState,
    good: usize,
    offered: u64,
    communal: bool,
) -> Result<u64, DataError> {
    let group = crate::storehouse_group(&rules.goods[good].id);
    let capacity = if let Some(group) = group {
        36_000_000_u128
            .checked_mul(u128::from(crate::storehouse_group_levels(building, group)?))
            .ok_or_else(|| error("storehouse capacity overflow"))?
    } else if communal && crate::building_target_cap(rules, building, good)? > 0 {
        u128::MAX
    } else {
        return Ok(0);
    };
    crate::room_by_cap_and_volume(
        rules,
        &building.stock,
        good,
        crate::storehouse_good_cap(rules, building, good)?,
        capacity,
        group,
        offered,
    )
}

/// The exact room of the recipient for up to `ask.deficit` units.
pub(super) fn room(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    ask: &Ask,
) -> Result<Room, DataError> {
    let good = ask.good;
    match ask.who {
        Who::Pop(index) => {
            let pop = &place.pops[index];
            let people = pop
                .workers
                .checked_add(pop.dependents)
                .ok_or_else(|| error("population overflow"))?;
            let personal = crate::pop_store_accepts(rules, people, &pop.stock, good, ask.deficit)?;
            let account = match storehouse(place) {
                Some(found) => storehouse_room(
                    rules,
                    &place.buildings[found],
                    good,
                    ask.deficit - personal,
                    false,
                )?,
                None => 0,
            };
            Ok(Room { personal, account })
        }
        Who::Building(index) => {
            // The room of a salt pan is not for what gives heat (CK-697).
            let building = &*crate::opening_replay::seen_by(rules, &place.buildings[index], good)?;
            let total = if building.storehouse_accounts.is_some() {
                storehouse_room(rules, building, good, ask.deficit, true)?
            } else {
                crate::room_by_cap_and_volume(
                    rules,
                    &building.stock,
                    good,
                    crate::building_good_cap(rules, building, good)?,
                    crate::receipt_capacity_ml(rules, building)?,
                    None,
                    ask.deficit,
                )?
            };
            Ok(Room {
                personal: total,
                account: 0,
            })
        }
    }
}

/// The units of the greatest arrival that fit, the fewest sent for that arrival: no assumption that more sent is more arriving
/// (`V(6) = 2 > V(7) = 1` at 400,000 ppm over 3 days).
pub(super) fn best_quantity(
    most: u64,
    room: u64,
    rate: u32,
    days: u64,
) -> Result<Option<(u64, u64, u128)>, DataError> {
    let bound = most.min(room);
    if bound == 0 {
        return Ok(None);
    }
    if rate == 0 || days == 0 {
        return Ok(Some((bound, bound, 0)));
    }
    let mut best: Option<(u64, u64, u128)> = None;
    for sent in 1..=most {
        let (arrived, age) = spoilage::forecast_survivors(sent, 0, rate, days)
            .ok_or_else(|| error("invalid spoilage forecast"))?;
        if arrived == 0 || arrived > room {
            continue;
        }
        if best.is_none_or(|(_, kept, _)| arrived > kept) {
            best = Some((sent, arrived, age));
            // No shipment arrives more than it sends or than the room, and the first of the most arriving is the fewest sent.
            if arrived == bound {
                break;
            }
        }
    }
    Ok(best)
}

/// Ask for the goods, ship them from the best maker and land them. Returns the units accepted.
#[expect(
    clippy::too_many_lines,
    reason = "One ask is one ordered sequence: room, share, score, choose and land."
)]
pub(super) fn ship(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    ask: &Ask,
) -> Result<u64, DataError> {
    let rules = run.rules;
    let good = ask.good;
    if ask.deficit == 0 {
        return Ok(0);
    }
    let space = room(rules, &state.places[home.place], ask)?;
    let total = space
        .personal
        .checked_add(space.account)
        .ok_or_else(|| error("room overflow"))?;
    if total == 0 {
        return Ok(0);
    }
    let opening = &rules.expedition.opening;
    let place_id = state.places[home.place].id.clone();
    let (slot, purpose) = match ask.who {
        Who::Pop(index) => (crate::trade::convert(index), "opening-share"),
        Who::Building(index) => (crate::trade::convert(index), "opening-building-share"),
    };
    let share = opening.share_pm[0]
        + draw(
            run.seed,
            &place_id,
            slot,
            purpose,
            &[rules.goods[good].id.as_str()],
            opening.share_pm[1] - opening.share_pm[0] + 1,
        );
    // A home's table salt is reckoned from its year, and not from the opening's days of it (CK-787).
    let whole_target = matches!(ask.who, Who::Pop(_)) && is_table_salt(&rules.goods[good]);
    let rate = rules.goods[good].spoil_ppm;
    let mut winner: Option<Candidate> = None;
    for other in 0..state.places.len() {
        let left = run.budget[other][good];
        if other == home.place || run.handoff.places[other].gross_produced[good] == 0 || left == 0 {
            continue;
        }
        if !home.clipped.contains_key(&other) {
            let found = clipped_hours(
                ways,
                &run.parties,
                &place_id,
                &state.places[other].id,
                home.farthest.as_ref(),
            )?;
            home.clipped.insert(other, found);
        }
        let Some(hours) = home.clipped[&other].clone() else {
            continue;
        };
        let amount = if whole_target {
            amount_of(opening, ask.target, share, &hours, ask.limit)
        } else {
            opening_amount(opening, ask.target, share, &hours, ask.limit)
        };
        let most = ask.deficit.min(left).min(amount);
        if most == 0 {
            continue;
        }
        let days = if hours == Hours::ZERO {
            0
        } else {
            u64::try_from((&hours / Hours::from(24_u64)).ceil().to_integer())
                .map_err(|_| error("transit days overflow"))?
        };
        let Some((sent, arrived, age)) = best_quantity(most, total, rate, days)? else {
            continue;
        };
        let better = winner.as_ref().is_none_or(|current| {
            (
                arrived,
                std::cmp::Reverse(&hours),
                left,
                std::cmp::Reverse(&state.places[other].id),
            ) > (
                current.arrived,
                std::cmp::Reverse(&current.hours),
                current.left,
                std::cmp::Reverse(&state.places[current.place].id),
            )
        });
        if better {
            winner = Some(Candidate {
                place: other,
                sent,
                arrived,
                age,
                hours,
                left,
            });
        }
    }
    let Some(found) = winner else {
        return Ok(0);
    };
    land(rules, state, home.place, ask, &space, &found)?;
    run.budget[found.place][good] -= found.sent;
    run.report.dispatched[good] += found.sent;
    // Every shipment's units sent are those accepted and those lost on the way (§10.1 item 2).
    let lost = found
        .sent
        .checked_sub(found.arrived)
        .ok_or_else(|| error("a shipment arrived with more than was sent"))?;
    run.report.lost[good] += lost;
    run.accepted[home.place][good] += found.arrived;
    match ask.who {
        Who::Pop(index) => {
            run.report.goods[good].0 += found.arrived;
            run.pop_receivers[good].insert((home.place, index));
        }
        Who::Building(index) => {
            run.report.building_goods[good].0 += found.arrived;
            run.building_receivers[good].insert((home.place, index));
        }
    }
    Ok(found.arrived)
}

/// Put the survivors in the recipient's stores and their age with them: a pop's own store first, then its storehouse account.
pub(super) fn land(
    rules: &crate::Rules,
    state: &mut EconomyState,
    place: usize,
    ask: &Ask,
    space: &Room,
    found: &Candidate,
) -> Result<(), DataError> {
    let good = ask.good;
    let key = u32::try_from(good).map_err(|_| error("good index overflow"))?;
    let arrived = found.arrived;
    let place = &mut state.places[place];
    match ask.who {
        Who::Pop(index) => {
            let personal = arrived.min(space.personal);
            let account = arrived - personal;
            let age_personal = spoilage::moved_remainder(arrived, found.age, personal)
                .ok_or_else(|| error("invalid age split"))?;
            let pop = &mut place.pops[index];
            if personal > 0 && crate::receive_pop(rules, pop, good, personal)? != 0 {
                return Err(error("a pop's store took less than its room"));
            }
            add_age(&mut pop.consumption.stock_spoilage, key, age_personal)?;
            if account > 0 {
                let found_house = storehouse(place).ok_or_else(|| error("no storehouse"))?;
                let house = &mut place.buildings[found_house];
                let slot = u32::try_from(index).map_err(|_| error("pop index overflow"))?;
                if crate::receive_storehouse(rules, house, Some(index), good, account)? != 0 {
                    return Err(error("a storehouse account took less than its room"));
                }
                let ages = house.recipe_state.account_spoilage.entry(slot).or_default();
                add_age(ages, key, found.age - age_personal)?;
                if ages.is_empty() {
                    house.recipe_state.account_spoilage.remove(&slot);
                }
                rebuild(rules, house)?;
            }
        }
        Who::Building(index) => {
            let building = &mut place.buildings[index];
            if crate::receive_building(rules, building, good, arrived)? != 0 {
                return Err(error("a building took less than its room"));
            }
            if building.storehouse_accounts.is_some() {
                add_age(&mut building.recipe_state.communal_spoilage, key, found.age)?;
                rebuild(rules, building)?;
            } else {
                add_age(&mut building.recipe_state.stock_spoilage, key, found.age)?;
            }
        }
    }
    Ok(())
}

fn add_age(ages: &mut spoilage::Ages, good: u32, added: u128) -> Result<(), DataError> {
    if added == 0 {
        return Ok(());
    }
    let total = ages
        .get(good)
        .checked_add(added)
        .ok_or_else(|| error("age overflow"))?;
    ages.set(good, total);
    Ok(())
}

/// A storehouse's physical stock is the sum of its accounts.
fn rebuild(rules: &crate::Rules, house: &mut crate::BuildingState) -> Result<(), DataError> {
    let accounts = house
        .storehouse_accounts
        .as_ref()
        .ok_or_else(|| error("no storehouse accounts"))?;
    house.stock = crate::storehouse_physical_stock_checked(rules, accounts)?;
    Ok(())
}
