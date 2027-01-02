//! Canonical encodings and state transitions on active expeditions.

use super::{
    Assigned, BTreeMap, Canonical, CanonicalError, DataError, Delays, ExactRatio, Expedition,
    ExpeditionVehicle, Group, Hours, Leg, Limiter, Mode, Phase, Plan, Reader, Rules, Speed, Term,
    advance, assign_after_losses, assign_leg, assign_market_load, decode_ratio, encode_length,
    encode_ratio, gate_open, missing_data, pace_of, vehicle_pace, whole,
};

impl Canonical for Mode {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        u8::from(*self == Self::Water).encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Land),
            1 => Ok(Self::Water),
            tag => Err(CanonicalError::BadTag { ty: "Mode", tag }),
        }
    }
}

impl Canonical for Speed {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Plain(speed) => {
                0_u8.encode(out)?;
                speed.encode(out)
            }
            Self::Road {
                path,
                road,
                condition,
            } => {
                1_u8.encode(out)?;
                path.encode(out)?;
                road.encode(out)?;
                condition.encode(out)
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Plain(u64::decode(input)?)),
            1 => Ok(Self::Road {
                path: u64::decode(input)?,
                road: u64::decode(input)?,
                condition: u16::decode(input)?,
            }),
            tag => Err(CanonicalError::BadTag { ty: "Speed", tag }),
        }
    }
}

impl Canonical for Delays {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Along => 0_u8,
            Self::AtStart => 1,
            Self::AtEnd => 2,
        }
        .encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Along),
            1 => Ok(Self::AtStart),
            2 => Ok(Self::AtEnd),
            tag => Err(CanonicalError::BadTag { ty: "Delays", tag }),
        }
    }
}

impl Canonical for Leg {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.mode.encode(out)?;
        encode_length(self.terms.len(), out)?;
        for term in &self.terms {
            encode_ratio(&term.work, out)?;
            term.speed.encode(out)?;
        }
        encode_ratio(&self.fixed, out)?;
        self.delays.encode(out)?;
        for part in self.key {
            part.encode(out)?;
        }
        encode_length(self.path.len(), out)?;
        for [x, y] in &self.path {
            x.encode(out)?;
            y.encode(out)?;
        }
        self.along.encode(out)?;
        match self.tide {
            None => 0_u8.encode(out),
            Some([latitude, longitude]) => {
                1_u8.encode(out)?;
                latitude.encode(out)?;
                longitude.encode(out)
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mode = Mode::decode(input)?;
        let count = input.length()?;
        let mut terms = Vec::with_capacity(count.min(input.remaining()));
        for _ in 0..count {
            terms.push(Term {
                work: decode_ratio(input)?,
                speed: Speed::decode(input)?,
            });
        }
        let fixed = decode_ratio(input)?;
        let delays = Delays::decode(input)?;
        let mut key = [0_u64; 4];
        for part in &mut key {
            *part = u64::decode(input)?;
        }
        let points = input.length()?;
        let mut path = Vec::with_capacity(points.min(input.remaining()));
        for _ in 0..points {
            path.push([i64::decode(input)?, i64::decode(input)?]);
        }
        let along = Vec::<u64>::decode(input)?;
        let tide = match u8::decode(input)? {
            0 => None,
            1 => Some([i32::decode(input)?, i32::decode(input)?]),
            tag => {
                return Err(CanonicalError::BadTag {
                    ty: "Leg tide",
                    tag,
                });
            }
        };
        Ok(Self {
            mode,
            terms,
            fixed,
            delays,
            key,
            path,
            along,
            tide,
        })
    }
}

impl Canonical for Plan {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.destination.encode(out)?;
        self.out.encode(out)?;
        self.back.encode(out)?;
        self.vehicles.encode(out)?;
        encode_length(self.people.len(), out)?;
        for (pop, count) in &self.people {
            pop.encode(out)?;
            count.encode(out)?;
        }
        self.cargo.encode(out)?;
        self.wanted.encode(out)?;
        self.market_days.encode(out)?;
        self.back_load
            .as_ref()
            .unwrap_or(&self.wanted)
            .encode(out)?;
        self.supplies.encode(out)?;
        self.planning_food.encode(out)?;
        self.planned_food_kcal.encode(out)?;
        match self.arrival {
            Some([x, y]) => {
                true.encode(out)?;
                x.encode(out)?;
                y.encode(out)
            }
            None => false.encode(out),
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let destination = u32::decode(input)?;
        let out = Vec::<Leg>::decode(input)?;
        let back = Vec::<Leg>::decode(input)?;
        let vehicles = Vec::<u64>::decode(input)?;
        let count = input.length()?;
        let mut people = Vec::with_capacity(count.min(input.remaining()));
        for _ in 0..count {
            people.push((u32::decode(input)?, u64::decode(input)?));
        }
        Ok(Self {
            destination,
            out,
            back,
            vehicles,
            people,
            cargo: Vec::<u64>::decode(input)?,
            wanted: Vec::<u64>::decode(input)?,
            market_days: u16::decode(input)?,
            back_load: Some(Vec::<u64>::decode(input)?),
            supplies: Vec::<u64>::decode(input)?,
            planning_food: crate::food_expedition::FoodRoster::decode(input)?,
            planned_food_kcal: u128::decode(input)?,
            arrival: if bool::decode(input)? {
                Some([i64::decode(input)?, i64::decode(input)?])
            } else {
                None
            },
        })
    }
}

impl Canonical for Phase {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Outbound => 0_u8,
            Self::Waiting => 1,
            Self::Homeward => 2,
        }
        .encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Outbound),
            1 => Ok(Self::Waiting),
            2 => Ok(Self::Homeward),
            tag => Err(CanonicalError::BadTag { ty: "Phase", tag }),
        }
    }
}

impl Canonical for Limiter {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Vehicle(kind) => {
                0_u8.encode(out)?;
                kind.encode(out)
            }
            Self::Species(species) => {
                1_u8.encode(out)?;
                species.encode(out)
            }
            Self::Walkers => 2_u8.encode(out),
            Self::Nothing => 3_u8.encode(out),
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Vehicle(u32::decode(input)?)),
            1 => Ok(Self::Species(u32::decode(input)?)),
            2 => Ok(Self::Walkers),
            3 => Ok(Self::Nothing),
            tag => Err(CanonicalError::BadTag { ty: "Limiter", tag }),
        }
    }
}

impl Canonical for Expedition {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.trader.encode(out)?;
        self.plan.encode(out)?;
        encode_length(self.groups.len(), out)?;
        for group in &self.groups {
            group.pop.encode(out)?;
            group.count.encode(out)?;
            encode_length(group.by_building.len(), out)?;
            for (building, count) in &group.by_building {
                building.encode(out)?;
                count.encode(out)?;
            }
            group.rows.encode(out)?;
            encode_length(group.paid.len(), out)?;
            for (good, units) in &group.paid {
                good.encode(out)?;
                units.encode(out)?;
            }
        }
        encode_length(self.vehicles.len(), out)?;
        for vehicle in &self.vehicles {
            vehicle.number.encode(out)?;
            vehicle.kind.encode(out)?;
            encode_ratio(&vehicle.worn_hours, out)?;
        }
        self.cargo.encode(out)?;
        self.cargo_spoilage.encode(out)?;
        self.fleece.encode(out)?;
        self.conditions.encode(out)?;
        self.received.encode(out)?;
        self.received_live.encode(out)?;
        self.received_spoilage.encode(out)?;
        self.sold.encode(out)?;
        self.homeward_load.encode(out)?;
        self.market_packed_cargo.encode(out)?;
        self.market_packed_supplies.encode(out)?;
        self.market_appended.encode(out)?;
        self.market_departure_bought.encode(out)?;
        self.market_departure_supplies.encode(out)?;
        self.received_fleece.encode(out)?;
        self.received_conditions.encode(out)?;
        self.supplies.encode(out)?;
        self.food.encode(out)?;
        self.gone.encode(out)?;
        self.fed.encode(out)?;
        self.phase.encode(out)?;
        self.traded.encode(out)?;
        self.leg.encode(out)?;
        encode_ratio(&self.done, out)?;
        self.pace_pm.encode(out)?;
        self.limiter.encode(out)?;
        self.reckoned.encode(out)?;
        self.reckoned_cargo.encode(out)?;
        self.reckoned_mode.encode(out)?;
        self.left.encode(out)?;
        self.arrived.encode(out)?;
        self.daily.encode(out)?;
        self.loaded.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let number = u64::decode(input)?;
        let trader = u32::decode(input)?;
        let plan = Plan::decode(input)?;
        let count = input.length()?;
        let mut groups = Vec::with_capacity(count.min(input.remaining()));
        for _ in 0..count {
            let pop = u32::decode(input)?;
            let people = u64::decode(input)?;
            let buildings = input.length()?;
            let mut by_building = Vec::with_capacity(buildings.min(input.remaining()));
            for _ in 0..buildings {
                by_building.push((u32::decode(input)?, u64::decode(input)?));
            }
            let rows = Vec::<crate::away::AwayRow>::decode(input)?;
            let paid_len = input.length()?;
            let mut paid = Vec::with_capacity(paid_len.min(input.remaining()));
            for _ in 0..paid_len {
                paid.push((u32::decode(input)?, u64::decode(input)?));
            }
            groups.push(Group {
                pop,
                count: people,
                by_building,
                rows,
                paid,
            });
        }
        let count = input.length()?;
        let mut vehicles = Vec::with_capacity(count.min(input.remaining()));
        for _ in 0..count {
            vehicles.push(ExpeditionVehicle {
                number: u64::decode(input)?,
                kind: u32::decode(input)?,
                worn_hours: decode_ratio(input)?,
            });
        }
        Ok(Self {
            number,
            trader,
            plan,
            groups,
            vehicles,
            cargo: Vec::<u64>::decode(input)?,
            cargo_spoilage: crate::spoilage::Ages::decode(input)?,
            fleece: BTreeMap::decode(input)?,
            conditions: crate::herd_condition::Conditions::decode(input)?,
            received: Vec::<u64>::decode(input)?,
            received_live: Vec::<u64>::decode(input)?,
            received_spoilage: crate::spoilage::Ages::decode(input)?,
            sold: Vec::<u64>::decode(input)?,
            homeward_load: Vec::<u64>::decode(input)?,
            market_packed_cargo: Vec::<u64>::decode(input)?,
            market_packed_supplies: Vec::<u64>::decode(input)?,
            market_appended: Vec::<u64>::decode(input)?,
            market_departure_bought: Vec::<u64>::decode(input)?,
            market_departure_supplies: Vec::<u64>::decode(input)?,
            received_fleece: BTreeMap::decode(input)?,
            received_conditions: crate::herd_condition::Conditions::decode(input)?,
            supplies: Vec::<u64>::decode(input)?,
            food: crate::food_expedition::FoodRoster::decode(input)?,
            gone: bool::decode(input)?,
            fed: Option::<u64>::decode(input)?,
            phase: Phase::decode(input)?,
            traded: bool::decode(input)?,
            leg: u32::decode(input)?,
            done: decode_ratio(input)?,
            pace_pm: u32::decode(input)?,
            limiter: Limiter::decode(input)?,
            reckoned: Vec::<u64>::decode(input)?,
            reckoned_cargo: Vec::<u64>::decode(input)?,
            reckoned_mode: Mode::decode(input)?,
            left: u64::decode(input)?,
            arrived: Option::<u64>::decode(input)?,
            daily: bool::decode(input)?,
            loaded: Vec::<u64>::decode(input)?,
        })
    }
}

/// The most hours a forecast walks, 30 days: a plan may be as long as the calendar, and each snapshot forecasts every trip.
const MOST_FORECAST_STEPS: u64 = 720;

/// Cached per-mode forecast paces (`Mode::Land` and `Mode::Water`) for one immutable expedition snapshot.
#[derive(Default)]
struct ModePaceCache([Option<u32>; 2]);

impl ModePaceCache {
    const fn slot(mode: Mode) -> usize {
        match mode {
            Mode::Land => 0,
            Mode::Water => 1,
        }
    }

    fn seed(&mut self, mode: Mode, pace: u32) {
        self.0[Self::slot(mode)] = Some(pace);
    }

    fn pace_for(&mut self, trip: &Expedition, rules: &Rules, index: usize) -> Option<u32> {
        if index == trip.leg as usize {
            return Some(trip.pace_pm);
        }
        let mode = trip.way().get(index)?.mode;
        let slot = Self::slot(mode);
        if let Some(pace) = self.0[slot] {
            return Some(pace);
        }
        let pace = trip.reckon(rules, mode)?.0;
        self.0[slot] = Some(pace);
        Some(pace)
    }
}

/// Combined panel assignment, paces, map vehicle, and travel forecast computed from one shared
/// assignment and mode-pace cache without redundant cargo packing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelMetrics {
    /// Current leg assignment matching [`Expedition::assignment`].
    pub assignment: Assigned,
    /// Moving vehicle paces matching [`Expedition::vehicle_paces`].
    pub vehicle_paces: Vec<u32>,
    /// Slowest moving vehicle kind matching [`Expedition::map_vehicle`].
    pub map_vehicle: Option<u32>,
    /// Remaining steps matching [`Expedition::remaining_steps`].
    pub remaining: u64,
    /// Homeward hours behind matching [`Expedition::hours_behind`] (or `0` when not homeward).
    pub behind: u64,
}

impl Expedition {
    /// Remaining travel time on the current way at the present load and supply state.
    /// Future consumption may change the pace, so this is a forecast rather than a promise.
    #[must_use]
    pub fn remaining_hours(&self, rules: &Rules) -> Option<Hours> {
        let mut cache = ModePaceCache::default();
        self.remaining_hours_cached(rules, &mut cache)
    }

    fn remaining_hours_cached(&self, rules: &Rules, cache: &mut ModePaceCache) -> Option<Hours> {
        if self.phase == Phase::Waiting {
            return Some(whole(0));
        }
        if self.way().is_empty() {
            return Some(whole(1));
        }
        let start = self.leg as usize;
        self.way()
            .iter()
            .enumerate()
            .skip(start)
            .try_fold(whole(0), |sum, (index, leg)| {
                let pace = cache.pace_for(self, rules, index)?;
                Some(
                    sum + if index == start {
                        leg.hours_left(&self.done, pace)
                    } else {
                        leg.hours(pace)
                    },
                )
            })
    }

    /// How many hourly steps still end its way, the first of them the step of the hour `first`, at the paces of [`Self::remaining_hours`].
    ///
    /// They are those hours rounded up, unless a tidal leg is still to be entered. Planning counts such a leg at the worst wait the tide
    /// can give, so the coming hours are then walked by the rule of the hourly step, each with its own tide: for as many steps as
    /// planning counts and a day more for each such leg, and never more than 720 (30 days). A trip not at its end by then is
    /// given the hours planning counts.
    #[must_use]
    pub fn remaining_steps(&self, rules: &Rules, first: u64) -> Option<u64> {
        let mut cache = ModePaceCache::default();
        self.remaining_steps_cached(rules, first, &mut cache)
    }

    fn remaining_steps_cached(
        &self,
        rules: &Rules,
        first: u64,
        cache: &mut ModePaceCache,
    ) -> Option<u64> {
        let planned = u64::try_from(
            self.remaining_hours_cached(rules, cache)?
                .ceil()
                .to_integer(),
        )
        .unwrap_or(u64::MAX);
        let legs = self.way();
        let start = self.leg as usize;
        let mut done = self.done.clone();
        let gates = (start..legs.len())
            .filter(|&index| legs[index].tide.is_some() && (index > start || done == whole(0)))
            .count();
        if gates == 0 {
            return Some(planned);
        }
        let paces = (start..legs.len())
            .map(|index| cache.pace_for(self, rules, index))
            .collect::<Option<Vec<_>>>()?;
        let most = planned
            .saturating_add(24 * gates as u64)
            .min(MOST_FORECAST_STEPS);
        let mut leg = start;
        let ended = (0..most).find(|step| {
            advance(
                legs,
                &mut leg,
                &mut done,
                whole(1),
                |index| paces[index - start],
                |_, _| {},
                |gated| gate_open(rules, gated, first.saturating_add(*step)),
            )
        });
        Some(ended.map_or(planned, |step| step + 1))
    }

    /// How many hours of its way are behind it, at the paces of [`Self::remaining_hours`]: the whole way's less those ahead, each rounded
    /// up, and neither with the wait of a tidal leg.
    #[must_use]
    pub fn hours_behind(&self, rules: &Rules) -> Option<u64> {
        let mut cache = ModePaceCache::default();
        self.hours_behind_cached(rules, &mut cache)
    }

    fn hours_behind_cached(&self, rules: &Rules, cache: &mut ModePaceCache) -> Option<u64> {
        let current = self.leg as usize;
        let (mut way, mut ahead) = (whole(0), whole(0));
        for (index, leg) in self.way().iter().enumerate() {
            let pace = cache.pace_for(self, rules, index)?;
            // A tidal leg without its wait is what is left of it once it is entered.
            let entered = if leg.tide.is_some() {
                leg.entry()
            } else {
                whole(0)
            };
            way += leg.hours_left(&entered, pace);
            if index >= current {
                let done = if index == current {
                    self.done.clone().max(entered)
                } else {
                    entered
                };
                ahead += leg.hours_left(&done, pace);
            }
        }
        u64::try_from((way.ceil() - ahead.ceil()).to_integer()).ok()
    }

    /// Compute the panel assignment, moving vehicle paces, map vehicle kind, and travel forecast in
    /// one pass while sharing the current-mode assignment and per-mode forecast pace cache.
    #[must_use]
    pub fn panel_metrics(&self, rules: &Rules, now: u64) -> Option<PanelMetrics> {
        let assignment = self.assignment(rules)?;
        let vehicle_paces = assignment
            .moving
            .iter()
            .map(|(index, crew, weight)| {
                let kind = rules
                    .vehicles
                    .get(self.vehicles.get(*index)?.kind as usize)?;
                Some(vehicle_pace(
                    rules,
                    kind,
                    self.reckoned_mode,
                    *crew,
                    *weight,
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let mut mode_paces = ModePaceCache::default();
        let current_mode_pace = pace_of(
            rules,
            &self.vehicles,
            &assignment,
            self.reckoned_mode,
            self.gone,
            self.vehicles.is_empty(),
        )
        .0;
        mode_paces.seed(self.reckoned_mode, current_mode_pace);
        let remaining =
            self.remaining_steps_cached(rules, now + u64::from(self.left == now), &mut mode_paces)?;
        let behind = if self.phase == Phase::Homeward {
            self.hours_behind_cached(rules, &mut mode_paces)?
        } else {
            0
        };
        let map_vehicle = if self.reckoned_cargo == self.cargo && self.reckoned == self.supplies {
            assignment
                .moving
                .iter()
                .zip(&vehicle_paces)
                .filter_map(|((index, _, _), &pace)| {
                    let vehicle = self.vehicles.get(*index)?;
                    Some((pace, vehicle.kind, vehicle.number))
                })
                .min()
                .map(|(_, kind, _)| kind)
        } else {
            self.map_vehicle(rules)
        };
        Some(PanelMetrics {
            assignment,
            vehicle_paces,
            map_vehicle,
            remaining,
            behind,
        })
    }

    /// The cargo as it was packed for the way that the trip is on.
    #[must_use]
    pub fn packed_cargo(&self) -> &[u64] {
        if self.phase == Phase::Homeward {
            &self.homeward_load
        } else {
            &self.plan.cargo
        }
    }

    /// How the given cargo and supplies lie on the vehicles, or `None` where they do not fit.
    #[must_use]
    pub fn assignment_for(
        &self,
        rules: &Rules,
        cargo: &[u64],
        supplies: &[u64],
        mode: Mode,
    ) -> Option<Assigned> {
        if self.phase == Phase::Homeward {
            assign_market_load(
                rules,
                &self.vehicles,
                self.people(),
                &self.market_packed_cargo,
                &self.market_appended,
                cargo,
                &self.loaded,
                supplies,
                Some((
                    &self.market_departure_bought,
                    &self.market_departure_supplies,
                )),
                mode,
            )
        } else {
            assign_after_losses(
                rules,
                &self.vehicles,
                self.people(),
                &self.plan.cargo,
                cargo,
                &self.loaded,
                supplies,
                mode,
            )
        }
    }

    /// Notes what was bought, as it was packed for the way home.
    pub fn commit_market_packing(&mut self, bought: &[u64]) {
        self.market_packed_cargo = bought.to_vec();
        self.market_packed_supplies.clone_from(&self.supplies);
        self.market_appended.fill(0);
    }

    /// Whether the vehicles can carry home what was `bought` with what was `appended`, on every way that the road home takes.
    #[must_use]
    pub fn assigns_home_appending(&self, rules: &Rules, bought: &[u64], appended: &[u64]) -> bool {
        let Some(cargo) = bought
            .iter()
            .zip(appended)
            .map(|(a, b)| a.checked_add(*b))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        [Mode::Land, Mode::Water]
            .into_iter()
            .filter(|mode| self.plan.back.iter().any(|leg| leg.mode == *mode))
            .all(|mode| {
                assign_market_load(
                    rules,
                    &self.vehicles,
                    self.people(),
                    &self.market_packed_cargo,
                    appended,
                    &cargo,
                    &self.market_packed_supplies,
                    &self.supplies,
                    None,
                    mode,
                )
                .is_some()
            })
    }

    /// The current leg's assignment with supplies consumed since loading removed from their original carriers.
    /// Load entries follow moving-vehicle order, or pack order on foot. Returns `None` for an invalid assignment.
    #[must_use]
    pub fn assignment(&self, rules: &Rules) -> Option<Assigned> {
        self.assignment_for(rules, &self.cargo, &self.supplies, self.reckoned_mode)
    }

    /// Each moving vehicle's current pace, in assignment order, before the supplies penalty.
    #[must_use]
    pub fn vehicle_paces(&self, rules: &Rules) -> Option<Vec<u32>> {
        let assignment = self.assignment(rules)?;
        assignment
            .moving
            .iter()
            .map(|(index, crew, weight)| {
                let kind = rules
                    .vehicles
                    .get(self.vehicles.get(*index)?.kind as usize)?;
                Some(vehicle_pace(
                    rules,
                    kind,
                    self.reckoned_mode,
                    *crew,
                    *weight,
                ))
            })
            .collect()
    }

    /// The slowest moving vehicle's kind for the map chip, with ties in kind and vehicle-number order.
    /// Returns `None` when the party travels on foot or its saved assignment is invalid.
    #[must_use]
    pub fn map_vehicle(&self, rules: &Rules) -> Option<u32> {
        let mode = self.reckoned_mode;
        let assigned = self.assignment_for(rules, &self.reckoned_cargo, &self.reckoned, mode)?;
        assigned
            .moving
            .iter()
            .filter_map(|(index, crew, weight)| {
                let vehicle = self.vehicles.get(*index)?;
                let kind = rules.vehicles.get(vehicle.kind as usize)?;
                Some((
                    vehicle_pace(rules, kind, mode, *crew, *weight),
                    vehicle.kind,
                    vehicle.number,
                ))
            })
            .min()
            .map(|(_, kind, _)| kind)
    }

    /// How many people go with it.
    #[must_use]
    pub fn people(&self) -> u64 {
        self.groups
            .iter()
            .fold(0_u64, |sum, group| sum.saturating_add(group.count))
    }

    /// The legs of the way it is on.
    #[must_use]
    pub fn way(&self) -> &[Leg] {
        match self.phase {
            Phase::Homeward => &self.plan.back,
            Phase::Outbound | Phase::Waiting => &self.plan.out,
        }
    }

    /// Where it is, in fixed-point map units: on the frozen path of the leg it is on, the point its movement has brought it to (which
    /// does not depend on the pace it holds); at the end of the way out while it waits at the destination, and there too when the way
    /// out has no leg. `None` where the data has no point (a leg with no path), and on the way home with no leg.
    #[must_use]
    pub fn position(&self) -> Option<(Hours, Hours)> {
        let arrival = || {
            self.plan
                .arrival
                .map(|[x, y]| (ExactRatio::from(x), ExactRatio::from(y)))
        };
        match self.phase {
            Phase::Waiting => self
                .plan
                .out
                .last()
                .and_then(|leg| leg.position(&whole(1)))
                .or_else(arrival),
            _ => match self.way().get(self.leg as usize) {
                Some(leg) => leg.position(&self.done),
                None if self.phase == Phase::Outbound => arrival(),
                None => None,
            },
        }
    }

    /// Whether the load it would carry home still makes every leg of the way back with these vehicles and people (11b.3 rule 9): at
    /// most the two kinds of leg need to be tried, since a leg's assignment depends only on what moves it.
    #[must_use]
    pub fn assigns_home(&self, rules: &Rules, cargo: &[u64]) -> bool {
        let people = self.people();
        [Mode::Land, Mode::Water]
            .into_iter()
            .filter(|mode| self.plan.back.iter().any(|leg| leg.mode == *mode))
            .all(|mode| {
                assign_leg(rules, &self.vehicles, people, cargo, &self.supplies, mode).is_some()
            })
    }

    /// Its pace on a leg of the given kind with what it holds now (11b.3 rule 7), or `None` if the leg cannot be made.
    fn reckon(&self, rules: &Rules, mode: Mode) -> Option<(u32, Limiter)> {
        self.reckon_with(rules, mode, &self.supplies, &self.cargo)
    }

    /// Its pace on a leg of the given kind were `left` the supplies aboard: the one reckoning the simulation makes when it fixes a pace
    /// and the saved-state check makes to see that the pace held is one the simulation gave.
    #[must_use]
    pub fn reckon_with(
        &self,
        rules: &Rules,
        mode: Mode,
        left: &[u64],
        cargo: &[u64],
    ) -> Option<(u32, Limiter)> {
        let assigned = self.assignment_for(rules, cargo, left, mode)?;
        Some(pace_of(
            rules,
            &self.vehicles,
            &assigned,
            mode,
            self.gone,
            self.vehicles.is_empty(),
        ))
    }

    /// Whether no kcal remains in supplies or the opened pantry.
    fn out_of_food(&self, rules: &Rules) -> bool {
        self.food.pantry_kcal.iter().all(|&amount| amount == 0)
            && !rules
                .goods
                .iter()
                .zip(&self.supplies)
                .any(|(good, units)| good.kcal > 0 && *units > 0)
    }

    /// Whether the people have eaten once and have nothing left to eat.
    #[must_use]
    pub fn gone_by_feeding(&self, rules: &Rules) -> bool {
        self.fed.is_some() && !self.food.cells.is_empty() && self.out_of_food(rules)
    }

    /// Recompute exhaustion and pace after food is eaten or spoils.
    pub(crate) fn refresh_food_pace(&mut self, rules: &Rules) -> Result<(), DataError> {
        if !self.gone && self.gone_by_feeding(rules) {
            self.gone = true;
            if self.phase != Phase::Waiting {
                self.set_pace(rules)?;
            }
        }
        Ok(())
    }

    /// Fixes its pace for the leg it is on, when it leaves home, starts back or runs out of supplies.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn set_pace(&mut self, rules: &Rules) -> Result<(), DataError> {
        let mode = self
            .way()
            .get(self.leg as usize)
            .map_or(Mode::Land, |leg| leg.mode);
        match self.reckon(rules, mode) {
            Some((pace, limiter)) => {
                self.pace_pm = pace;
                self.limiter = limiter;
                self.reckoned.clone_from(&self.supplies);
                self.reckoned_cargo.clone_from(&self.cargo);
                self.reckoned_mode = mode;
                Ok(())
            }
            // A way of no legs needs no pace: it arrives in its first hour.
            None if self.way().is_empty() => {
                self.pace_pm = rules.expedition.walking_pace_pm;
                self.limiter = Limiter::Nothing;
                self.reckoned.clone_from(&self.supplies);
                self.reckoned_cargo.clone_from(&self.cargo);
                self.reckoned_mode = mode;
                Ok(())
            }
            None => Err(missing_data(
                format!("expeditions.{}", self.number),
                "a leg cannot be made with what the expedition holds",
            )),
        }
    }

    /// Turns it round at its destination: it goes back along the way home from its first leg, at the pace of the return load.
    ///
    /// # Errors
    /// Returns an error for a road home that the rules do not allow.
    pub fn start_back(&mut self, rules: &Rules) -> Result<(), DataError> {
        self.phase = Phase::Homeward;
        self.homeward_load.clone_from(&self.cargo);
        self.leg = 0;
        self.done = whole(0);
        self.loaded.clone_from(&self.market_packed_supplies);
        self.set_pace(rules)
    }
}

#[cfg(test)]
mod panel_metrics_tests {
    use super::super::{Delays, Speed, Term, ratio};
    use super::*;

    fn make_leg(mode: Mode, tide: Option<[i32; 2]>, distance: u64) -> Leg {
        Leg {
            tide,
            mode,
            terms: vec![Term {
                work: whole(distance),
                speed: Speed::Plain(3000),
            }],
            fixed: if tide.is_some() { whole(6) } else { whole(0) },
            delays: if tide.is_some() {
                Delays::AtStart
            } else {
                Delays::Along
            },
            key: [0; 4],
            path: vec![[0, 0], [100, 100]],
            along: Vec::new(),
        }
    }

    fn make_test_trip(
        rules: &Rules,
        oats: usize,
        out_legs: Vec<Leg>,
        back_legs: Vec<Leg>,
        vehicle_kind: Option<u32>,
        people: u64,
    ) -> Expedition {
        let goods = rules.goods.len();
        let mut cargo = vec![0; goods];
        let mut supplies = vec![0; goods];
        cargo[oats] = 1;
        supplies[oats] = 1;
        let initial_mode = out_legs[0].mode;
        let vehicles = vehicle_kind
            .map(|kind| {
                vec![ExpeditionVehicle {
                    number: 1,
                    kind,
                    worn_hours: whole(0),
                }]
            })
            .unwrap_or_default();
        let plan_vehicles = if vehicles.is_empty() {
            Vec::new()
        } else {
            vec![0]
        };
        let mut trip = Expedition {
            number: 7,
            trader: 0,
            plan: Plan {
                market_days: 1,
                back_load: None,
                destination: 1,
                out: out_legs,
                back: back_legs,
                vehicles: plan_vehicles,
                people: vec![(0, people)],
                cargo: cargo.clone(),
                wanted: vec![0; goods],
                supplies: supplies.clone(),
                arrival: Some([100, 100]),
                planned_food_kcal: 0,
                planning_food: crate::food_expedition::FoodRoster::default(),
            },
            groups: vec![Group {
                pop: 0,
                count: people,
                by_building: Vec::new(),
                rows: Vec::new(),
                paid: Vec::new(),
            }],
            vehicles,
            cargo: cargo.clone(),
            fleece: BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            supplies: supplies.clone(),
            food: crate::food_expedition::FoodRoster::default(),
            gone: false,
            fed: None,
            phase: Phase::Outbound,
            traded: false,
            received: vec![0; goods],
            received_live: vec![0; goods],
            received_spoilage: crate::spoilage::Ages::default(),
            sold: vec![0; goods],
            homeward_load: cargo.clone(),
            market_packed_cargo: cargo.clone(),
            market_packed_supplies: supplies.clone(),
            market_appended: vec![0; goods],
            market_departure_bought: cargo.clone(),
            market_departure_supplies: supplies.clone(),
            received_fleece: BTreeMap::new(),
            received_conditions: crate::herd_condition::Conditions::default(),
            cargo_spoilage: crate::spoilage::Ages::default(),
            leg: 0,
            done: ratio(1, 3),
            pace_pm: 1000,
            limiter: Limiter::Walkers,
            reckoned: supplies.clone(),
            reckoned_cargo: cargo,
            reckoned_mode: initial_mode,
            left: 100,
            arrived: None,
            daily: false,
            loaded: supplies,
        };
        trip.set_pace(rules).unwrap();
        trip
    }

    #[test]
    fn panel_metrics_matches_individual_expedition_queries_across_modes_and_phases() {
        let rules = crate::fixtures::shipped();
        let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
        let land_kind = u32::try_from(
            rules
                .vehicles
                .iter()
                .position(|v| v.land_pace_pm.is_some())
                .unwrap(),
        )
        .unwrap();
        let water_kind = u32::try_from(
            rules
                .vehicles
                .iter()
                .position(|v| v.water.is_some())
                .unwrap(),
        )
        .unwrap();
        let land_people = rules.vehicles[land_kind as usize].crew_full.max(4);
        let water_people = rules.vehicles[water_kind as usize].crew_full.max(4);
        let trips = [
            make_test_trip(
                &rules,
                oats,
                vec![
                    make_leg(Mode::Land, None, 6000),
                    make_leg(Mode::Land, None, 12_000),
                ],
                vec![
                    make_leg(Mode::Land, None, 12_000),
                    make_leg(Mode::Land, None, 6000),
                ],
                Some(land_kind),
                land_people,
            ),
            make_test_trip(
                &rules,
                oats,
                vec![
                    make_leg(Mode::Water, Some([530_000, -60_000]), 9000),
                    make_leg(Mode::Water, None, 6000),
                ],
                vec![
                    make_leg(Mode::Water, None, 6000),
                    make_leg(Mode::Water, Some([530_000, -60_000]), 9000),
                ],
                Some(water_kind),
                water_people,
            ),
            make_test_trip(
                &rules,
                oats,
                vec![
                    make_leg(Mode::Land, None, 6000),
                    make_leg(Mode::Land, None, 9000),
                ],
                vec![
                    make_leg(Mode::Land, None, 9000),
                    make_leg(Mode::Land, None, 6000),
                ],
                None,
                4,
            ),
        ];

        for trip in &trips {
            for (phase, leg, now, mutate_reckoned) in [
                (Phase::Outbound, 0, 100, false),
                (Phase::Outbound, 1, 105, false),
                (Phase::Waiting, 1, 110, false),
                (Phase::Homeward, 0, 120, false),
                (Phase::Homeward, 1, 120, true),
            ] {
                let mut case = trip.clone();
                case.phase = phase;
                case.leg = leg;
                if mutate_reckoned {
                    case.reckoned[oats] = case.supplies[oats].saturating_sub(1);
                }
                let metrics = case.panel_metrics(&rules, now).unwrap();
                assert_eq!(metrics.assignment, case.assignment(&rules).unwrap());
                assert_eq!(metrics.vehicle_paces, case.vehicle_paces(&rules).unwrap());
                assert_eq!(metrics.map_vehicle, case.map_vehicle(&rules));
                assert_eq!(
                    metrics.remaining,
                    case.remaining_steps(&rules, now + u64::from(case.left == now))
                        .unwrap()
                );
                let expected_behind = if case.phase == Phase::Homeward {
                    case.hours_behind(&rules).unwrap()
                } else {
                    0
                };
                assert_eq!(metrics.behind, expected_behind);
            }
        }
    }

    fn uncached_leg_pace(trip: &Expedition, rules: &Rules, index: usize) -> Option<u32> {
        if index == trip.leg as usize {
            return Some(trip.pace_pm);
        }
        let mode = trip.way().get(index)?.mode;
        Some(trip.reckon(rules, mode)?.0)
    }

    fn uncached_remaining_hours(trip: &Expedition, rules: &Rules) -> Option<Hours> {
        if trip.phase == Phase::Waiting {
            return Some(whole(0));
        }
        if trip.way().is_empty() {
            return Some(whole(1));
        }
        let start = trip.leg as usize;
        trip.way()
            .iter()
            .enumerate()
            .skip(start)
            .try_fold(whole(0), |sum, (index, leg)| {
                let pace = uncached_leg_pace(trip, rules, index)?;
                Some(
                    sum + if index == start {
                        leg.hours_left(&trip.done, pace)
                    } else {
                        leg.hours(pace)
                    },
                )
            })
    }

    fn uncached_remaining_steps(trip: &Expedition, rules: &Rules, first: u64) -> Option<u64> {
        let planned = u64::try_from(uncached_remaining_hours(trip, rules)?.ceil().to_integer())
            .unwrap_or(u64::MAX);
        let legs = trip.way();
        let start = trip.leg as usize;
        let mut done = trip.done.clone();
        let gates = (start..legs.len())
            .filter(|&index| legs[index].tide.is_some() && (index > start || done == whole(0)))
            .count();
        if gates == 0 {
            return Some(planned);
        }
        let paces = (start..legs.len())
            .map(|index| uncached_leg_pace(trip, rules, index))
            .collect::<Option<Vec<_>>>()?;
        let most = planned
            .saturating_add(24 * gates as u64)
            .min(MOST_FORECAST_STEPS);
        let mut leg = start;
        let ended = (0..most).find(|step| {
            advance(
                legs,
                &mut leg,
                &mut done,
                whole(1),
                |index| paces[index - start],
                |_, _| {},
                |gated| gate_open(rules, gated, first.saturating_add(*step)),
            )
        });
        Some(ended.map_or(planned, |step| step + 1))
    }

    fn uncached_hours_behind(trip: &Expedition, rules: &Rules) -> Option<u64> {
        let current = trip.leg as usize;
        let (mut way, mut ahead) = (whole(0), whole(0));
        for (index, leg) in trip.way().iter().enumerate() {
            let pace = uncached_leg_pace(trip, rules, index)?;
            let entered = if leg.tide.is_some() {
                leg.entry()
            } else {
                whole(0)
            };
            way += leg.hours_left(&entered, pace);
            if index >= current {
                let done = if index == current {
                    trip.done.clone().max(entered)
                } else {
                    entered
                };
                ahead += leg.hours_left(&done, pace);
            }
        }
        u64::try_from((way.ceil() - ahead.ceil()).to_integer()).ok()
    }

    fn make_mixed_mode_fixture() -> (Rules, usize, Expedition) {
        let mut rules = crate::fixtures::shipped();
        let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
        let ox_idx = rules
            .vehicles
            .iter()
            .position(|v| v.id == "ox_cart")
            .unwrap();
        let currach_idx = rules
            .vehicles
            .iter()
            .position(|v| v.id == "currach")
            .unwrap();
        // Allow ox_cart and currach to carry each other so one route traverses Land and Water
        // with distinct mode paces.
        rules.vehicles[ox_idx].carries_ml = 2_500_000;
        rules.vehicles[ox_idx].carried_ml = Some(2_500_000);
        let ox_kind = u32::try_from(ox_idx).unwrap();
        let currach_kind = u32::try_from(currach_idx).unwrap();
        let people = rules.vehicles[ox_idx]
            .crew_full
            .max(rules.vehicles[currach_idx].crew_full)
            .max(6);

        let mixed_out = vec![
            make_leg(Mode::Land, None, 6000),
            make_leg(Mode::Water, Some([530_000, -60_000]), 9000),
            make_leg(Mode::Land, None, 12_000),
        ];
        let mixed_back = vec![
            make_leg(Mode::Land, None, 12_000),
            make_leg(Mode::Water, Some([530_000, -60_000]), 9000),
            make_leg(Mode::Land, None, 6000),
        ];
        let mut mixed = make_test_trip(&rules, oats, mixed_out, mixed_back, Some(ox_kind), people);
        mixed.vehicles.push(ExpeditionVehicle {
            number: 2,
            kind: currach_kind,
            worn_hours: whole(0),
        });
        mixed.plan.vehicles = vec![0, 1];
        mixed.set_pace(&rules).unwrap();
        (rules, oats, mixed)
    }

    #[test]
    fn mixed_mode_forecasts_match_uncached_per_leg_reckoning() {
        let (rules, oats, mixed) = make_mixed_mode_fixture();

        let land_pace = mixed.reckon(&rules, Mode::Land).unwrap().0;
        let water_pace = mixed.reckon(&rules, Mode::Water).unwrap().0;
        assert_ne!(land_pace, water_pace);

        for (phase, leg, now, mutate_reckoned) in [
            (Phase::Outbound, 0, 100, false),
            (Phase::Outbound, 1, 105, false),
            (Phase::Outbound, 2, 110, false),
            (Phase::Waiting, 2, 115, false),
            (Phase::Homeward, 0, 120, false),
            (Phase::Homeward, 1, 125, true),
            (Phase::Homeward, 2, 130, false),
        ] {
            let mut case = mixed.clone();
            case.phase = phase;
            case.leg = leg;
            case.set_pace(&rules).unwrap();
            if mutate_reckoned {
                case.reckoned[oats] = case.supplies[oats].saturating_sub(1);
            }
            let first = now + u64::from(case.left == now);
            assert_eq!(
                case.remaining_hours(&rules),
                uncached_remaining_hours(&case, &rules)
            );
            assert_eq!(
                case.remaining_steps(&rules, first),
                uncached_remaining_steps(&case, &rules, first)
            );
            assert_eq!(
                case.hours_behind(&rules),
                uncached_hours_behind(&case, &rules)
            );
            let metrics = case.panel_metrics(&rules, now).unwrap();
            assert_eq!(
                metrics.remaining,
                uncached_remaining_steps(&case, &rules, first).unwrap()
            );
            let expected_behind = if case.phase == Phase::Homeward {
                uncached_hours_behind(&case, &rules).unwrap()
            } else {
                0
            };
            assert_eq!(metrics.behind, expected_behind);
        }
    }

    #[test]
    fn consumed_supplies_preserve_held_current_leg_pace_in_forecasts_and_metrics() {
        let (rules, oats, mixed) = make_mixed_mode_fixture();
        // Consuming actual supplies after set_pace changes the fresh pace while keeping the
        // held current-leg pace_pm and saved reckoning intact; forecasts and panel_metrics must
        // keep using the held pace on the current leg and the lighter fresh pace on other legs.
        let heavy_units = (200_000 / rules.goods[oats].weight_g.max(1))
            .min(200_000 / rules.goods[oats].volume_ml.max(1))
            .max(1);
        for (phase, now) in [(Phase::Outbound, 105), (Phase::Homeward, 120)] {
            let mut consumed = mixed.clone();
            consumed.supplies[oats] = heavy_units;
            consumed.loaded[oats] = heavy_units;
            consumed.plan.supplies[oats] = heavy_units;
            consumed.market_packed_supplies[oats] = heavy_units;
            consumed.market_departure_supplies[oats] = heavy_units;
            consumed.phase = phase;
            consumed.leg = 0;
            consumed.set_pace(&rules).unwrap();
            let held_pace = consumed.pace_pm;
            consumed.supplies[oats] = 0;
            let fresh_pace = consumed.reckon(&rules, Mode::Land).unwrap().0;
            assert_ne!(held_pace, fresh_pace);
            let first = now + u64::from(consumed.left == now);
            assert_eq!(
                consumed.remaining_hours(&rules),
                uncached_remaining_hours(&consumed, &rules)
            );
            assert_eq!(
                consumed.remaining_steps(&rules, first),
                uncached_remaining_steps(&consumed, &rules, first)
            );
            assert_eq!(
                consumed.hours_behind(&rules),
                uncached_hours_behind(&consumed, &rules)
            );
            let metrics = consumed.panel_metrics(&rules, now).unwrap();
            assert_eq!(
                metrics.remaining,
                uncached_remaining_steps(&consumed, &rules, first).unwrap()
            );
            let expected_behind = if phase == Phase::Homeward {
                uncached_hours_behind(&consumed, &rules).unwrap()
            } else {
                0
            };
            assert_eq!(metrics.behind, expected_behind);
        }
    }

    #[test]
    fn impossible_future_mode_returns_none_even_when_current_leg_assigns() {
        let rules = crate::fixtures::shipped();
        let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
        let ox_idx = rules
            .vehicles
            .iter()
            .position(|v| v.id == "ox_cart")
            .unwrap();
        let ox_kind = u32::try_from(ox_idx).unwrap();
        let people = rules.vehicles[ox_idx].crew_full.max(4);
        // Valid current Land leg followed by an impossible Water leg (no boat) must return None.
        let impossible = make_test_trip(
            &rules,
            oats,
            vec![
                make_leg(Mode::Land, None, 6000),
                make_leg(Mode::Water, None, 9000),
            ],
            vec![
                make_leg(Mode::Water, None, 9000),
                make_leg(Mode::Land, None, 6000),
            ],
            Some(ox_kind),
            people,
        );
        assert!(impossible.assignment(&rules).is_some());
        assert_eq!(impossible.remaining_hours(&rules), None);
        assert_eq!(impossible.remaining_steps(&rules, 101), None);
        assert_eq!(impossible.hours_behind(&rules), None);
        assert_eq!(impossible.panel_metrics(&rules, 100), None);
    }
}
