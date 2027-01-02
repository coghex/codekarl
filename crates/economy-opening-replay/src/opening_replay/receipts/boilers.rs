//! What the salt boilers of a place get of a camp's lot after the homes (CK-836).

use super::{Receipts, add, add_stock, error, stacks};
use crate::{
    DataError, Date, PlaceState, ReceiptCaps, Rules,
    fuel::{Origin, fuel_holding},
    opening_replay::salt_containers::{Lying, SaltContainers},
};

impl Receipts {
    /// What a building holds of a good with today's receipts, above what it orders without its pans. The wood for the pans' fires is counted
    /// by itself.
    pub(super) fn lying_for_boilers(
        &self,
        rules: &Rules,
        place: &PlaceState,
        index: usize,
        good: usize,
    ) -> Result<Lying, DataError> {
        let caps = self.caps.at(index);
        let ordinary = caps.target(rules, &place.buildings[index], good)?;
        let held = self.projected_stock(rules, place, index)?.stock[good];
        let firewood = self.firewood(index, good)?;
        Ok(Lying {
            spare: held.saturating_sub(firewood).saturating_sub(ordinary),
            firewood,
        })
    }

    /// What each building has room for of what it is offered.
    pub(super) fn rooms_of(
        &self,
        rules: &Rules,
        place: &PlaceState,
        good: usize,
        offers: Vec<(usize, u64)>,
    ) -> Result<Vec<(usize, u64)>, DataError> {
        let mut rooms = Vec::new();
        for (index, offer) in offers {
            let (building, caps) = (&place.buildings[index], self.caps.at(index));
            let stock = self.projected_stock(rules, place, index)?;
            let room = stock.building_accepts(rules, building, good, offer, &caps)?;
            if room > 0 {
                rooms.push((index, room));
            }
        }
        Ok(rooms)
    }

    /// Share a lot among buildings, each up to its room. Returns what each got, and the rest.
    pub(super) fn send_to(
        &mut self,
        good: usize,
        units: u64,
        rooms: Vec<(usize, u64)>,
    ) -> Result<(Vec<(usize, u64)>, u64), DataError> {
        let mut got = rooms
            .iter()
            .map(|&(index, _)| (index, self.building_other[index][good]))
            .collect::<Vec<_>>();
        let left = self.share_out(good, rooms, units)?;
        for (index, units) in &mut got {
            *units = self.building_other[*index][good] - *units;
        }
        Ok((got, left))
    }

    /// Send the boilers wood for the fires of the rest of their season out of what all the homes' rounds leave of a lot, and return the rest
    /// (CK-836). First the camp's stack keeps what an owner of the camp who is still short could draw from it.
    pub(super) fn fire_boilers(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        day: Date,
        (good, units): (usize, u64),
        boilers: &mut SaltContainers,
    ) -> Result<u64, DataError> {
        if units == 0 {
            return Ok(0);
        }
        let offers = boilers.fires(day, |index| {
            self.lying_for_boilers(rules, place, index, good)
        })?;
        let rooms = self.rooms_of(rules, place, good, offers)?;
        if rooms.is_empty() {
            return Ok(units);
        }
        let kept = self.kept_for_owners(rules, place, source, (good, units))?;
        let (got, left) = self.send_to(good, units - kept, rooms)?;
        if left == units - kept {
            return Ok(units);
        }
        for (index, units) in got {
            self.coming.put(index, units)?;
            boilers.fired(index, units)?;
        }
        add(&mut self.stacked[source][good], kept)?;
        Ok(left)
    }

    /// How much of a lot must stay on the stack of its camp so that each of the camp's owners could draw there what their home still lacks
    /// after all the rounds: the most that one of them needs by their share, and no more than would be stacked without the boilers.
    fn kept_for_owners(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        (good, units): (usize, u64),
    ) -> Result<u64, DataError> {
        let overflow = || error("an owner's need of fuel overflows");
        let Some(homes) = &self.homes else {
            return Ok(0);
        };
        if !stacks(rules, place, source, good) {
            return Ok(0);
        }
        let shares = &homes.owners[source];
        let all = shares.iter().copied().map(u128::from).sum::<u128>();
        let heat = rules.goods[good].category_supplied("fuel", 1);
        let day = homes.of_lot(place, Origin::Raw);
        let needs =
            crate::fuel::last_round_of(&day, rules, &place.buildings[source], good, &place.pops)?;
        let mut most = 0;
        for (index, (&share, need)) in shares.iter().zip(needs).enumerate() {
            if share == 0 {
                continue;
            }
            let mut stock = place.pops[index].stock.clone();
            add_stock(&mut stock, &self.pop_other[index])?;
            let lacks = need.saturating_sub(fuel_holding(rules, &stock, 0)?);
            let lacks = lacks.checked_mul(all).ok_or_else(overflow)?;
            most = most.max(lacks.div_ceil(heat.checked_mul(share.into()).ok_or_else(overflow)?));
        }
        if most == 0 {
            return Ok(0);
        }
        let stacked = self
            .clone()
            .share_surplus(rules, place, source, (good, units))?;
        Ok(u64::try_from(most).map_or(stacked, |most| most.min(stacked)))
    }
}
