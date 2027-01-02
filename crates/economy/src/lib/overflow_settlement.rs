//! Overflow settlement.

use super::{
    BuildingState, CounterBuckets, DataError, Landing, LiveSurplus, PlaceProductionLedger,
    PlaceState, PopState, Reach, Route, Rules, Surplus, add_counter_units, daily_production,
    food_credit,
    food_plan::AlmsDay,
    fuel::{Homes, SurplusDay, is_home_fuel},
    give_away, largest_remainder,
    last_person_assets::nobody_left,
    missing_data, place_surplus, receive_building, receive_pop, record_food_kcal, record_loss,
    record_shared_food_kcal, record_shared_food_payment, resolve_all_shares, route_past_account,
    route_pop_surplus_aged, spoilage, take_food_credit, workshop_earnings,
};

/// Give what a store has no room for to those who have a part in it, and account for it.
///
/// # Errors
/// Returns an error if a part or a total does not fit the place.
#[expect(
    clippy::too_many_arguments,
    reason = "The overflow route updates the source, receipts, counters and returned ledger atomically."
)]
pub fn settle_overflow(
    rules: &Rules,
    alms: &AlmsDay,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, u64)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    settle_overflow_tracked(
        rules,
        alms,
        pops,
        buildings,
        source_building,
        good_index,
        contributions,
        place_counters,
        ledger,
        false,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Production receipts are recorded during the same overflow routing."
)]
pub(super) fn settle_overflow_tracked(
    rules: &Rules,
    alms: &AlmsDay,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, u64)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    record_food: bool,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("food.receipt".into(), "unknown good"))?
        .kcal;
    let lots = contributions
        .iter()
        .map(|(pop, units)| {
            let total = units
                .checked_mul(kcal)
                .ok_or_else(|| missing_data("food.receipt".into(), "kcal overflow"))?;
            Ok((
                *pop,
                food_credit::CreditLot::new(*units, total)
                    .ok_or_else(|| missing_data("food.receipt".into(), "invalid credit lot"))?,
            ))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    settle_overflow_credited(
        rules,
        alms,
        pops,
        buildings,
        source_building,
        good_index,
        &lots,
        place_counters,
        ledger,
        record_food,
    )
}

/// Settle goods that did not fit where they were made or paid. Goods with an account pop are its pay and follow the owner's order
/// for that pop. Goods without one are a building's own output: the building, then its owners, then the common steps (CK-661).
///
/// # Errors
/// Returns an error for inconsistent stores or on overflow.
#[expect(
    clippy::too_many_arguments,
    reason = "Food credit follows every overflow landing."
)]
pub fn settle_overflow_credited(
    rules: &Rules,
    alms: &AlmsDay,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, food_credit::CreditLot)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    record_food: bool,
) -> Result<(), DataError> {
    settle_own_output(
        rules,
        alms,
        pops,
        buildings,
        source_building,
        good_index,
        contributions,
        place_counters,
        ledger,
        record_food,
        None,
    )
}

/// Settle lots as [`settle_overflow_credited`] does. With a day given, a building's own output of wood, turf or manure that its store
/// cannot take first covers what the homes need, the owners' before the others' (CK-757).
#[expect(
    clippy::too_many_arguments,
    reason = "Food credit follows every overflow landing."
)]
pub(super) fn settle_own_output(
    rules: &Rules,
    alms: &AlmsDay,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    source_building: usize,
    good_index: usize,
    contributions: &[(Option<usize>, food_credit::CreditLot)],
    place_counters: &mut CounterBuckets,
    ledger: &mut PlaceProductionLedger,
    record_food: bool,
    surplus: Option<&SurplusDay<'_>>,
) -> Result<(), DataError> {
    let mut settlement = Settlement {
        rules,
        alms,
        pops,
        buildings,
        source: source_building,
        good: good_index,
        key: u32::try_from(good_index)
            .map_err(|_| missing_data("spoilage.route".into(), "good index overflow"))?,
        record_food,
        shares: Vec::new(),
    };
    for (account_pop, lot) in contributions {
        let lost = match account_pop {
            Some(pop) => settlement.pay(*pop, lot)?,
            None => settlement.output(lot, surplus)?,
        };
        settlement.count_loss(*account_pop, lost, place_counters, ledger)?;
    }
    Ok(())
}

/// The settlement of one good from one building.
struct Settlement<'a> {
    rules: &'a Rules,
    alms: &'a AlmsDay,
    pops: &'a mut [PopState],
    buildings: &'a mut [BuildingState],
    source: usize,
    good: usize,
    key: u32,
    record_food: bool,
    /// Every building's ownership shares, read when first needed. No receipt changes who owns what.
    shares: Vec<Vec<u64>>,
}

impl Settlement<'_> {
    fn read_shares(&mut self) -> Result<(), DataError> {
        if self.shares.is_empty() {
            self.shares = resolve_all_shares(self.pops, self.buildings)?;
        }
        Ok(())
    }

    /// Send a lot on its way with `steps`, credit what landed and leave the rest in the lot, with its food and age.
    fn send(
        &mut self,
        lot: &mut food_credit::CreditLot,
        steps: impl FnOnce(&mut LiveSurplus<'_>, &[Vec<u64>]) -> Result<(), DataError>,
    ) -> Result<(), DataError> {
        let mut age = spoilage::Ages::default();
        age.set(self.key, lot.spoilage_age);
        let mut goods = LiveSurplus::new(
            self.rules,
            self.alms,
            self.pops,
            self.buildings,
            self.good,
            lot.units,
            &mut age,
        )?;
        steps(&mut goods, &self.shares)?;
        let landings = goods.into_landings();
        self.credit(lot, &landings, None)?;
        lot.spoilage_age = age.get(self.key);
        Ok(())
    }

    /// Record the food of each landing for whoever holds it now. `counted` already has these goods in its record.
    fn credit(
        &mut self,
        lot: &mut food_credit::CreditLot,
        landings: &[(Landing, u64)],
        counted: Option<usize>,
    ) -> Result<(), DataError> {
        for &(landing, units) in landings {
            if !self.record_food {
                lot.take(units)
                    .ok_or_else(|| missing_data("food.receipt".into(), "invalid lot"))?;
                continue;
            }
            let kcal = take_food_credit(lot, units)?;
            match landing {
                Landing::Building(index) => {
                    record_shared_food_kcal(self.pops, self.buildings, index, kcal)?;
                }
                Landing::Account { pop, .. } | Landing::Pop(pop) => {
                    if counted != Some(pop) {
                        record_food_kcal(&mut self.pops[pop], kcal)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A pop's pay that did not fit at home. It stays that pop's pay wherever it lands. Returns the units lost.
    fn pay(&mut self, pop: usize, pay: &food_credit::CreditLot) -> Result<u64, DataError> {
        self.read_shares()?;
        let mut age = spoilage::Ages::default();
        age.set(self.key, pay.spoilage_age);
        let mut goods = LiveSurplus::new(
            self.rules,
            self.alms,
            self.pops,
            self.buildings,
            self.good,
            pay.units,
            &mut age,
        )?;
        place_surplus(
            &mut goods,
            &Route {
                giver: pop,
                shares: &self.shares,
                left_out: None,
                no_alms: &[],
                accounts: true,
                reach: Reach::Alms,
            },
        )?;
        let lost = goods.left();
        let mut landings = goods.into_landings();
        if !self.record_food {
            return Ok(lost);
        }
        // The pop's accounts take their food first, then the buildings, then the pops that got alms.
        landings.sort_unstable();
        // An owner's pay from the building's saved make is food its owners already counted.
        self.credit(
            &mut pay.clone(),
            &landings,
            pay.owner_move.is_some().then_some(pop),
        )?;
        if let Some(price) = pay.owner_move {
            // The caller filled the personal store. What reached an account, at whichever storehouse, is still the owner's.
            let own = landings
                .iter()
                .filter(|(landing, _)| matches!(landing, Landing::Account { .. }))
                .map(|(_, units)| units)
                .sum::<u64>();
            workshop_earnings::taken_home(
                self.rules,
                &mut self.buildings[self.source],
                self.good,
                own,
                price,
            )?;
            record_shared_food_payment(
                self.rules,
                self.pops,
                &self.shares[self.source],
                self.good,
                pay.units - own,
            )?;
        }
        Ok(lost)
    }

    /// A building's own goods: the building keeps what it can hold, the homes take what they need of its fuel, its owners take the
    /// rest by their shares, and what they cannot place goes once to the religious buildings and as alms. Wood and turf that are still
    /// left stay stacked at their maker. Returns the units lost.
    fn output(
        &mut self,
        output: &food_credit::CreditLot,
        surplus: Option<&SurplusDay<'_>>,
    ) -> Result<u64, DataError> {
        let mut lot = output.clone();
        self.keep_at_source(&mut lot)?;
        if lot.units == 0 {
            return Ok(0);
        }
        self.read_shares()?;
        if let Some(day) = surplus {
            self.cover_homes(&mut lot, day)?;
            if lot.units == 0 {
                return Ok(0);
            }
        }
        let source = self.source;
        if self.shares[source].iter().all(|share| *share == 0) {
            self.ownerless(&mut lot)?;
            self.stack(&mut lot)?;
            return Ok(lot.units);
        }
        let parts = largest_remainder(lot.units, &self.shares[source])
            .map_err(|problem| missing_data("surplus.owners".into(), problem))?;
        let mut unplaced = food_credit::CreditLot {
            units: 0,
            extra: 0,
            spoilage_age: 0,
            ..lot.clone()
        };
        for (owner, units) in parts.into_iter().enumerate() {
            if units == 0 {
                continue;
            }
            let mut part = lot
                .take(units)
                .ok_or_else(|| missing_data("surplus.owners".into(), "invalid owner part"))?;
            self.send(&mut part, |goods, shares| {
                goods.give_pop(owner)?;
                place_surplus(
                    goods,
                    &Route {
                        giver: owner,
                        shares,
                        left_out: Some(source),
                        no_alms: &[],
                        accounts: true,
                        reach: Reach::Voucher,
                    },
                )?;
                Ok(())
            })?;
            unplaced.units += part.units;
            unplaced.extra += part.extra;
            unplaced.spoilage_age += part.spoilage_age;
        }
        if unplaced.units > 0 {
            self.send(&mut unplaced, |goods, _| {
                give_away(goods, Some(source), None, &[])
            })?;
            self.stack(&mut unplaced)?;
        }
        Ok(unplaced.units)
    }

    /// Give each home what it takes of the building's own wood, turf or manure for its need.
    fn cover_homes(
        &mut self,
        lot: &mut food_credit::CreditLot,
        day: &SurplusDay<'_>,
    ) -> Result<(), DataError> {
        if !lot.own_make || !is_home_fuel(&self.rules.goods[self.good]) {
            return Ok(());
        }
        let homes = Homes {
            pops: self.pops,
            stocks: self.pops.iter().map(|pop| pop.stock.clone()).collect(),
            owners: &self.shares[self.source],
        };
        let source = &self.buildings[self.source];
        let needs = crate::fuel::surplus::surplus_shares(
            day,
            self.rules,
            source,
            homes,
            (self.good, lot.units),
            None,
        )?;
        self.send(lot, |goods, _| {
            for (pop, units) in needs.into_iter().enumerate() {
                goods.give_home(pop, units)?;
            }
            Ok(())
        })
    }

    /// Own wood and turf that nobody has room for stay stacked at their maker (CK-686).
    fn stack(&mut self, lot: &mut food_credit::CreditLot) -> Result<(), DataError> {
        let source = self.source;
        if lot.units == 0
            || !lot.own_make
            || self.rules.goods[self.good].stack_spoil_ppm.is_none()
            || self.buildings[source].storehouse_accounts.is_some()
        {
            return Ok(());
        }
        self.send(lot, |goods, _| goods.stack_at(source))
    }

    /// Keep in the source building what it can hold.
    fn keep_at_source(&mut self, lot: &mut food_credit::CreditLot) -> Result<(), DataError> {
        let source = self.buildings.get_mut(self.source).ok_or_else(|| {
            missing_data("payday.building".to_owned(), "source building is missing")
        })?;
        let offered = lot.units;
        let before = source
            .storehouse_accounts
            .as_ref()
            .map_or(source.stock[self.good], |accounts| {
                accounts.communal[self.good]
            });
        let returned = if lot.own_make {
            daily_production::receive_own_make(self.rules, source, self.good, offered)?
        } else {
            receive_building(self.rules, source, self.good, offered)?
        };
        let mut age = spoilage::Ages::default();
        age.set(self.key, lot.spoilage_age);
        let target = if source.storehouse_accounts.is_some() {
            &mut source.recipe_state.communal_spoilage
        } else {
            &mut source.recipe_state.stock_spoilage
        };
        age.transfer(target, self.key, offered, offered - returned, before, 1)
            .ok_or_else(|| missing_data("spoilage.route".into(), "invalid building receipt age"))?;
        if returned < offered {
            self.credit(
                lot,
                &[(Landing::Building(self.source), offered - returned)],
                None,
            )?;
        }
        lot.spoilage_age = age.get(self.key);
        Ok(())
    }

    /// The route of a building in which no pop has a share: alms, then the storehouse's common stock.
    fn ownerless(&mut self, lot: &mut food_credit::CreditLot) -> Result<(), DataError> {
        self.send(lot, |goods, _| {
            for pop in goods.alms_order()? {
                goods.give_pop(pop)?;
            }
            goods.give_common_stock()
        })
    }

    fn count_loss(
        &mut self,
        account_pop: Option<usize>,
        lost: u64,
        place_counters: &mut CounterBuckets,
        ledger: &mut PlaceProductionLedger,
    ) -> Result<(), DataError> {
        if lost == 0 {
            return Ok(());
        }
        place_counters.current.losses = place_counters
            .current
            .losses
            .checked_add(lost)
            .ok_or_else(|| {
                missing_data("counters.losses".to_owned(), "place loss counter overflow")
            })?;
        add_counter_units(
            &mut place_counters.current.lost,
            self.rules.goods.len(),
            self.good,
            lost,
            "counters.lost",
        )?;
        if let Some(index) = account_pop {
            let losses = &mut self.pops[index].counters.current.losses;
            *losses = losses.checked_add(lost).ok_or_else(|| {
                missing_data("counters.losses".to_owned(), "pop loss counter overflow")
            })?;
        }
        ledger.lost[self.good] = ledger.lost[self.good]
            .checked_add(lost)
            .ok_or_else(|| missing_data("ledger.loss".to_owned(), "loss total overflow"))?;
        Ok(())
    }
}

/// Brings units of a good from outside a pop to its store and, beyond its room, on by the overflow route with the pop as giver, past
/// its own account when nobody is left in it. Returns the units that nothing took, recorded as lost.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn receive_goods(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
    age: &mut spoilage::Ages,
) -> Result<u64, DataError> {
    let key = u32::try_from(good)
        .map_err(|_| missing_data("trade.unload".into(), "good index overflow"))?;
    let held = place.pops[pop].stock[good];
    let mut left = receive_pop(rules, &mut place.pops[pop], good, units)?;
    age.transfer(
        &mut place.pops[pop].consumption.stock_spoilage,
        key,
        units,
        units - left,
        held,
        1,
    )
    .ok_or_else(|| missing_data("trade.unload".into(), "invalid returning stock age"))?;
    left = if nobody_left(&place.pops[pop]) {
        route_past_account(
            rules,
            &crate::food_plan::alms::alms_day_of(rules, place)?,
            &mut place.pops,
            &mut place.buildings,
            pop,
            good,
            left,
            age,
        )?
    } else {
        route_pop_surplus_aged(
            rules,
            &crate::food_plan::alms::alms_day_of(rules, place)?,
            &mut place.pops,
            &mut place.buildings,
            pop,
            good,
            left,
            age,
        )?
    };
    record_loss(rules, place, pop, good, left)?;
    Ok(left)
}
