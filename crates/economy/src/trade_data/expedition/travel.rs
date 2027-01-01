//! One hour of one expedition's travel, with the tide and the wear.

use super::{
    Expedition, ExpeditionVehicle, Hours, Leg, Mode, Phase, advance, assign_after_losses,
    assign_market_load, pace_of, whole,
};
use crate::{DataError, Rules, missing_data, trade_data::good_index};

/// Whether the tide leaves a gated leg open in the hour `now` (CK-493): the rules' tide at the place the leg names, and open when the
/// rules hold no tide, which only a rules file without the travel rules beside it does.
#[must_use]
pub fn gate_open(rules: &Rules, leg: &Leg, now: u64) -> bool {
    match (&rules.tide, leg.tide) {
        (Some(tide), Some([latitude, longitude])) => {
            tide.is_open(&tide.place(latitude, longitude), now)
        }
        _ => true,
    }
}

/// One hour of one expedition's travel. Returns whether it has come home.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[expect(
    clippy::too_many_lines,
    reason = "The hour's travel, with the wear settled and the pace reckoned at each transfer, is one all-or-nothing move of the expedition."
)]
pub fn step(rules: &Rules, expedition: &mut Expedition, now: u64) -> Result<bool, DataError> {
    if expedition.phase == Phase::Waiting {
        return Ok(false);
    }
    let people = expedition.people();
    let outbound = expedition.phase == Phase::Outbound;
    let started = expedition
        .way()
        .get(expedition.leg as usize)
        .map(|leg| leg.mode);
    let mut failed = false;
    // The hours spent on land and on water since the wear was last settled: what each vehicle that moves in a mode wears by (T23). The
    // wear of a leg is settled before the next leg's pace is reckoned, so that pace is of the supplies actually left.
    let moved = std::cell::RefCell::new((whole(0), whole(0)));
    let mut wear_failed: Option<DataError> = None;
    let (arrived, leg) = {
        let Expedition {
            plan,
            leg,
            done,
            pace_pm,
            limiter,
            reckoned,
            reckoned_cargo,
            reckoned_mode,
            vehicles,
            cargo,
            homeward_load,
            market_packed_cargo,
            market_appended,
            market_departure_bought,
            market_departure_supplies,
            supplies,
            loaded,
            gone,
            ..
        } = &mut *expedition;
        let legs = if outbound { &plan.out } else { &plan.back };
        let mut current = started;
        let mut index = *leg as usize;
        let arrived = advance(
            legs,
            &mut index,
            done,
            whole(1),
            |next| {
                let pending = moved.take();
                if pending != (whole(0), whole(0))
                    && let Err(error) = wear(rules, vehicles, supplies, &pending)
                {
                    wear_failed.get_or_insert(error);
                }
                let mode = legs[next].mode;
                if current != Some(mode) {
                    // The vehicles that move change at a transfer (T15): the pace is reckoned again with what is aboard.
                    current = Some(mode);
                    let packed_cargo = if outbound {
                        &plan.cargo
                    } else {
                        &*homeward_load
                    };
                    let assignment = if outbound {
                        assign_after_losses(
                            rules,
                            vehicles,
                            people,
                            packed_cargo,
                            cargo,
                            loaded,
                            supplies,
                            mode,
                        )
                    } else {
                        assign_market_load(
                            rules,
                            vehicles,
                            people,
                            market_packed_cargo,
                            market_appended,
                            cargo,
                            loaded,
                            supplies,
                            Some((&*market_departure_bought, &*market_departure_supplies)),
                            mode,
                        )
                    };
                    match assignment {
                        Some(assigned) => {
                            let (pace, set_by) = pace_of(
                                rules,
                                vehicles,
                                &assigned,
                                mode,
                                *gone,
                                vehicles.is_empty(),
                            );
                            *pace_pm = pace;
                            *limiter = set_by;
                            reckoned.clone_from(supplies);
                            reckoned_cargo.clone_from(cargo);
                            *reckoned_mode = mode;
                        }
                        None => failed = true,
                    }
                }
                *pace_pm
            },
            |at, hours| match legs[at].mode {
                Mode::Land => moved.borrow_mut().0 += hours,
                Mode::Water => moved.borrow_mut().1 += hours,
            },
            |gated| gate_open(rules, gated, now),
        );
        (arrived, index)
    };
    if failed {
        return Err(missing_data(
            format!("expeditions.{}", expedition.number),
            "a leg cannot be made with what the expedition holds",
        ));
    }
    if let Some(error) = wear_failed {
        return Err(error);
    }
    expedition.leg = u32::try_from(leg).unwrap_or(u32::MAX);
    wear(
        rules,
        &mut expedition.vehicles,
        &mut expedition.supplies,
        &moved.take(),
    )?;
    if !arrived {
        return Ok(false);
    }
    if outbound {
        expedition.phase = Phase::Waiting;
        expedition.arrived = Some(now);
        expedition.leg = u32::try_from(expedition.plan.out.len()).unwrap_or(u32::MAX);
        expedition.done = whole(0);
        return Ok(false);
    }
    Ok(true)
}

/// Wears the vehicles by the time they moved this tick: each uses up the units its kind's rules give for its wear, from the supplies as far
/// as there are any, for every stretch of hours its kind has (T23). A vehicle moves for the hours spent on legs of a mode it has a pace or a way in, so the
/// tick that crosses a transfer wears each for its own part of the hour, and the hours short of a unit are kept exactly.
fn wear(
    rules: &Rules,
    vehicles: &mut [ExpeditionVehicle],
    supplies: &mut [u64],
    moved: &(Hours, Hours),
) -> Result<(), DataError> {
    for vehicle in vehicles {
        let kind = rules.vehicles.get(vehicle.kind as usize).ok_or_else(|| {
            missing_data(
                "expeditions.vehicles".to_owned(),
                "a vehicle kind is missing",
            )
        })?;
        if kind.land_pace_pm.is_some() {
            vehicle.worn_hours += &moved.0;
        }
        if kind.water.is_some() {
            vehicle.worn_hours += &moved.1;
        }
        let unit = whole(kind.wear_hours(rules));
        while vehicle.worn_hours >= unit {
            vehicle.worn_hours -= &unit;
            let good = good_index(rules, &kind.wear.good)?;
            if let Some(supply) = supplies.get_mut(good) {
                *supply = supply.saturating_sub(kind.wear.units);
            }
        }
    }
    Ok(())
}
