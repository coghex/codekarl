//! Evaluation of one destination, including food, timing, trade, and return supplies.

use super::{
    BTreeMap, DataError, ExpeditionVehicle, Hours, Journey, JourneyQuery, Leg, LegFit, LookEvent,
    LookInputs, LookObserver, Mode, Paces, Party, PlaceState, Plan, Rules, Shape, Way, Worked,
    assign_leg, carrier_bound, expected_market_days, fit_shares, forecast, look_taste,
    missing_data, pace_of, pack_return, price, room_for_more, share_weight, ticks_of, trade, whole,
    worth,
};
use crate::swap::HouseholdMarket;
use std::rc::Rc;

/// The working of the plans at one destination.
pub(super) struct Evaluation<'a, 'b, 'q> {
    pub(super) input: LookInputs<'a>,
    pub(super) journey: &'b mut JourneyQuery<'q>,
    pub(super) observer: &'b mut dyn LookObserver,
    pub(super) destination: usize,
    /// The households there that sell to this trader.
    pub(super) sellers: &'a [&'a HouseholdMarket],
    /// What they offer of the goods it wants, by good.
    pub(super) offer: &'a [u128],
    pub(super) spoken: &'a [u64],
    pub(super) orders: &'a crate::budget::FundedOrders,
    pub(super) food_parties: BTreeMap<(u64, u64), Option<FoodParty>>,
    pub(super) outbound_ages: BTreeMap<Vec<u64>, crate::spoilage::Ages>,
}

/// The timing of a trip with a load (11d.2 rule 4): its two ways, the hours of its round trip, the hours it travels for the limit, the tick
/// it is home, the suppers it eats at, and the hours it moves on land and on water (for the wear).
pub(super) struct Timing {
    pub(super) out: Rc<Journey>,
    pub(super) back: Rc<Journey>,
    /// The hours of `out` at `paces.0`, cached from `timing_cached`.
    pub(super) out_hours: Hours,
    /// The paces the two ways were searched at.
    pub(super) paces: (Paces, Paces),
    /// The hours of the round trip with the wait for the noon exchange: what the supplies, the days away, the ties between destinations,
    /// the trace and the trips a year read (CK-461 rule 3).
    pub(super) hours: Hours,
    /// The hours the trip travels: the clipped way out plus the clipped way back, each at the pace its load gives, the wait not counted.
    /// This is what the trader's limit measures (CK-461 rule 2).
    pub(super) travel: Hours,
    pub(super) home_tick: u64,
    pub(super) land: Hours,
    pub(super) water: Hours,
    pub(super) days: u64,
}

/// Precompute own-pop food parties (where the trader's own pop supplies all `count` hands,
/// so `wage == 0` and the result is independent of `days` and destination).
pub(super) fn precompute_own_food_parties(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    shapes: &[Shape],
) -> BTreeMap<u64, Option<FoodParty>> {
    let own_at_home = place.pops[pop]
        .workers
        .saturating_sub(place.trade.held(pop))
        .saturating_sub(crate::clientship::pop_labour_total(place, pop));
    let mut parties = BTreeMap::new();
    for shape in shapes {
        let count = shape.people(rules);
        if count > own_at_home || parties.contains_key(&count) {
            continue;
        }
        let groups = if count > 0 {
            vec![(trade::convert(pop), count)]
        } else {
            Vec::new()
        };
        let party =
            crate::food_expedition::planning_roster(rules, place, &groups).and_then(|roster| {
                let burn = roster.burn(&rules.food_energy)?;
                Some(FoodParty {
                    groups,
                    wage: 0,
                    roster,
                    burn,
                })
            });
        parties.insert(count, party);
    }
    parties
}

/// The people a plan sends, as `(pop, count)`, and the value of the wage the hired ones are paid.
type Hired = (Vec<(u32, u64)>, i128);

/// Frozen party inputs, shared across shapes and destinations in one look.
pub(super) struct FoodParty {
    groups: Vec<(u32, u64)>,
    wage: i128,
    roster: crate::food_expedition::FoodRoster,
    burn: u64,
}

/// Whether a food that spoils can feed the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FoodCount {
    /// The first count that packs and still feeds every supper after spoiling.
    Feeds(u64),
    /// No count does both, so another food must be tried.
    None,
}

/// The count of a food that spoils which feeds the way; `None` is an error in the data, not a food that failed.
pub(super) fn perishable_count(
    good: &crate::Good,
    counts: std::ops::RangeInclusive<u64>,
    left: u64,
    home: u64,
    burn: u64,
    mut packs: impl FnMut(u64) -> Option<bool>,
) -> Option<FoodCount> {
    // The first-fit packer and the carried spoilage remainders can both make
    // larger counts fail where smaller ones succeed.
    for count in counts {
        // Feeding is asked first: it is arithmetic, where a packing is worked carrier by carrier.
        if crate::food_expedition::fresh_supplies_feed(good, count, left, home, burn)?
            && packs(count)?
        {
            return Some(FoodCount::Feeds(count));
        }
    }
    Some(FoodCount::None)
}

/// What an exchange gives a trader: what it receives and what it loads for home.
type Exchanged = (Vec<u64>, Vec<u64>, Vec<u64>);

type Departure = (Vec<u64>, Vec<u64>, crate::spoilage::Ages, Vec<u64>);

type ProjectedWork = (
    Settled,
    Exchanged,
    Vec<u64>,
    crate::spoilage::Ages,
    Vec<u64>,
);

/// What a trip packs for itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Supplies {
    /// All of it, by good.
    pub(super) units: Vec<u64>,
    pub(super) food: Option<TripFood>,
}

/// The food among a trip's supplies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TripFood {
    pub(super) good: usize,
    pub(super) units: u64,
    /// Whether it keeps for the length of the trip: no unit was packed against its spoiling.
    pub(super) keeps: bool,
}

impl Supplies {
    /// What the supplies cost a trip that eats `kcal`, at the prices of `place`: what the vehicles wear, and of a food that keeps the
    /// part that is eaten, rounded up, for the rest comes home (CK-731). A food that does not keep is packed to the count that is eaten
    /// or lost, so it costs the whole.
    pub(super) fn cost(&self, rules: &Rules, place: &PlaceState, kcal: u128) -> i128 {
        let all = worth(place, &self.units);
        let Some(food) = self.food.filter(|food| food.keeps) else {
            return all;
        };
        let packed = u128::from(food.units).saturating_mul(price(place, food.good));
        let eaten = kcal
            .saturating_mul(price(place, food.good))
            .div_ceil(u128::from(rules.goods[food.good].kcal));
        all.saturating_sub(i128::try_from(packed.saturating_sub(eaten)).unwrap_or(i128::MAX))
    }
}

/// The supplies dispatched, the cargo fitted to the legs with them aboard, and the trip timed with both.
pub(super) struct Settled {
    pub(super) supplies: Supplies,
    /// The wanted goods as far as they fit the way back with these supplies aboard.
    pub(super) fitted: Vec<u64>,
    pub(super) cargo: Vec<u64>,
    /// The return load that `timing` was evaluated against.
    pub(super) load: Vec<u64>,
    pub(super) timing: Timing,
}

pub(super) type JourneyCache = BTreeMap<(Party, super::Modes, u8), Option<Rc<Journey>>>;
type TimedWay = (Rc<Journey>, Hours, Hours, Hours, Paces);

struct DestinationScratch {
    journeys: JourneyCache,
    sorted_foods: Vec<usize>,
    good_supplies: Vec<(crate::budget::Supplies, u64)>,
    exchange_rows: Vec<Vec<crate::budget::Want>>,
    trial: Vec<u64>,
    empty: Vec<u64>,
}

impl DestinationScratch {
    fn new(rules: &Rules, home: &PlaceState) -> Self {
        let mut sorted_foods: Vec<usize> = (0..rules.goods.len())
            .filter(|&good| rules.goods[good].kcal > 0 && price(home, good) > 0)
            .collect();
        sorted_foods.sort_by(|&a, &b| {
            (price(home, a) * u128::from(rules.goods[b].kcal))
                .cmp(&(price(home, b) * u128::from(rules.goods[a].kcal)))
        });
        let good_supplies = rules
            .goods
            .iter()
            .map(|good| (crate::budget::Supplies::of(good), good.base_price))
            .collect();
        Self {
            journeys: BTreeMap::new(),
            sorted_foods,
            good_supplies,
            exchange_rows: Vec::new(),
            trial: Vec::with_capacity(rules.goods.len()),
            empty: vec![0; rules.goods.len()],
        }
    }
}

/// The most units, up to `most`, for which `fits` holds, found by halving (it assumes `fits(0)`): a plan only has to assign, so a load
/// that fits but is not the largest is as good a plan.
fn halve(most: u128, mut fits: impl FnMut(u128) -> bool) -> u128 {
    if fits(most) {
        return most;
    }
    let (mut low, mut high) = (0_u128, most);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

impl Evaluation<'_, '_, '_> {
    pub(super) fn cheapest(
        &mut self,
        shapes: &[Shape],
        parties: &BTreeMap<Party, Vec<String>>,
    ) -> Result<Option<Worked>, DataError> {
        let input = self.input;
        let rules = input.rules;
        let id = &input.state.places[self.destination].id;
        let mut scratch = DestinationScratch::new(rules, &input.state.places[input.home]);
        let mut cheapest: Option<Worked> = None;
        for shape in shapes {
            if !parties
                .get(&shape.party(rules))
                .is_some_and(|ids| ids.contains(id))
            {
                continue;
            }
            let Some(worked) = self.work_with_scratch(shape, &mut scratch)? else {
                continue;
            };
            // A plan that does not gain is no plan (T4): it would only be the cheapest because it does nothing.
            if worked.gain <= 0 {
                continue;
            }
            // The cheapest running cost; then the greater gain; then fewer vehicles, the kinds' order, fewer people (rule 13). In
            // the opening the plan that costs least over a year comes first (its running cost for the year's trips and what the
            // vehicles it lacks cost once), a plan with a vehicle of the trader's own before one with a vehicle given when the costs tie
            // (11c.5 rule 19).
            let better = cheapest.as_ref().is_none_or(|old| {
                if input.opening {
                    (
                        worked.yearly,
                        worked.new.len(),
                        worked.cost,
                        -worked.gain,
                        worked.shape.order(rules),
                    ) < (
                        old.yearly,
                        old.new.len(),
                        old.cost,
                        -old.gain,
                        old.shape.order(rules),
                    )
                } else {
                    (worked.cost, -worked.gain, worked.shape.order(rules))
                        < (old.cost, -old.gain, old.shape.order(rules))
                }
            });
            if better {
                cheapest = Some(worked);
            }
        }
        Ok(cheapest)
    }

    fn rules(&self) -> &Rules {
        self.input.rules
    }

    fn pace(
        &self,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        cargo: &[u64],
        supplies: &[u64],
        mode: Mode,
    ) -> Option<u32> {
        let rules = self.rules();
        let assigned = assign_leg(rules, vehicles, people, cargo, supplies, mode)?;
        Some(pace_of(rules, vehicles, &assigned, mode, false, vehicles.is_empty()).0)
    }

    /// The way in one direction for a load: the usual route of the direction's kind (CK-465: the same whatever the load), timed leg by leg
    /// at the pace the load gives on each leg's own mode. A load that cannot go by a mode the route has a leg of gives no way; it is never
    /// moved to the route of another kind. `None` when the network gives no way.
    #[expect(
        clippy::too_many_arguments,
        reason = "One direction's timing shares the shape, load, supplies and optional route cache."
    )]
    fn way_cached(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        cargo: &[u64],
        supplies: &[u64],
        way: Way,
        journeys: Option<&mut JourneyCache>,
    ) -> Result<Option<TimedWay>, DataError> {
        let rules = self.input.rules;
        let party = shape.party(rules);
        let home_id = &self.input.state.places[self.input.home].id;
        let other_id = &self.input.state.places[self.destination].id;
        let mut paces = Paces::uniform(0);
        for mode in shape.modes_for(way) {
            let pace = self
                .pace(vehicles, people, cargo, supplies, mode)
                .unwrap_or(0);
            match mode {
                Mode::Land => paces.land = pace,
                Mode::Water => paces.water = pace,
            }
        }
        if paces == Paces::uniform(0) {
            return Ok(None);
        }
        let modes = shape.kind(way);
        let journey = if let Some(cache) = journeys {
            let key = (party.clone(), modes, u8::from(matches!(way, Way::Back)));
            if let Some(cached) = cache.get(&key) {
                cached.clone()
            } else {
                let found = (self.journey)(home_id, other_id, &party, modes, way)
                    .map_err(|problem| missing_data("trade.look.journey".to_owned(), &problem))?
                    .map(Rc::new);
                cache.insert(key, found.clone());
                found
            }
        } else {
            (self.journey)(home_id, other_id, &party, modes, way)
                .map_err(|problem| missing_data("trade.look.journey".to_owned(), &problem))?
                .map(Rc::new)
        };
        let Some(journey) = journey else {
            return Ok(None);
        };
        let mut land = crate::expedition::HoursTotal::new();
        let mut water = crate::expedition::HoursTotal::new();
        let (mut has_land, mut has_water) = (false, false);
        for leg in &journey.legs {
            let pace = paces.on(leg.mode);
            if pace == 0 {
                return Ok(None);
            }
            match leg.mode {
                Mode::Land => {
                    land.add(leg, pace);
                    has_land = true;
                }
                Mode::Water => {
                    water.add(leg, pace);
                    has_water = true;
                }
            }
        }
        let (hours, land_hours, water_hours) = match (has_land, has_water) {
            (false, false) => (whole(0), whole(0), whole(0)),
            (true, false) => {
                let l = land.total();
                (l.clone(), l, whole(0))
            }
            (false, true) => {
                let w = water.total();
                (w.clone(), whole(0), w)
            }
            (true, true) => {
                let l = land.total();
                let w = water.total();
                let total = &l + &w;
                (total, l, w)
            }
        };
        Ok(Some((journey, hours, land_hours, water_hours, paces)))
    }

    /// The timing of a trip with a load out and a load back (the supplies aboard both ways).
    #[cfg(test)]
    pub(super) fn timing(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        cargo: &[u64],
        returning: (&[u64], u64),
        supplies: &[u64],
    ) -> Result<Option<Timing>, DataError> {
        self.timing_cached(shape, vehicles, people, cargo, returning, supplies, None)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Timing shares the load, route modes and optional per-destination journey cache."
    )]
    pub(super) fn timing_cached(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        cargo: &[u64],
        returning: (&[u64], u64),
        supplies: &[u64],
        mut journeys: Option<&mut JourneyCache>,
    ) -> Result<Option<Timing>, DataError> {
        let (wanted, market_days) = returning;
        let Some((out, out_hours, out_land, out_water, out_pace)) = self.way_cached(
            shape,
            vehicles,
            people,
            cargo,
            supplies,
            Way::Out,
            journeys.as_deref_mut(),
        )?
        else {
            return Ok(None);
        };
        let Some((back, back_hours, back_land, back_water, back_pace)) = self.way_cached(
            shape,
            vehicles,
            people,
            wanted,
            supplies,
            Way::Back,
            journeys,
        )?
        else {
            return Ok(None);
        };
        // The expedition first moves in the hour after the look; it arrives in the tick its travel ends; it trades at the first noon its
        // arrival met the 11:00 cut-off of, and starts back in that noon's step to move in the same tick (11c.1).
        let now = self.input.now;
        let first = now.saturating_add(1);
        let arrival = first.saturating_add(ticks_of(&out_hours).unwrap_or(u64::MAX)) - 1;
        let day = arrival / 24;
        let noon_day = if arrival % 24 <= 11 {
            day
        } else {
            day.saturating_add(1)
        };
        let noon = noon_day.saturating_mul(24).saturating_add(12);
        let departure = noon.saturating_add(market_days.saturating_sub(1).saturating_mul(24));
        let home_tick = departure
            .saturating_add(ticks_of(&back_hours).unwrap_or(u64::MAX))
            .saturating_sub(1);
        let travel = &out_hours + &back_hours;
        let hours = &travel + whole(departure - arrival);
        let land = out_land + back_land;
        let water = out_water + back_water;
        Ok(Some(Timing {
            out,
            back,
            out_hours,
            paces: (out_pace, back_pace),
            hours,
            travel,
            home_tick,
            land,
            water,
            days: (home_tick.saturating_sub(now)).div_ceil(24).max(1),
        }))
    }

    fn food_plan(&mut self, people: u64, days: u64) -> Result<Option<&FoodParty>, DataError> {
        if let Some(party) = self.input.own_food_parties.get(&people) {
            return Ok(party.as_ref());
        }
        let key = (people, days);
        let rules = self.input.rules;
        let state = self.input.state;
        let home = &state.places[self.input.home];
        let locks = &self.input.home_entry.locks;
        if let std::collections::btree_map::Entry::Vacant(entry) = self.food_parties.entry(key) {
            let party = Self::people_for(rules, home, self.input.pop, people, days, locks)?
                .and_then(|(groups, wage)| {
                    let roster = crate::food_expedition::planning_roster(rules, home, &groups)?;
                    let burn = roster.burn(&rules.food_energy)?;
                    Some(FoodParty {
                        groups,
                        wage,
                        roster,
                        burn,
                    })
                });
            entry.insert(party);
        }
        Ok(self.food_parties[&key].as_ref())
    }

    pub(super) fn meal_suppers(&self, timing: &Timing) -> u64 {
        crate::expedition::supper_count(self.input.now, timing.home_tick)
    }

    /// The supplies a timing needs: food for the people for every supper the trip eats at, and what its vehicles wear (T23, T25). The
    /// food is the one that costs least for its hunger at home prices among those that the carriers can take on every leg (CK-683).
    #[cfg(test)]
    pub(super) fn supplies_for(
        &mut self,
        timing: &Timing,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
    ) -> Option<Supplies> {
        let rules = self.rules();
        let place = &self.input.state.places[self.input.home];
        let mut foods: Vec<usize> = (0..rules.goods.len())
            .filter(|&good| rules.goods[good].kcal > 0 && price(place, good) > 0)
            .collect();
        foods.sort_by(|&a, &b| {
            (price(place, a) * u128::from(rules.goods[b].kcal))
                .cmp(&(price(place, b) * u128::from(rules.goods[a].kcal)))
        });
        let empty = vec![0; rules.goods.len()];
        self.supplies_for_with_foods(timing, shape, vehicles, people, &foods, &empty)
    }

    fn supplies_for_with_foods(
        &mut self,
        timing: &Timing,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        foods: &[usize],
        empty: &[u64],
    ) -> Option<Supplies> {
        let suppers = self.meal_suppers(timing);
        let burn = self.food_plan(people, timing.days).ok()??.burn;
        let need_kcal = u128::from(burn) * u128::from(suppers);
        let rules = self.rules();
        let mut supplies = vec![0_u64; rules.goods.len()];
        for vehicle in vehicles {
            let kind = &rules.vehicles[vehicle.kind as usize];
            let mut worn = whole(0);
            if kind.land_pace_pm.is_some() {
                worn += &timing.land;
            }
            if kind.water.is_some() {
                worn += &timing.water;
            }
            let units =
                u64::try_from((worn / whole(kind.wear_hours(rules))).floor().to_integer()).ok()?;
            let good = trade::good_index(rules, &kind.wear.good).ok()?;
            supplies[good] = supplies[good].checked_add(units.checked_mul(kind.wear.units)?)?;
        }
        if need_kcal == 0 {
            return Some(Supplies {
                units: supplies,
                food: None,
            });
        }
        let modes: Vec<_> = shape
            .modes_for(Way::Out)
            .into_iter()
            .chain(shape.modes_for(Way::Back))
            .collect();
        for &good in foods {
            let food = &rules.goods[good];
            let lower = u64::try_from(need_kcal.div_ceil(u128::from(food.kcal))).ok()?;
            let worn = supplies[good];
            // What the carriers can hold of it beside the other supplies: no larger count fits.
            let upper = modes
                .iter()
                .map(|mode| {
                    room_for_more(rules, vehicles, people, empty, &supplies, *mode, good)
                        .min(carrier_bound(rules, vehicles, people, good, *mode))
                })
                .min()
                .unwrap_or(0);
            let mut fits = |count: u64| {
                supplies[good] = count.checked_add(worn)?;
                Some(modes.iter().all(|mode| {
                    assign_leg(rules, vehicles, people, empty, &supplies, *mode).is_some()
                }))
            };
            let count = if food.spoil_ppm > 0 {
                let (now, home) = (self.input.now, timing.home_tick);
                perishable_count(food, lower..=upper, now, home, burn, fits)?
            } else if lower <= upper && fits(lower)? {
                FoodCount::Feeds(lower)
            } else {
                FoodCount::None
            };
            if let FoodCount::Feeds(count) = count {
                supplies[good] = count.checked_add(worn)?;
                return Some(Supplies {
                    units: supplies,
                    food: Some(TripFood {
                        good,
                        units: count,
                        keeps: count == lower,
                    }),
                });
            }
            supplies[good] = worn;
        }
        None
    }

    /// The supplies by a fixed point (11d.2 rule 4): the supplies for the bare trip, then again with those aboard, until what is needed
    /// is no more than what is aboard, at most eight times. The load dispatched is that last quantity, and the cargo and the return load
    /// are fitted to the legs with it aboard. `None` when it does not settle or a leg cannot be made.
    #[cfg(test)]
    pub(super) fn settle(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        wanted: &[u64],
        back: &[u64],
        market_days: u64,
    ) -> Result<Option<Settled>, DataError> {
        let mut scratch =
            DestinationScratch::new(self.input.rules, &self.input.state.places[self.input.home]);
        self.settle_inner(
            shape,
            vehicles,
            people,
            wanted,
            back,
            market_days,
            &scratch.sorted_foods,
            &scratch.empty,
            &mut scratch.trial,
            None,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The fixed point shares the route, trial and food caches across iterations."
    )]
    fn settle_inner(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        wanted: &[u64],
        back: &[u64],
        market_days: u64,
        sorted_foods: &[usize],
        empty: &[u64],
        trial: &mut Vec<u64>,
        mut journeys: Option<&mut JourneyCache>,
    ) -> Result<Option<Settled>, DataError> {
        let goods = self.rules().goods.len();
        let mut aboard = vec![0_u64; goods];
        for _ in 0..9 {
            let fitted = self.fit_load(shape, vehicles, people, wanted, &aboard, trial);
            let cargo = self.cargo(shape, vehicles, people, wanted, &fitted, &aboard, trial);
            let load = self.fit_load(shape, vehicles, people, back, &aboard, trial);
            let Some(timing) = self.timing_cached(
                shape,
                vehicles,
                people,
                &cargo,
                (&load, market_days),
                &aboard,
                journeys.as_deref_mut(),
            )?
            else {
                return Ok(None);
            };
            let Some(need) =
                self.supplies_for_with_foods(&timing, shape, vehicles, people, sorted_foods, empty)
            else {
                return Ok(None);
            };
            if journeys.is_some() && need.units == aboard {
                // Exact fixed point under pure routes: `fitted`, `cargo`, `load`, `timing`, and
                // `need` were already evaluated with `aboard == need.units`.
                return Ok(Some(Settled {
                    supplies: need,
                    fitted,
                    cargo,
                    load,
                    timing,
                }));
            }
            if need
                .units
                .iter()
                .zip(&aboard)
                .all(|(need, have)| need <= have)
            {
                // Settled: the quantity dispatched is the one needed, and every check uses it.
                let fitted = self.fit_load(shape, vehicles, people, wanted, &need.units, trial);
                let cargo =
                    self.cargo(shape, vehicles, people, wanted, &fitted, &need.units, trial);
                let load = self.fit_load(shape, vehicles, people, back, &need.units, trial);
                let Some(timing) = self.timing_cached(
                    shape,
                    vehicles,
                    people,
                    &cargo,
                    (&load, market_days),
                    &need.units,
                    journeys.as_deref_mut(),
                )?
                else {
                    return Ok(None);
                };
                let Some(again) = self.supplies_for_with_foods(
                    &timing,
                    shape,
                    vehicles,
                    people,
                    sorted_foods,
                    empty,
                ) else {
                    return Ok(None);
                };
                let stable =
                    again
                        .units
                        .iter()
                        .zip(&need.units)
                        .enumerate()
                        .all(|(good, (again, need))| {
                            if self.rules().goods[good].spoil_ppm > 0 {
                                again == need
                            } else {
                                again <= need
                            }
                        });
                if stable {
                    return Ok(Some(Settled {
                        supplies: need,
                        fitted,
                        cargo,
                        load,
                        timing,
                    }));
                }
                aboard = again.units;
                continue;
            }
            aboard = need.units;
        }
        Ok(None)
    }

    /// Works one plan at the destination in full, or `None` when it is not possible: its time, its load on every leg, its people.
    #[expect(
        clippy::too_many_lines,
        reason = "One plan: people, cargo, the exchange worked forward, the supplies, the limit, the cost and the gain."
    )]
    fn work_with_scratch(
        &mut self,
        shape: &Shape,
        scratch: &mut DestinationScratch,
    ) -> Result<Option<Worked>, DataError> {
        let rules = self.input.rules;
        let state = self.input.state;
        let home = &state.places[self.input.home];
        let vehicles = shape.vehicles();
        let people = shape.people(rules);
        let goods = rules.goods.len();
        // The wanted goods: the first tier that the destination can give, each as much as is wanted and can be had there (item 3).
        let mut wanted = vec![0_u64; goods];
        let mut tier: Option<u8> = None;
        for want in self.input.wants {
            let available =
                self.offer[want.good].saturating_sub(u128::from(self.spoken[want.good]));
            if available == 0 || tier.is_some_and(|tier| want.tier != tier) {
                continue;
            }
            tier = Some(want.tier);
            wanted[want.good] = u64::try_from(want.deficit.min(available)).unwrap_or(u64::MAX);
        }
        if tier.is_none() {
            // Nothing the trader wants is to be had there: a trip gains nothing.
            self.observer.observe(LookEvent::Refused);
            return Ok(None);
        }
        // The trip is timed with a return load, which is what the exchange then brings: the load wanted as far as it fits, worked again
        // with what the exchange gave until the load and the exchange agree (at most four times).
        let mut market_days = 1_u64;
        let mut worked: Option<ProjectedWork> = None;
        let mut converged = false;
        for _ in 0..4 {
            let back = worked
                .as_ref()
                .map_or(scratch.empty.as_slice(), |(_, (_, loaded, _), ..)| {
                    loaded.as_slice()
                });
            let Some(settled) = self.settle_inner(
                shape,
                &vehicles,
                people,
                &wanted,
                back,
                market_days,
                &scratch.sorted_foods,
                &scratch.empty,
                &mut scratch.trial,
                Some(&mut scratch.journeys),
            )?
            else {
                self.observer.observe(LookEvent::Refused);
                return Ok(None);
            };
            // The travel is within the limit, the wait for the noon exchange not counted (CK-461 rule 2).
            if settled.timing.travel > whole(self.input.limit) {
                self.observer.observe(LookEvent::Refused);
                return Ok(None);
            }
            let Some(party) = self.food_plan(people, settled.timing.days)? else {
                self.observer.observe(LookEvent::Refused);
                return Ok(None);
            };
            let party_people = party
                .groups
                .iter()
                .fold(0_u64, |sum, (_, count)| sum.saturating_add(*count));
            let (forecast_cargo, forecast_age) = self.forecast_outbound_parts(
                &settled.cargo,
                &settled.supplies.units,
                &settled.timing.out_hours,
            )?;
            let (received, _gross_load, given) = self.exchange_with_scratch_parts(
                &vehicles,
                party_people,
                &settled.timing.back.legs,
                &settled.fitted,
                &settled.supplies.units,
                &forecast_cargo,
                &scratch.good_supplies,
                &mut scratch.exchange_rows,
            );
            let pool = crate::market::PlacePool::for_place(
                self.rules(),
                &self.input.state.places[self.destination],
            );
            let Some(next_days) = expected_market_days(self.rules(), pool, &given, &received)
            else {
                self.observer.observe(LookEvent::Refused);
                return Ok(None);
            };
            let Some((loaded, unsold, unsold_age, live_bought)) = self.departure_load_parts(
                &vehicles,
                party_people,
                &settled.timing.back.legs,
                &settled.supplies.units,
                &forecast_cargo,
                &forecast_age,
                &given,
                &received,
                next_days,
                &scratch.empty,
            )?
            else {
                self.observer.observe(LookEvent::Refused);
                return Ok(None);
            };
            #[cfg(test)]
            self.observer.convergence_round(
                back,
                market_days,
                &loaded,
                next_days,
                &settled.supplies.units,
            );
            let agreed = loaded.as_slice() == back && next_days == market_days;
            market_days = next_days;
            worked = Some((
                settled,
                (received, loaded, given),
                unsold,
                unsold_age,
                live_bought,
            ));
            if agreed {
                converged = true;
                break;
            }
        }
        let Some((
            settled,
            (received, loaded, _market_given),
            unsold_departure,
            unsold_age,
            live_bought,
        )) = worked
        else {
            return Ok(None);
        };
        self.observer.observe(LookEvent::Plan);
        // The way back is the one for the load it really carries; it must still be within the limit and its supplies enough.
        // If convergence reached an exact match on both return load and market days, `settled.timing` and
        // `settled.supplies` were already verified for those exact inputs inside `settle_with_scratch`.
        let timing = if converged && settled.load == loaded {
            settled.timing
        } else {
            let Some(timing) = self.timing_cached(
                shape,
                &vehicles,
                people,
                &settled.cargo,
                (&loaded, market_days),
                &settled.supplies.units,
                Some(&mut scratch.journeys),
            )?
            else {
                return Ok(None);
            };
            if timing.travel > whole(self.input.limit) {
                return Ok(None);
            }
            let Some(need) = self.supplies_for_with_foods(
                &timing,
                shape,
                &vehicles,
                people,
                &scratch.sorted_foods,
                &scratch.empty,
            ) else {
                return Ok(None);
            };
            if need
                .units
                .iter()
                .zip(&settled.supplies.units)
                .enumerate()
                .any(|(good, (need, have))| {
                    need > have || (rules.goods[good].spoil_ppm > 0 && need != have)
                })
            {
                return Ok(None);
            }
            timing
        };
        let suppers = self.meal_suppers(&timing);
        let Some(party) = self.food_plan(people, timing.days)? else {
            return Ok(None);
        };
        let groups = party.groups.clone();
        let wage_cost = party.wage;
        let planning_food = party.roster.clone();
        let planned_food_kcal = u128::from(party.burn) * u128::from(suppers);
        let plan = Plan {
            market_days: u16::try_from(market_days).expect("bounded market days"),
            back_load: Some(loaded.clone()),
            planning_food,
            planned_food_kcal,
            destination: trade::convert(self.destination),
            out: timing.out.legs.clone(),
            back: timing.back.legs.clone(),
            vehicles: shape.held().filter_map(|held| held.number).collect(),
            people: groups,
            cargo: settled.cargo.clone(),
            wanted: received.clone(),
            supplies: settled.supplies.units.clone(),
            arrival: Some(timing.out.arrival),
        };
        let supplies_cost = settled.supplies.cost(rules, home, planned_food_kcal);
        let own_people = people.saturating_sub(
            plan.people
                .iter()
                .filter(|(pop, _)| *pop as usize != self.input.pop)
                .map(|(_, count)| *count)
                .sum::<u64>(),
        );
        let own = i128::try_from(
            u128::from(own_people)
                * u128::from(trade::pop_wage(self.rules(), home, self.input.pop))
                * u128::from(timing.days)
                / 30,
        )
        .unwrap_or(i128::MAX);
        let cost = supplies_cost.saturating_add(wage_cost).saturating_add(own);
        let out_ticks = ticks_of(&timing.out_hours)
            .ok_or_else(|| missing_data("trade.look.spoilage".into(), "invalid outbound time"))?;
        let arrival = self
            .input
            .now
            .saturating_add(1)
            .saturating_add(out_ticks)
            .saturating_sub(1);
        let day = arrival / 24;
        let noon_day = if arrival % 24 <= 11 {
            day
        } else {
            day.saturating_add(1)
        };
        let departure = noon_day
            .saturating_mul(24)
            .saturating_add(12)
            .saturating_add(market_days.saturating_sub(1).saturating_mul(24));
        let homeward_days = timing.home_tick.saturating_sub(departure) / 24;
        let projected_received = received
            .iter()
            .enumerate()
            .map(|(good, &units)| {
                crate::spoilage::forecast_market_receipts(
                    units,
                    rules.goods[good].spoil_ppm,
                    market_days,
                    homeward_days,
                )
                .map(|(stock, _)| stock)
                .ok_or_else(|| {
                    missing_data("trade.look.spoilage".into(), "invalid receipt forecast")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let unsold_arrival = loaded
            .iter()
            .enumerate()
            .map(|(good, &load)| {
                let fail = || missing_data("trade.look.spoilage".into(), "invalid unsold forecast");
                let available = unsold_departure[good];
                let key = u32::try_from(good).map_err(|_| fail())?;
                let packed = load.saturating_sub(live_bought[good]).min(available);
                let packed_age =
                    crate::spoilage::moved_remainder(available, unsold_age.get(key), packed)
                        .ok_or_else(fail)?;
                crate::spoilage::forecast_survivors(
                    packed,
                    packed_age,
                    rules.goods[good].spoil_ppm,
                    homeward_days,
                )
                .map(|(stock, _)| stock)
                .ok_or_else(fail)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let given = plan
            .cargo
            .iter()
            .zip(&unsold_arrival)
            .map(|(&cargo, &returned)| cargo.saturating_sub(returned))
            .collect::<Vec<_>>();
        let gain = self
            .input
            .worth_received(&projected_received)
            .saturating_sub(self.input.worth_given(&given))
            .saturating_sub(cost);
        let mut worked = Worked {
            plan,
            shape: shape.clone(),
            cost,
            gain,
            hours: timing.hours,
            paces: timing.paces,
            new: shape
                .held()
                .filter(|held| held.number.is_none())
                .map(|held| held.kind)
                .collect(),
            parts: Vec::new(),
            yearly: 0,
        };
        if self.input.opening {
            // The vehicles a plan lacks are given only if the place could make them all together, from one pool of what it has.
            if worked.new.len() > 1
                && self.input.available.is_some_and(|available| {
                    let kinds: Vec<&crate::VehicleKind> = worked
                        .new
                        .iter()
                        .map(|kind| &self.input.rules.vehicles[*kind])
                        .collect();
                    !available.makes_all(self.input.rules, &kinds)
                })
            {
                return Ok(None);
            }
            // The opening makes no yearly test: a plan that gains is kept, and ranked by what a year of it costs (11c.5 rule 19).
            let trips = self.input.trips_a_year(&worked);
            let mut price = 0_i128;
            for kind in &worked.new {
                price = price.saturating_add(self.input.vehicle_price(*kind)?);
            }
            worked.yearly = worked
                .cost
                .saturating_mul(i128::from(trips))
                .saturating_add(price);
            return Ok(Some(worked));
        }
        // A plan that needs vehicles the trader lacks is possible only if they can all be made here now (CK-731) and the year's gain pays
        // for them (T13).
        if !worked.new.is_empty() {
            if worked.gain <= 0 {
                return Ok(None);
            }
            if let Some(makeable) = self.input.makeable {
                let Some(made_of) = makeable.parts(self.input.rules, home, &worked.new)? else {
                    return Ok(None);
                };
                worked.parts = made_of;
            }
            if !self.input.pays_for_vehicles(&worked)? {
                return Ok(None);
            }
        }
        Ok(Some(worked))
    }

    /// The weights the worth of a load is divided by (r5 3.5 item 3): each good's deficit, after the trips already coming, as a share of
    /// its target (a trader 40 % short of fish and 20 % short of barley gives the fish twice the share, whatever the units).
    fn share_weights(&self, goods: impl Iterator<Item = (usize, u128)>) -> Vec<(usize, u128)> {
        goods
            .map(|(good, deficit)| (good, share_weight(deficit, self.input.view.target[good])))
            .collect()
    }

    /// The most of a load that fits every kind of leg of the plan's way with the supplies aboard (a plan only has to assign, so a smaller
    /// load that does is as good a plan). When the whole load does not fit, the carrying capacity is shared as the payment is (see
    /// [`fit_shares`]).
    fn fit_load(
        &self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        load: &[u64],
        supplies: &[u64],
        trial: &mut Vec<u64>,
    ) -> Vec<u64> {
        if load.iter().all(|&units| units == 0) {
            return vec![0; load.len()];
        }
        let rules = self.rules();
        let modes = shape.modes_for(Way::Back);
        // No more of a good than the carriers can hold at all, whatever the market has to give (the sweep below tries every size up to this).
        let capped: Vec<u64> = load
            .iter()
            .enumerate()
            .map(|(good, units)| {
                let held = modes
                    .iter()
                    .map(|mode| carrier_bound(rules, vehicles, people, good, *mode))
                    .min()
                    .unwrap_or(0);
                (*units).min(crate::expedition::MOST_UNITS).min(held)
            })
            .collect();
        let legs: Vec<LegFit<'_>> = modes
            .iter()
            .map(|mode| LegFit::new(rules, vehicles, people, supplies, *mode))
            .collect();
        let fits = |trial: &[u64]| legs.iter().all(|leg| leg.fits(trial));
        if fits(&capped) {
            return capped;
        }
        let other = &self.input.state.places[self.destination];
        let weights = self.share_weights(
            self.input
                .wants
                .iter()
                .filter(|want| capped[want.good] > 0)
                .map(|want| (want.good, want.deficit)),
        );
        let only_wanted: Vec<u64> = capped
            .iter()
            .enumerate()
            .map(|(good, units)| {
                if weights.iter().any(|(wanted, _)| *wanted == good) {
                    *units
                } else {
                    0
                }
            })
            .collect();
        let room = |load: &[u64], good: usize| {
            modes
                .iter()
                .map(|mode| room_for_more(rules, vehicles, people, load, supplies, *mode, good))
                .min()
                .unwrap_or(0)
        };
        let unit_price = |good| price(other, good);
        let mut fitted = fit_shares(&weights, &only_wanted, unit_price, &room, &fits);
        // What else comes back (unsold cargo) takes what room is left, good by good.
        trial.clear();
        trial.extend_from_slice(&fitted);
        for good in 0..fitted.len() {
            if weights.iter().any(|(wanted, _)| *wanted == good) || capped[good] == 0 {
                continue;
            }
            let most = u128::from(capped[good]);
            let units = halve(most, |units| {
                let Ok(units) = u64::try_from(units) else {
                    return false;
                };
                trial[good] = units;
                fits(trial)
            });
            let chosen = u64::try_from(units).unwrap_or(0);
            fitted[good] = chosen;
            trial[good] = chosen;
        }
        fitted
    }

    /// The trader's own people first, the rest from the cheapest other pop with enough at home; the value of the wage (r5 3.4).
    fn people_for(
        rules: &Rules,
        home: &PlaceState,
        pop: usize,
        count: u64,
        days: u64,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<Option<Hired>, DataError> {
        let at_home = |pop: usize| {
            home.pops[pop]
                .workers
                .saturating_sub(home.trade.held(pop))
                .saturating_sub(crate::clientship::pop_labour_total(home, pop))
        };
        let own = at_home(pop).min(count);
        let rest = count - own;
        let mut groups = Vec::new();
        if own > 0 {
            groups.push((trade::convert(pop), own));
        }
        if rest == 0 {
            return Ok(Some((groups, 0)));
        }
        let mut options: Vec<(u128, usize)> = Vec::new();
        for other in 0..home.pops.len() {
            if other != pop && at_home(other) >= rest {
                let wage = u128::from(rest)
                    .saturating_mul(u128::from(trade::pop_wage(rules, home, other)))
                    .saturating_mul(u128::from(days))
                    / 30
                    + 1;
                options.push((wage, other));
            }
        }
        options.sort_unstable();
        for (wage, other) in options {
            if trade::wage_goods_with_locks(rules, home, pop, other, wage, locks)?.is_some() {
                groups.push((trade::convert(other), rest));
                return Ok(Some((groups, i128::try_from(wage).unwrap_or(i128::MAX))));
            }
        }
        Ok(None)
    }

    /// The cargo out for a load: the trader's spare goods that the sellers of that load want and that are not wanted back, the goods worth most for
    /// their bulk first, as much of each as the legs carry with the supplies aboard, until the worth of the wanted goods that fit the way
    /// back is covered (CK-683). Each is taken to the first whole unit past that worth, and nothing goes on top of it (CK-702). A wanted good that gets no room there still does not go out.
    #[expect(
        clippy::too_many_arguments,
        reason = "Cargo fitting shares the destination scratch trial buffer across settlement rounds."
    )]
    fn cargo(
        &self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        wanted: &[u64],
        fitted: &[u64],
        supplies: &[u64],
        trial: &mut Vec<u64>,
    ) -> Vec<u64> {
        let rules = self.rules();
        let home = &self.input.state.places[self.input.home];
        let other = &self.input.state.places[self.destination];
        let goods = rules.goods.len();
        let mut cargo = vec![0_u64; goods];
        let cap = {
            let covered = worth(other, fitted);
            let loss = i128::from(rules.swap_loss_limit_pm);
            covered
                .saturating_mul(1000)
                .checked_div(1000 - loss)
                .unwrap_or(covered)
        };
        // Only the sellers of what comes back take the cargo as payment.
        let paid: Vec<_> = self
            .sellers
            .iter()
            .filter(|seller| {
                fitted
                    .iter()
                    .zip(&seller.surplus)
                    .any(|(units, surplus)| *units > 0 && *surplus > 0)
            })
            .collect();
        let taken = |good: usize| {
            paid.iter()
                .fold(0_u128, |sum, seller| sum.saturating_add(seller.want[good]))
        };
        let mut order: Vec<usize> = self
            .input
            .cargo_goods
            .iter()
            .copied()
            .filter(|&good| wanted[good] == 0 && taken(good) > 0)
            .collect();
        order.sort_by(|a, b| {
            let bulk = |good: usize| u128::from(rules.goods[good].volume_ml.max(1));
            (price(home, *b) * bulk(*a))
                .cmp(&(price(home, *a) * bulk(*b)))
                .then(a.cmp(b))
        });
        let modes = shape.modes_for(Way::Out);
        let mut value = 0_i128;
        trial.resize(goods, 0);
        trial.fill(0);
        let legs: Vec<LegFit<'_>> = modes
            .iter()
            .map(|mode| LegFit::new(rules, vehicles, people, supplies, *mode))
            .collect();
        for good in order {
            let unit_price = i128::try_from(price(other, good)).unwrap_or(i128::MAX);
            if value >= cap {
                break;
            }
            let by_value = if unit_price == 0 {
                u128::MAX
            } else {
                u128::try_from((cap - value) / unit_price + 1).unwrap_or(u128::MAX)
            };
            let most = self
                .input
                .cargo_spare(good)
                .min(taken(good))
                .min(by_value)
                .min(u128::from(crate::expedition::MOST_UNITS));
            // The most that fits, found by halving: a plan only has to assign, and a smaller load that does is as good a plan.
            let units = halve(most, |units| {
                let Ok(units) = u64::try_from(units) else {
                    return false;
                };
                trial[good] = units;
                legs.iter().all(|leg| leg.fits(trial))
            });
            let chosen = u64::try_from(units).unwrap_or(0);
            cargo[good] = chosen;
            trial[good] = chosen;
            value = value.saturating_add(
                i128::try_from(units.saturating_mul(u128::try_from(unit_price).unwrap_or(0)))
                    .unwrap_or(i128::MAX),
            );
        }
        cargo
    }

    /// Forecast the known outbound stock through each spoilage pass before the first market.
    #[cfg(test)]
    pub(super) fn forecast_outbound(
        &mut self,
        plan: &Plan,
        timing: &Timing,
    ) -> Result<(Vec<u64>, crate::spoilage::Ages), DataError> {
        let (cargo, ages) =
            self.forecast_outbound_parts(&plan.cargo, &plan.supplies, &timing.out_hours)?;
        Ok((cargo.into_owned(), ages))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Source ages and travel timing are computed together."
    )]
    fn forecast_outbound_parts<'b>(
        &mut self,
        cargo_in: &'b [u64],
        supplies_in: &[u64],
        out_hours: &Hours,
    ) -> Result<(std::borrow::Cow<'b, [u64]>, crate::spoilage::Ages), DataError> {
        let rules = self.input.rules;
        let place = &self.input.state.places[self.input.home];
        let has_spoil = cargo_in
            .iter()
            .enumerate()
            .any(|(index, &amount)| amount > 0 && rules.goods[index].spoil_ppm > 0);
        let has_age = cargo_in.iter().enumerate().any(|(index, &amount)| {
            if amount == 0 {
                return false;
            }
            let key = u32::try_from(index).unwrap_or(u32::MAX);
            place.pops[self.input.pop]
                .consumption
                .stock_spoilage
                .get(key)
                > 0
                || place.buildings.iter().any(|building| {
                    building.recipe_state.stock_spoilage.get(key) > 0
                        || building.recipe_state.communal_spoilage.get(key) > 0
                        || building
                            .recipe_state
                            .account_spoilage
                            .get(&u32::try_from(self.input.pop).unwrap_or(u32::MAX))
                            .is_some_and(|age| age.get(key) > 0)
                })
        });
        if !has_age && !has_spoil {
            return Ok((
                std::borrow::Cow::Borrowed(cargo_in),
                crate::spoilage::Ages::default(),
            ));
        }
        let fail = || {
            missing_data(
                "trade.look.spoilage".into(),
                "invalid forecast stock or age",
            )
        };
        let needs = cargo_in
            .iter()
            .zip(supplies_in)
            .map(|(&cargo, &supply)| cargo.checked_add(supply))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(fail)?;
        let no_age = crate::spoilage::Ages::default();
        let mut computed_age = None;
        let age = if !has_age {
            &no_age
        } else if let Some(age) = self.outbound_ages.get(&needs) {
            age
        } else {
            let entry = self.input.home_entry;
            let preview = entry.stock_preview(rules, place)?;
            let supply_view = entry.supply_view(place);
            let day = look_taste(rules, self.input.state, place, entry.snapshot.latitude_e4)?;
            let taste = day.as_ref().map(super::LookTaste::snapshot);
            let age = trade::preview_take_ages(
                rules,
                place,
                supply_view,
                &place.prices_milli,
                self.input.pop,
                &needs,
                &entry.locks,
                &preview.sells,
                &preview.resolved_ownership,
                preview.status_herd_plan_ok,
                &preview.building_herd_checks,
                entry.snapshot.food(),
                taste.as_ref(),
            )?;
            computed_age.insert(age)
        };
        let out_ticks = ticks_of(out_hours).ok_or_else(fail)?;
        let first = self.input.now.saturating_add(1);
        let arrival = first.saturating_add(out_ticks).saturating_sub(1);
        let day = arrival / 24;
        let noon_day = if arrival % 24 <= 11 {
            day
        } else {
            day.saturating_add(1)
        };
        let market_noon = noon_day.saturating_mul(24).saturating_add(12);
        let first_day = first - first % 24;
        let first_noon = if first % 24 <= 12 {
            first_day + 12
        } else {
            first_day + 36
        };
        let passes = if market_noon >= first_noon {
            (market_noon - 12) / 24 - (first_noon - 12) / 24 + 1
        } else {
            0
        };
        let mut forecast_age = crate::spoilage::Ages::default();
        let cargo = cargo_in
            .iter()
            .enumerate()
            .map(|(good, &units)| {
                if units == 0 {
                    return Ok(0);
                }
                let key = u32::try_from(good).map_err(|_| fail())?;
                // Goods not yet gathered are forecast purchases and begin with zero age.
                let cargo_age = crate::spoilage::moved_remainder(needs[good], age.get(key), units)
                    .ok_or_else(fail)?;
                let (remaining, remainder) = crate::spoilage::forecast_survivors(
                    units,
                    cargo_age,
                    rules.goods[good].spoil_ppm,
                    passes,
                )
                .ok_or_else(fail)?;
                forecast_age.set(key, remainder);
                Ok(remaining)
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        if let Some(age) = computed_age {
            self.outbound_ages.insert(needs, age);
        }
        Ok((std::borrow::Cow::Owned(cargo), forecast_age))
    }

    #[cfg(test)]
    /// Forecast the known outbound stock through each spoilage pass before the first market.
    #[expect(
        clippy::too_many_lines,
        reason = "Source ages and travel timing are computed together. "
    )]
    pub(super) fn forecast_outbound_reference(
        &self,
        plan: &Plan,
        timing: &Timing,
    ) -> Result<(Vec<u64>, crate::spoilage::Ages), DataError> {
        let rules = self.rules();
        let place = &self.input.state.places[self.input.home];
        let has_spoil = plan
            .cargo
            .iter()
            .enumerate()
            .any(|(index, &amount)| amount > 0 && rules.goods[index].spoil_ppm > 0);
        let has_age = plan.cargo.iter().enumerate().any(|(index, &amount)| {
            if amount == 0 {
                return false;
            }
            let key = u32::try_from(index).unwrap_or(u32::MAX);
            place.pops[self.input.pop]
                .consumption
                .stock_spoilage
                .get(key)
                > 0
                || place.buildings.iter().any(|building| {
                    building.recipe_state.stock_spoilage.get(key) > 0
                        || building.recipe_state.communal_spoilage.get(key) > 0
                        || building
                            .recipe_state
                            .account_spoilage
                            .get(&u32::try_from(self.input.pop).unwrap_or(u32::MAX))
                            .is_some_and(|age| age.get(key) > 0)
                })
        });
        if !has_age && !has_spoil {
            return Ok((plan.cargo.clone(), crate::spoilage::Ages::default()));
        }
        let fail = || {
            missing_data(
                "trade.look.spoilage".into(),
                "invalid forecast stock or age",
            )
        };
        let needs = plan
            .cargo
            .iter()
            .zip(&plan.supplies)
            .map(|(&cargo, &supply)| cargo.checked_add(supply))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(fail)?;
        let mut age = crate::spoilage::Ages::default();
        if has_age {
            let mut home = place.clone();
            let locks =
                crate::contracts::PlaceEstateLocks::snapshot(&home, &self.input.state.contracts)
                    .ok_or_else(fail)?;
            let prices = home.prices_milli.clone();
            let cultures = &self.input.state.culture_goods;
            let latitude = self.input.home_snapshot.latitude_e4;
            let mut store = crate::food_lots::FoodStore::now(
                rules, &home, &locks, &prices, cultures, latitude,
            )?;
            trade::take(
                rules,
                &mut home,
                &prices,
                self.input.pop,
                &needs,
                &vec![0; rules.herd_species.len()],
                &locks,
                &vec![0; rules.goods.len()],
                &mut age,
                false,
                &mut store,
            )?;
        }
        let out_ticks = ticks_of(&timing.out.hours(timing.paces.0)).ok_or_else(fail)?;
        let first = self.input.now.saturating_add(1);
        let arrival = first.saturating_add(out_ticks).saturating_sub(1);
        let day = arrival / 24;
        let noon_day = if arrival % 24 <= 11 {
            day
        } else {
            day.saturating_add(1)
        };
        let market_noon = noon_day.saturating_mul(24).saturating_add(12);
        let first_day = first - first % 24;
        let first_noon = if first % 24 <= 12 {
            first_day + 12
        } else {
            first_day + 36
        };
        let passes = if market_noon >= first_noon {
            (market_noon - 12) / 24 - (first_noon - 12) / 24 + 1
        } else {
            0
        };
        let mut forecast_age = crate::spoilage::Ages::default();
        let cargo = plan
            .cargo
            .iter()
            .enumerate()
            .map(|(good, &units)| {
                if units == 0 {
                    return Ok(0);
                }
                let key = u32::try_from(good).map_err(|_| fail())?;
                // Goods not yet gathered are forecast purchases and begin with zero age.
                let cargo_age = crate::spoilage::moved_remainder(needs[good], age.get(key), units)
                    .ok_or_else(fail)?;
                let (remaining, remainder) = crate::spoilage::forecast_survivors(
                    units,
                    cargo_age,
                    rules.goods[good].spoil_ppm,
                    passes,
                )
                .ok_or_else(fail)?;
                forecast_age.set(key, remainder);
                Ok(remaining)
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        Ok((cargo, forecast_age))
    }

    /// Pack the balances surviving the stay, keeping bought goods ahead of unsold cargo.
    #[cfg(test)]
    #[expect(
        clippy::too_many_arguments,
        reason = "The forecast keeps gross receipts and both surviving holdings separate."
    )]
    pub(super) fn departure_load(
        &self,
        vehicles: &[ExpeditionVehicle],
        plan: &Plan,
        outbound: &[u64],
        outbound_age: &crate::spoilage::Ages,
        sold: &[u64],
        receipts: &[u64],
        noons: u64,
    ) -> Result<Option<Departure>, DataError> {
        let people = plan
            .people
            .iter()
            .fold(0_u64, |sum, (_, count)| sum.saturating_add(*count));
        let none_sold = vec![0; self.rules().goods.len()];
        self.departure_load_parts(
            vehicles,
            people,
            &plan.back,
            &plan.supplies,
            outbound,
            outbound_age,
            sold,
            receipts,
            noons,
            &none_sold,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The forecast keeps gross receipts and both surviving holdings separate."
    )]
    fn departure_load_parts(
        &self,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        back: &[Leg],
        supplies: &[u64],
        outbound: &[u64],
        outbound_age: &crate::spoilage::Ages,
        sold: &[u64],
        receipts: &[u64],
        noons: u64,
        none_sold: &[u64],
    ) -> Result<Option<Departure>, DataError> {
        let rules = self.rules();
        let fail = || missing_data("trade.look.spoilage".into(), "invalid market projection");
        let mut bought = Vec::with_capacity(rules.goods.len());
        let mut unsold = Vec::with_capacity(rules.goods.len());
        let mut unsold_age = crate::spoilage::Ages::default();
        for good in 0..rules.goods.len() {
            let rate = rules.goods[good].spoil_ppm;
            bought.push(
                crate::spoilage::forecast_market_receipts(receipts[good], rate, noons, 0)
                    .ok_or_else(fail)?
                    .0,
            );
            let key = u32::try_from(good).map_err(|_| fail())?;
            let Some((remaining, age)) = crate::spoilage::forecast_market_payment(
                outbound[good],
                outbound_age.get(key),
                sold[good],
                rate,
                noons,
            ) else {
                return Ok(None);
            };
            unsold.push(remaining);
            unsold_age.set(key, age);
        }
        let loaded = self.pack_return_parts(
            vehicles, people, back, supplies, &bought, &unsold, none_sold,
        );
        Ok(Some((loaded, unsold, unsold_age, bought)))
    }

    /// Forecasts the destination's funded demand and day prices without playing out the swap.
    #[cfg(test)]
    pub(super) fn exchange(
        &self,
        vehicles: &[ExpeditionVehicle],
        plan: &Plan,
        forecast_cargo: &[u64],
    ) -> Exchanged {
        let supplies: Vec<_> = self
            .input
            .rules
            .goods
            .iter()
            .map(|good| (crate::budget::Supplies::of(good), good.base_price))
            .collect();
        let mut rows = Vec::new();
        let people = plan
            .people
            .iter()
            .fold(0_u64, |sum, (_, count)| sum.saturating_add(*count));
        self.exchange_with_scratch_parts(
            vehicles,
            people,
            &plan.back,
            &plan.wanted,
            &plan.supplies,
            forecast_cargo,
            &supplies,
            &mut rows,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Borrowed plan slices avoid cloning a temporary Plan on every convergence round."
    )]
    fn exchange_with_scratch_parts(
        &self,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        back: &[Leg],
        wanted: &[u64],
        plan_supplies: &[u64],
        forecast_cargo: &[u64],
        supplies: &[(crate::budget::Supplies, u64)],
        rows: &mut Vec<Vec<crate::budget::Want>>,
    ) -> Exchanged {
        let other = &self.input.state.places[self.destination];
        let prices = &other.prices_milli;
        rows.resize_with(self.orders.len(), Vec::new);
        rows.truncate(self.orders.len());
        for (dst, src) in rows.iter_mut().zip(self.orders) {
            dst.clone_from(src);
        }
        let allocated = forecast::allocate_for_classes(rows, forecast_cargo, prices, supplies);
        let weights = self.share_weights(
            wanted
                .iter()
                .enumerate()
                .filter(|(good, amount)| {
                    **amount > 0 && self.offer[*good] > u128::from(self.spoken[*good])
                })
                .map(|(good, _)| {
                    let deficit = self
                        .input
                        .wants
                        .iter()
                        .find(|want| want.good == good)
                        .map_or(self.input.view.deficit[good], |want| want.deficit);
                    (good, deficit)
                }),
        );
        let received = forecast::purchases(
            wanted,
            self.offer,
            self.spoken,
            &weights,
            &allocated,
            prices,
        );
        let received_worth = received
            .iter()
            .zip(prices)
            .fold(0_u128, |sum, (amount, price)| {
                sum.saturating_add(u128::from(*amount) * u128::from(*price))
            });
        let given = forecast::payment(&allocated, forecast_cargo, prices, received_worth);
        let loaded = self.pack_return_parts(
            vehicles,
            people,
            back,
            plan_supplies,
            &received,
            forecast_cargo,
            &given,
        );
        (received, loaded, given)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Return packing borrows the plan's legs and supplies directly."
    )]
    fn pack_return_parts(
        &self,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        back: &[Leg],
        supplies: &[u64],
        received: &[u64],
        cargo: &[u64],
        given: &[u64],
    ) -> Vec<u64> {
        let rules = self.rules();
        let prices = &self.input.state.places[self.destination].prices_milli;
        pack_return(
            rules, vehicles, people, back, supplies, prices, received, cargo, given, assign_leg,
        )
    }
}
