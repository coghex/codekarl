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

impl Expedition {
    /// Remaining travel time on the current way at the present load and supply state.
    /// Future consumption may change the pace, so this is a forecast rather than a promise.
    #[must_use]
    pub fn remaining_hours(&self, rules: &Rules) -> Option<Hours> {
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
                let pace = self.forecast_pace(rules, index)?;
                Some(
                    sum + if index == start {
                        leg.hours_left(&self.done, pace)
                    } else {
                        leg.hours(pace)
                    },
                )
            })
    }

    /// The pace a forecast reckons leg `index` of the way at: the pace held on the current leg, the one its load gives now on any other.
    fn forecast_pace(&self, rules: &Rules, index: usize) -> Option<u32> {
        if index == self.leg as usize {
            return Some(self.pace_pm);
        }
        Some(self.reckon(rules, self.way().get(index)?.mode)?.0)
    }

    /// How many hourly steps still end its way, the first of them the step of the hour `first`, at the paces of [`Self::remaining_hours`].
    ///
    /// They are those hours rounded up, unless a tidal leg is still to be entered. Planning counts such a leg at the worst wait the tide
    /// can give, so the coming hours are then walked by the rule of the hourly step, each with its own tide: for as many steps as
    /// planning counts and a day more for each such leg, and never more than 720 (30 days). A trip not at its end by then is
    /// given the hours planning counts.
    #[must_use]
    pub fn remaining_steps(&self, rules: &Rules, first: u64) -> Option<u64> {
        let planned =
            u64::try_from(self.remaining_hours(rules)?.ceil().to_integer()).unwrap_or(u64::MAX);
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
            .map(|index| self.forecast_pace(rules, index))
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
        let current = self.leg as usize;
        let (mut way, mut ahead) = (whole(0), whole(0));
        for (index, leg) in self.way().iter().enumerate() {
            let pace = self.forecast_pace(rules, index)?;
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

    pub(super) fn packed_cargo(&self) -> &[u64] {
        if self.phase == Phase::Homeward {
            &self.homeward_load
        } else {
            &self.plan.cargo
        }
    }

    pub(super) fn assignment_for(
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

    pub(crate) fn commit_market_packing(&mut self, bought: &[u64]) {
        self.market_packed_cargo = bought.to_vec();
        self.market_packed_supplies.clone_from(&self.supplies);
        self.market_appended.fill(0);
    }

    pub(crate) fn assigns_home_appending(
        &self,
        rules: &Rules,
        bought: &[u64],
        appended: &[u64],
    ) -> bool {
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
    pub(crate) fn people(&self) -> u64 {
        self.groups
            .iter()
            .fold(0_u64, |sum, group| sum.saturating_add(group.count))
    }

    /// The legs of the way it is on.
    pub(super) fn way(&self) -> &[Leg] {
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
    pub(crate) fn assigns_home(&self, rules: &Rules, cargo: &[u64]) -> bool {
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
    pub(super) fn reckon_with(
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

    pub(super) fn gone_by_feeding(&self, rules: &Rules) -> bool {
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
    pub(crate) fn set_pace(&mut self, rules: &Rules) -> Result<(), DataError> {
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
    pub(crate) fn start_back(&mut self, rules: &Rules) -> Result<(), DataError> {
        self.phase = Phase::Homeward;
        self.homeward_load.clone_from(&self.cargo);
        self.leg = 0;
        self.done = whole(0);
        self.loaded.clone_from(&self.market_packed_supplies);
        self.set_pace(rules)
    }
}
