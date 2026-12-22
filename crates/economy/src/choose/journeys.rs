//! Journey interfaces, plan shapes, and travel modes and paces.

use super::{ExpeditionVehicle, Hours, Leg, Mode, Rules, trade, whole};

/// What moves a plan, which says which profile its way is found for: the profile of its boat if it has one (a boat's profile reaches
/// the land as well, by the approach to a landing), else the cart's (a land vehicle or people on foot), and whether it may use only
/// water (11c.3 rule 10).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Party {
    /// The travel profile's id.
    pub profile: String,
    /// Whether the plan is a boat alone: its way has no land leg (CK-402 r10 rule 1).
    pub boat_only: bool,
}

/// Which way of a trip is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// From home to the destination.
    Out,
    /// From the destination to home.
    Back,
}

/// The pace a party moves at on each mode for the load it carries, in thousandths of walking pace (the speeds of a mode scaled by it,
/// 11b.3 rule 6). A mode the party cannot go by with the load has none, which is written 0: the search leaves it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Paces {
    /// On land.
    pub land: u32,
    /// On water.
    pub water: u32,
}

impl Paces {
    /// The same pace on both modes.
    #[must_use]
    pub const fn uniform(pace_pm: u32) -> Self {
        Self {
            land: pace_pm,
            water: pace_pm,
        }
    }

    /// The pace on a mode.
    #[must_use]
    pub const fn on(self, mode: Mode) -> u32 {
        match mode {
            Mode::Land => self.land,
            Mode::Water => self.water,
        }
    }
}

/// The modes a way of one kind of travel may use (CK-465): on land only, on water only, or on both. With the party it is the kind of travel
/// a way is asked for: what the shape of a plan allows for that direction, fixed before any cargo, supplies or return load is known. A
/// load never changes it, and so never changes the route (the usual route of the kind, [`Ways::journey`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Modes {
    /// Land legs are allowed.
    pub land: bool,
    /// Water legs are allowed.
    pub water: bool,
}

impl Modes {
    /// Land only.
    pub const LAND: Self = Self {
        land: true,
        water: false,
    };
    /// Water only.
    pub const WATER: Self = Self {
        land: false,
        water: true,
    };
    /// Land and water.
    pub const BOTH: Self = Self {
        land: true,
        water: true,
    };

    /// Whether a mode is allowed.
    #[must_use]
    pub const fn allows(self, mode: Mode) -> bool {
        match mode {
            Mode::Land => self.land,
            Mode::Water => self.water,
        }
    }

    /// The paces the usual route is found at: walking pace (1000) on every allowed mode and none on a mode that is not (CK-465 rule 2).
    #[must_use]
    pub const fn usual_paces(self) -> Paces {
        Paces {
            land: if self.land { 1000 } else { 0 },
            water: if self.water { 1000 } else { 0 },
        }
    }
}

/// One way of a trip as the network gives it: the clipped legs and the point it ends at (11b.3 rule 10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Journey {
    /// The legs, in the order they are travelled.
    pub legs: Vec<Leg>,
    /// The point the way ends at, in fixed-point map units.
    pub arrival: [i64; 2],
}

impl Journey {
    /// The hours of the way at the paces: each leg at the pace of its own mode.
    #[must_use]
    pub fn hours(&self, paces: Paces) -> Hours {
        let mut hours = crate::expedition::HoursTotal::new();
        for leg in &self.legs {
            hours.add(leg, paces.on(leg.mode));
        }
        hours.total()
    }
}

/// A pace on each mode that no plan of any shape exceeds (CK-460): a network that bounds a trader's trips by the hours they take needs
/// the fastest a trip can be timed at. A pace is the least of the paces offered (11c.2 rule 4: each moving vehicle's base pace lowered by
/// its load and its crew, the walkers' pace, each driven species' pace, lowered again by half when the supplies are gone, and at least
/// 1), so it never exceeds the greatest base pace offered: a land vehicle's, the walkers', a driven species' or, by default, walking.
/// A boat's pace is the walking pace's thousand lowered by its load and crew, and no walker or herd is paced on water.
#[must_use]
pub fn fastest_paces(rules: &Rules) -> Paces {
    let walking = rules.expedition.walking_pace_pm;
    let land = rules
        .vehicles
        .iter()
        .filter_map(|kind| kind.land_pace_pm)
        .chain(rules.expedition.animals.iter().map(|animal| animal.pace_pm))
        .fold(walking, u32::max);
    Paces {
        land,
        water: walking,
    }
}

/// A look's journey query, callable from the economy's worker threads.
pub type ConcurrentJourney<'a> =
    Box<dyn Fn(&str, &str, &Party, Modes, Way) -> Result<Option<Journey>, String> + Sync + 'a>;

pub(super) type JourneyQuery<'a> =
    dyn FnMut(&str, &str, &Party, Modes, Way) -> Result<Option<Journey>, String> + 'a;

/// The travel network as a trader's look needs it (CK-402 through the application). Places are named by their ids.
pub trait Ways {
    /// Whether two places are neighbours: under twice the visiting radius apart in a straight line (rule 9 of part E).
    fn neighbours(&self, a: &str, b: &str) -> bool;

    /// Every place the network reaches from `home` for a party, in a fixed order, and from which it reaches home (11d.2 rule 3: the
    /// places a forward search from home and a reverse search into it both reach, with no time cut-off, which is what a look that is
    /// left with no place to evaluate reads its reason from; [`Self::candidates`] is what a look evaluates).
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String>;

    /// The places of [`Self::destinations`] a look of `party` from `home` with a limit of `limit_hours` evaluates (CK-478 rule 8, the quick
    /// first test): a place is left out when the whole seconds the network stores for its round trip, centre to centre and untrimmed, are
    /// over the limit and a margin at the fastest paces `fastest`. The noon wait is counted as nothing. It is a rule of the game and not a
    /// bound to be proved: a place left out is not a destination of that look, also where a trimmed way would have fitted. `None` when the
    /// network has no such test, and the look then evaluates every place [`Self::destinations`] gives.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn candidates(
        &mut self,
        _home: &str,
        _party: &Party,
        _fastest: Paces,
        _limit_hours: u64,
    ) -> Result<Option<Vec<String>>, String> {
        Ok(None)
    }

    /// The usual route between `home` and `other` for a kind of travel (CK-465 rule 2): the clipped quickest way for the party at walking
    /// pace (1000) on every mode `modes` allows and none on a mode it does not ([`Modes::usual_paces`]), with the stretches' states of
    /// the moment. Out is from home, back is from `other`, each its own route. A load changes how long the route takes ([`Journey::hours`]
    /// at the paces of the load) and never which route it is, so nothing but the kind is asked. `None` when there is none.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String>;

    /// Lends [`Self::journey`] to one look. Each query has the same answer as
    /// [`Self::journey`], regardless of the order in which the look asks them.
    fn concurrent_journey(&mut self) -> Option<ConcurrentJourney<'_>> {
        None
    }

    /// The same route as [`Self::journey`] with the points its legs run through frozen (what a plan carries, and a position after a save
    /// is read from). A look asks it only for the route it chooses: freezing the geometry of every candidate's route would be most of what
    /// looking costs, and the time of a route does not depend on it.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String>;

    /// The hours of the clipped one-way way from `home` to `other` for a party at walking pace on every mode (the opening reads the
    /// nearness of a producer from it), or none when the places are not connected for the party. A way that lies wholly within the
    /// visiting radius of home takes no time. The default reads the way [`Self::journey`] gives; a network whose journey refuses such a
    /// way says what it takes here.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn clipped_hours(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
    ) -> Result<Option<Hours>, String> {
        Ok(self
            .journey(home, other, party, Modes::BOTH, Way::Out)?
            .map(|journey| journey.hours(Paces::uniform(1000))))
    }

    /// Whether the way out from `home` to `other` for a party is left out of the opening's nearness (CK-478 rule 8): the opening reads the
    /// nearness of a producer from [`Self::clipped_hours`] and gives a share only to one within a threshold `hours`, and a way whose
    /// stored whole seconds are over that threshold (in seconds, rounded up) and a margin is left out without being trimmed. `false` is "not
    /// left out". The default leaves nothing out.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn farther_than(
        &mut self,
        _home: &str,
        _other: &str,
        _party: &Party,
        _hours: &Hours,
    ) -> Result<bool, String> {
        Ok(false)
    }

    /// Whether `place` is on an island, which the network reaches only by sea (the opening's fleets, r141 and r142). A network with no
    /// islands says no.
    fn island(&self, _place: &str) -> bool {
        false
    }
}

/// The kinds of crew a plan may be made with (rule 12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Crew {
    Full,
    Fewest,
    /// On foot, this many people.
    Foot(u64),
}

/// A vehicle of a plan: its kind, and its number if the trader has it free, or none if the plan would have it built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) kind: usize,
    pub(super) number: Option<u64>,
}

/// One shape of plan (rule 12): the vehicles and the crew. A destination is tried with each.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    pub(super) land: Option<Held>,
    pub(super) boat: Option<Held>,
    pub(super) crew: Crew,
    pub(super) boat_only: bool,
    /// The one mode the way out (or the way back) is restricted to, for a land vehicle with a boat: that direction's load is fitted to the
    /// mode alone, so a way wholly on land (or wholly on water) needs its load to assign on that mode only, each direction by its own
    /// itinerary's legs (11d.2).
    pub(super) out_only: Option<Mode>,
    pub(super) back_only: Option<Mode>,
}

impl Shape {
    pub(super) fn held(&self) -> impl Iterator<Item = &Held> {
        self.land.iter().chain(self.boat.iter())
    }

    pub(super) fn party(&self, rules: &Rules) -> Party {
        let profile = self
            .boat
            .and_then(|boat| rules.vehicles[boat.kind].water.clone())
            .unwrap_or_else(|| "cart".to_owned());
        Party {
            profile,
            boat_only: self.boat_only,
        }
    }

    /// How many people it sends: on foot, as given; with vehicles, the most any leg needs of the crews of the vehicles that move it,
    /// the full crews or the fewest (11c.2 rule 6).
    pub(super) fn people(&self, rules: &Rules) -> u64 {
        match self.crew {
            Crew::Foot(count) => count,
            crew => self
                .held()
                .map(|held| {
                    let kind = &rules.vehicles[held.kind];
                    if crew == Crew::Full {
                        kind.crew_full
                    } else {
                        kind.crew_fewest
                    }
                })
                .max()
                .unwrap_or(1),
        }
    }

    /// The kind of travel of a way of the plan (CK-465 rule 1): the modes its shape allows for that direction, whatever load it will carry.
    pub(super) fn kind(&self, way: Way) -> Modes {
        let modes = self.modes_for(way);
        Modes {
            land: modes.contains(&Mode::Land),
            water: modes.contains(&Mode::Water),
        }
    }

    /// The kinds of leg a way of the plan may meet: on land only, on land and water, or on water only.
    pub(super) fn modes_for(&self, way: Way) -> Vec<Mode> {
        let only = match way {
            Way::Out => self.out_only,
            Way::Back => self.back_only,
        };
        if let Some(only) = only {
            vec![only]
        } else if self.boat_only || (self.land.is_none() && self.boat.is_some()) {
            vec![Mode::Water]
        } else if self.boat.is_some() {
            vec![Mode::Land, Mode::Water]
        } else {
            vec![Mode::Land]
        }
    }

    pub(super) fn vehicles(&self) -> Vec<ExpeditionVehicle> {
        let mut spare = u64::MAX;
        self.held()
            .map(|held| {
                let number = held.number.unwrap_or_else(|| {
                    spare -= 1;
                    spare
                });
                ExpeditionVehicle {
                    number,
                    kind: trade::convert(held.kind),
                    worn_hours: whole(0),
                }
            })
            .collect()
    }

    /// The order the ties of rule 13 take: fewer vehicles, then the kinds in the rules' order (on foot last), then fewer people.
    pub(super) fn order(&self, rules: &Rules) -> (usize, Vec<usize>, u64) {
        let mut kinds: Vec<usize> = self.held().map(|held| held.kind).collect();
        if kinds.is_empty() {
            kinds.push(usize::MAX);
        }
        (self.held().count(), kinds, self.people(rules))
    }
}
