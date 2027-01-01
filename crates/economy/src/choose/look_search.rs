//! Look inputs, trader wants, and selection among destinations and plans.

use super::{
    BTreeMap, BigInt, CachedPlace, Crew, DataError, EconomyState, FoodParty, Held, Hours,
    JourneyQuery, LookCache, LookObserver, Makeable, Mode, Paces, Party, PlaceState, Plan, Rules,
    Shape, Trip, VehicleParts, Way, Ways, choose_markets, fastest_paces, gather_destinations,
    heads_for_others_with_supply, missing_data, species_of, swap, trade, work_destination,
};
use rayon::prelude::*;
use std::fmt::Write as _;

/// What a look decides.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(super) enum Decision {
    /// Carry out a plan with vehicles the trader has free, or on foot.
    Trade(Box<Plan>),
    /// Build a vehicle of the kind for a trip, of these parts.
    Build {
        kind: usize,
        parts: Option<VehicleParts>,
        trip: Box<Trip>,
    },
    /// The opening's choice with a vehicle the trader lacks: carry out the plan with the vehicles of `held`, in the plan's order, each
    /// as `(kind, number)` where the number is the trader's own free vehicle's, or none for one that is given, already built (r141).
    Given {
        plan: Box<Plan>,
        held: Vec<(usize, Option<u64>)>,
    },
}

/// The trips a year (r5 3.5, the yearly test): the fewer of the round trips that fit in the year, exactly (a trip of 100.9 hours is 86
/// in 8,760, not 87), and the trips the need left unmet takes, which for each good wanted is its unmet deficit over what a trip brings,
/// rounded up: a single trip that fills the need counts once, not as many as time would allow.
pub(crate) fn trips_in_a_year(year_hours: u64, round_trip: &Hours, unmet: &[(u128, u64)]) -> u64 {
    let (numer, denom) = (round_trip.numer(), round_trip.denom());
    let by_time = if numer.sign() == num_bigint::Sign::Plus {
        u64::try_from(BigInt::from(year_hours) * denom / numer).unwrap_or(u64::MAX)
    } else {
        u64::MAX
    };
    let by_need = unmet
        .iter()
        .map(|(deficit, brings)| {
            u64::try_from(deficit.div_ceil(u128::from(*brings))).unwrap_or(u64::MAX)
        })
        .max()
        .unwrap_or(0);
    by_time.min(by_need)
}

/// A plan worked in full.
pub(super) struct Worked {
    pub(super) plan: Plan,
    pub(super) shape: Shape,
    /// The cost of running it, the gain, and the hours of its round trip for the limit and for the tie (exact).
    pub(super) cost: i128,
    pub(super) gain: i128,
    pub(super) hours: Hours,
    /// The paces its two ways were searched at, so the way chosen can be searched again with its geometry frozen.
    pub(super) paces: (Paces, Paces),
    /// The kinds the plan would have built.
    pub(super) new: Vec<usize>,
    /// What each of them is made of, in play.
    pub(super) parts: Vec<VehicleParts>,
    /// What the opening ranks the plan by (r141, 11c.5 rule 19): its running cost for each trip of the year, plus what the vehicles it
    /// lacks cost once. Not worked, and 0, outside the opening.
    pub(super) yearly: i128,
}

/// One trader's look.
pub(super) struct Looker<'a> {
    pub(super) rules: &'a Rules,
    pub(super) state: &'a EconomyState,
    pub(super) now: u64,
    pub(super) ways: &'a mut dyn Ways,
    pub(super) observer: &'a mut dyn LookObserver,
    pub(super) cache: &'a mut LookCache,
    /// Whether this is the opening's first look (CK-434): a vehicle the trader lacks is given, already built, and no yearly test is made.
    pub(super) opening: bool,
    /// Why the look decided nothing, one reason of the decision and never of the search (the look trace, CK-455).
    pub(super) reason: &'static str,
    /// What the look chose, as the look trace writes it, when the observer keeps one.
    pub(super) chosen: Option<String>,
    /// The place the trader's rotation reaches with this look, when it looked closely at eight markets only (CK-653).
    pub(super) rotation: Option<u32>,
}

/// The presence fixed at the start of the destination's current economy day.
pub(crate) struct LookTaste<'a> {
    cultures: &'a BTreeMap<String, Vec<crate::culture_goods::CultureGood>>,
    present: Vec<bool>,
    latitude_e4: Option<i32>,
}

impl LookTaste<'_> {
    pub(crate) fn snapshot(&self) -> crate::TasteSnapshot<'_> {
        crate::TasteSnapshot {
            cultures: self.cultures,
            present: &self.present,
            latitude_e4: self.latitude_e4,
        }
    }
}

pub(crate) fn look_taste<'a>(
    rules: &Rules,
    state: &'a EconomyState,
    place: &PlaceState,
    latitude_e4: Option<i32>,
) -> Result<Option<LookTaste<'a>>, DataError> {
    if state.culture_goods.is_empty() {
        return Ok(None);
    }
    let present = place
        .market
        .day_presence(rules.goods.len())
        .ok_or_else(|| missing_data("market.presence".into(), "invalid saved day snapshot"))?;
    Ok(Some(LookTaste {
        cultures: &state.culture_goods,
        present,
        latitude_e4,
    }))
}

/// A good the trader wants, with how much (after what is already coming) and how it ranks.
pub(super) struct Want {
    pub(super) good: usize,
    pub(super) deficit: u128,
    pub(super) tier: u8,
    pub(super) share_pm: u128,
}

/// What a place has to make a vehicle of, in the opening: goods by rules order, animals above the standard level by herd species.
pub(crate) struct Available {
    pub(crate) goods: Vec<u128>,
    pub(crate) animals: Vec<u64>,
}

impl Available {
    /// Whether every input and animal of the kind is to be had (the opening gives a vehicle only of a kind its place could make).
    fn makes(&self, rules: &Rules, kind: &crate::VehicleKind) -> bool {
        self.makes_all(rules, &[kind])
    }

    /// Whether all of the kinds could be made at once from the one pool: each input and animal takes from what the kinds before it left
    /// (a plan with a cart and a boat cannot count the same wood or the same head twice, §10 rule 3, §11c.5 rule 19). A category input
    /// takes goods in the rules' order until the category's amount is supplied.
    pub(crate) fn makes_all(&self, rules: &Rules, kinds: &[&crate::VehicleKind]) -> bool {
        let (mut goods, mut animals) = (self.goods.clone(), self.animals.clone());
        // First what is named: the specific goods and the animals of every kind are reserved before any category input picks a substitute,
        // so that a flexible input (a wagon's fabric, which a hide or linen can supply) does not spend the good another kind needs by name
        // (a currach's hides) whatever order the kinds come in.
        for kind in kinds {
            for input in &kind.inputs {
                match (&input.category, &input.good) {
                    (None, Some(id)) => {
                        let Some(index) = rules.goods.iter().position(|good| good.id == *id) else {
                            return false;
                        };
                        let units = u128::from(input.amount);
                        if goods[index] < units {
                            return false;
                        }
                        goods[index] -= units;
                    }
                    (None, None) => return false,
                    (Some(_), _) => {}
                }
            }
            for animal in &kind.animals {
                let Some(index) = rules
                    .herd_species
                    .iter()
                    .position(|species| species.animal == animal.species)
                else {
                    return false;
                };
                if animals[index] < animal.count {
                    return false;
                }
                animals[index] -= animal.count;
            }
        }
        // Then the category inputs, a search for an allocation whenever one exists: each input tries each good that supplies its category as
        // the first to be taken from (then the rest in the rules' order), and the inputs after it must be satisfied from what that leaves.
        let inputs: Vec<(&str, u128)> = kinds
            .iter()
            .flat_map(|kind| &kind.inputs)
            .filter_map(|input| {
                input
                    .category
                    .as_deref()
                    .map(|category| (category, u128::from(input.amount) * 1000))
            })
            .collect();
        category_inputs_fit(rules, &inputs, &goods)
    }
}

/// Whether the category inputs `(category, amount in per-mille)` can all be supplied from `goods` (units by rules order), by an exact
/// search: each input in turn is covered by some whole units of each good that supplies it, and the inputs after it must be covered from
/// what is left. Only coverings that are minimal (no unit could be left out) need be tried, since a unit more never helps another input.
fn category_inputs_fit(rules: &Rules, inputs: &[(&str, u128)], goods: &[u128]) -> bool {
    let Some(((category, amount), rest)) = inputs.split_first() else {
        return true;
    };
    let suppliers: Vec<(usize, u128)> = (0..rules.goods.len())
        .filter_map(|index| {
            let each = rules.goods[index].category_supplied(category, 1);
            (each > 0 && goods[index] > 0).then_some((index, each))
        })
        .collect();
    let mut coverings: Vec<Vec<(usize, u128)>> = Vec::new();
    covers(
        rules,
        category,
        &suppliers,
        goods,
        (*amount, *amount),
        &mut Vec::new(),
        &mut coverings,
    );
    coverings.into_iter().any(|covering| {
        let mut left = goods.to_vec();
        for (index, units) in covering {
            left[index] -= units;
        }
        category_inputs_fit(rules, rest, &left)
    })
}

/// Every minimal covering of `total` (per-mille of a category) by whole units of the `suppliers` from `goods`, added to `out` as
/// `(good, units)` lists; `need` is what the covering being built (`taken`) has still to supply. A covering is minimal when leaving one
/// unit of any good out would not cover `total`.
fn covers(
    rules: &Rules,
    category: &str,
    suppliers: &[(usize, u128)],
    goods: &[u128],
    (total, need): (u128, u128),
    taken: &mut Vec<(usize, u128)>,
    out: &mut Vec<Vec<(usize, u128)>>,
) {
    if need == 0 {
        let supplied =
            |index: usize, units: u128| rules.goods[index].category_supplied(category, units);
        let sum: u128 = taken
            .iter()
            .map(|(index, units)| supplied(*index, *units))
            .sum();
        let minimal = taken.iter().all(|(index, units)| {
            sum - supplied(*index, *units) + supplied(*index, units - 1) < total
        });
        if minimal {
            out.push(taken.clone());
        }
        return;
    }
    let Some(((index, each), rest)) = suppliers.split_first() else {
        return;
    };
    let most = goods[*index].min(need.div_ceil(*each));
    for units in (0..=most).rev() {
        let supplied = rules.goods[*index].category_supplied(category, units);
        if units > 0 {
            taken.push((*index, units));
        }
        covers(
            rules,
            category,
            rest,
            goods,
            (total, need.saturating_sub(supplied)),
            taken,
            out,
        );
        if units > 0 {
            taken.pop();
        }
    }
}

pub(super) fn price(place: &PlaceState, good: usize) -> u128 {
    u128::from(place.prices_milli[good])
}

pub(super) fn worth(place: &PlaceState, amounts: &[u64]) -> i128 {
    worth_at(amounts, |good| price(place, good))
}

/// The worth of these amounts at a price for each good.
fn worth_at(amounts: &[u64], price: impl Fn(usize) -> u128) -> i128 {
    amounts
        .iter()
        .enumerate()
        .filter(|(_, units)| **units > 0)
        .map(|(good, units)| {
            i128::try_from(u128::from(*units).saturating_mul(price(good))).unwrap_or(i128::MAX)
        })
        .fold(0_i128, i128::saturating_add)
}

impl Looker<'_> {
    fn limit(&self, place: usize, pop: usize) -> Option<u64> {
        let kind = &self.state.places[place].pops[pop].kind;
        self.rules.expedition.limit_hours.get(kind).copied()
    }

    /// The goods the trader wants, necessities first, the biggest share of its target first (r5 3.5 item 1); a hungry trader plans for
    /// food only (T6).
    pub(super) fn wants(&self, view: &swap::TraderView, expected: Option<&Vec<u64>>) -> Vec<Want> {
        let mut wants = Vec::new();
        for (good, item) in self.rules.goods.iter().enumerate() {
            if view.hungry && item.kcal == 0 {
                continue;
            }
            let coming = expected.map_or(0, |row| u128::from(row[good]));
            // A good is wanted or spare, never both: the trader's own share of what its buildings offer comes off the want.
            let deficit = view.deficit[good]
                .saturating_sub(coming)
                .saturating_sub(view.spare[good]);
            if deficit == 0 {
                continue;
            }
            let target = view.target[good];
            let share_pm = if target == 0 {
                1000
            } else {
                (deficit * 1000 / target).min(1000)
            };
            let heating = view.heat_lacking && item.category_supplied("fuel", 1) > 0;
            let tier = u8::from(item.kcal == 0 && !heating);
            wants.push(Want {
                good,
                deficit,
                tier,
                share_pm,
            });
        }
        wants.sort_by(|a, b| {
            a.tier
                .cmp(&b.tier)
                .then(b.share_pm.cmp(&a.share_pm))
                .then(b.deficit.cmp(&a.deficit))
                .then(a.good.cmp(&b.good))
        });
        wants
    }

    /// One look: what it decides, and, when the observer keeps the look trace, its record (CK-455, section 1).
    pub(super) fn look(&mut self, home: usize, pop: usize) -> Result<Option<Decision>, DataError> {
        let decision = self.decide(home, pop)?;
        if self.observer.tracing() {
            let line = self.look_line(home, pop, decision.as_ref());
            self.observer.trace(&line);
        }
        Ok(decision)
    }

    /// The look's line of the trace: the hour, the trader and the outcome of the chooser's own decision, never a search's or a
    /// refusal's reason, so that a destination skipped early cannot change it.
    fn look_line(&self, home: usize, pop: usize, decision: Option<&Decision>) -> String {
        let place = &self.state.places[home];
        let mut line = format!(
            "look hour={} opening={} place={} pop={} kind={} outcome=",
            self.now, self.opening, place.id, pop, place.pops[pop].kind
        );
        match decision {
            None => line.push_str(self.reason),
            Some(Decision::Trade(_) | Decision::Given { .. }) => {
                line.push_str(self.chosen.as_deref().unwrap_or("chosen"));
                if let Some(Decision::Given { held, .. }) = decision {
                    let _ = write!(line, " held={held:?}");
                }
            }
            Some(Decision::Build { kind, trip, .. }) => {
                let _ = write!(
                    line,
                    "build kind={} destination={} cargo={:?} wanted={:?}",
                    self.rules.vehicles[*kind].id,
                    self.state.places[trip.destination as usize].id,
                    trip.cargo,
                    trip.wanted
                );
            }
        }
        line
    }

    /// A chosen plan as the trace writes it: where, with what, at which paces, what it costs and gains, the hours of the round trip
    /// (the noon wait included) and of every leg, and the plan with its frozen points.
    fn chosen_trace(&self, kind: &str, worked: &Worked, plan: &Plan) -> String {
        let mut text = format!(
            "{kind} destination={} shape={:?} paces={:?}/{:?} cost={} gain={} hours={} yearly={} new={:?}",
            self.state.places[plan.destination as usize].id,
            worked.shape,
            worked.paces.0,
            worked.paces.1,
            worked.cost,
            worked.gain,
            worked.hours,
            worked.yearly,
            worked.new
        );
        for (name, legs, paces) in [
            ("out", &plan.out, worked.paces.0),
            ("back", &plan.back, worked.paces.1),
        ] {
            let hours: Vec<String> = legs
                .iter()
                .map(|leg| leg.hours(paces.on(leg.mode)).to_string())
                .collect();
            let _ = write!(text, " {name}-hours=[{}]", hours.join(","));
        }
        let _ = write!(text, " plan={plan:?}");
        text
    }

    #[expect(
        clippy::too_many_lines,
        reason = "One look: the trader's position, the vehicles it could use, every destination and plan, and the choice, in order."
    )]
    fn decide(&mut self, home: usize, pop: usize) -> Result<Option<Decision>, DataError> {
        let rules = self.rules;
        let state = self.state;
        let place = &state.places[home];
        let Some(limit) = self.limit(home, pop) else {
            self.reason = "skipped: its pops have no time limit";
            return Ok(None);
        };
        let expected = self
            .cache
            .forecasts(rules, state)
            .expected
            .get(&(home, trade::convert(pop)))
            .cloned();
        let view = self
            .cache
            .place_entry(rules, state, home)?
            .snapshot
            .trader_view(rules, place, pop);
        let wants = self.wants(&view, expected.as_ref());
        if wants.is_empty() {
            self.reason = "skipped: nothing to trade";
            return Ok(None);
        }
        let available = if self.opening {
            Some(self.available_at(home, pop, &view)?)
        } else {
            None
        };
        let makeable = if self.opening {
            None
        } else {
            Some(self.makeable_at(home, pop, &view)?)
        };
        let shapes = self.shapes(home, pop, available.as_ref(), makeable.as_ref())?;
        if shapes.is_empty() {
            self.reason = "skipped: no vehicle or way to go";
            return Ok(None);
        }
        let mut parties: BTreeMap<Party, Vec<String>> = BTreeMap::new();
        // The parties whose places were screened by the time limit (CK-460): they are not the places the network reaches, which only
        // the reason of a look that finds none can need.
        let mut screened: Vec<Party> = Vec::new();
        let fastest = fastest_paces(rules);
        for shape in &shapes {
            let party = shape.party(rules);
            if let std::collections::btree_map::Entry::Vacant(slot) = parties.entry(party) {
                let kept = self
                    .ways
                    .candidates(&place.id, slot.key(), fastest, limit)
                    .map_err(|problem| {
                        missing_data("trade.look.destinations".to_owned(), &problem)
                    })?;
                let found = if let Some(kept) = kept {
                    screened.push(slot.key().clone());
                    kept
                } else {
                    self.ways
                        .destinations(&place.id, slot.key())
                        .map_err(|problem| {
                            missing_data("trade.look.destinations".to_owned(), &problem)
                        })?
                };
                slot.insert(found);
            }
        }
        // Each destination is a place index, not home and not a neighbour; the places in the order of the economy.
        let mut destinations: Vec<usize> = Vec::new();
        for (index, other) in state.places.iter().enumerate() {
            if index != home
                && !self.ways.neighbours(&place.id, &other.id)
                && parties.values().any(|ids| ids.contains(&other.id))
            {
                destinations.push(index);
            }
        }
        if destinations.is_empty() {
            // With no place left after the screen the look's reason is still the unscreened one: "no destination" when the network
            // reaches no place but a neighbour, and "no destination gains within the time limit" when it reaches one that was left out.
            let mut reached = false;
            for party in &screened {
                let all = self
                    .ways
                    .destinations(&place.id, party)
                    .map_err(|problem| {
                        missing_data("trade.look.destinations".to_owned(), &problem)
                    })?;
                reached = reached
                    || state.places.iter().enumerate().any(|(index, other)| {
                        index != home
                            && !self.ways.neighbours(&place.id, &other.id)
                            && all.contains(&other.id)
                    });
            }
            self.reason = if reached {
                "no plan: no destination gains within the time limit"
            } else {
                "no plan: no destination"
            };
            return Ok(None);
        }
        if !self.opening
            && let Some(choice) = choose_markets(rules, state, home, pop, &wants, &destinations)?
        {
            destinations = choice.destinations;
            self.rotation = Some(choice.rotation);
        }
        let forecasts = self
            .cache
            .forecasts
            .as_ref()
            .expect("forecasts were read above");
        let own_food_parties =
            super::evaluation::precompute_own_food_parties(rules, place, pop, &shapes);
        let home_entry = self.cache.places[home]
            .as_ref()
            .expect("home was read above");
        let input = LookInputs {
            rules,
            state,
            now: self.now,
            opening: self.opening,
            home,
            pop,
            limit,
            view: &view,
            wants: &wants,
            cargo_goods: &cargo_goods(rules, &view),
            available: available.as_ref(),
            makeable: makeable.as_ref(),
            home_snapshot: &home_entry.snapshot,
            home_entry,
            own_food_parties: &own_food_parties,
        };
        let work = |destination, cache: &LookCache, journey: &mut JourneyQuery<'_>| {
            work_destination(
                &input,
                destination,
                &shapes,
                &parties,
                cache,
                &forecasts.spoken[destination],
                journey,
            )
        };
        let outcomes = self.ways.concurrent_journey().map(|query| {
            destinations
                .par_iter()
                .map(|&destination| {
                    work(
                        destination,
                        self.cache,
                        &mut |home, other, party, modes, way| query(home, other, party, modes, way),
                    )
                })
                .collect::<Vec<_>>()
        });
        let outcomes = outcomes.unwrap_or_else(|| {
            let mut journey = |home: &str, other: &str, party: &Party, modes, way| {
                self.ways.journey(home, other, party, modes, way)
            };
            let mut outcomes = Vec::new();
            for destination in destinations {
                let outcome = work(destination, self.cache, &mut journey);
                let failed = outcome.worked.is_err();
                outcomes.push(outcome);
                if failed {
                    break;
                }
            }
            outcomes
        });
        let mut best = None;
        gather_destinations(state, self.cache, self.observer, &mut best, outcomes)?;
        let Some((_, worked)) = best else {
            self.reason = "no plan: no destination gains within the time limit";
            return Ok(None);
        };
        if worked.new.is_empty() {
            let mut plan = worked.plan.clone();
            self.freeze(home, &worked.shape, &mut plan)?;
            if self.observer.tracing() {
                self.chosen = Some(self.chosen_trace("trade", &worked, &plan));
            }
            return Ok(Some(Decision::Trade(Box::new(plan))));
        }
        if self.opening {
            // The opening gives the vehicles a plan lacks, already built (r141).
            let mut plan = worked.plan.clone();
            self.freeze(home, &worked.shape, &mut plan)?;
            if self.observer.tracing() {
                self.chosen = Some(self.chosen_trace("given", &worked, &plan));
            }
            let held = worked
                .shape
                .held()
                .map(|held| (held.kind, held.number))
                .collect();
            return Ok(Some(Decision::Given {
                plan: Box::new(plan),
                held,
            }));
        }
        // A plan that needs a vehicle the trader lacks was kept only if it can be made here (CK-731) and the year's gain pays for it
        // (T13): build the first it lacks.
        let kind = worked.new[0];
        Ok(Some(Decision::Build {
            kind,
            parts: worked.parts.first().cloned(),
            trip: Box::new(Trip {
                destination: worked.plan.destination,
                cargo: worked.plan.cargo.clone(),
                wanted: worked.plan.wanted.clone(),
            }),
        }))
    }

    /// Gives the way chosen its geometry: the usual routes of its two kinds, with the points their legs run through frozen. Only the way
    /// chosen is frozen; what was worked is the same legs without them, so nothing about the plan changes: the route evaluated is the
    /// route frozen (CK-465 rule 3).
    fn freeze(&mut self, home: usize, shape: &Shape, plan: &mut Plan) -> Result<(), DataError> {
        let party = shape.party(self.rules);
        let (home_id, other_id) = (
            self.state.places[home].id.clone(),
            self.state.places[plan.destination as usize].id.clone(),
        );
        for way in [Way::Out, Way::Back] {
            let frozen = self
                .ways
                .freeze(&home_id, &other_id, &party, shape.kind(way), way)
                .map_err(|problem| missing_data("trade.look.freeze".to_owned(), &problem))?
                .ok_or_else(|| {
                    missing_data(
                        "trade.look.freeze".to_owned(),
                        "a way that was worked has no geometry",
                    )
                })?;
            let (legs, arrival) = match way {
                Way::Out => (&mut plan.out, Some(frozen.arrival)),
                Way::Back => (&mut plan.back, None),
            };
            *legs = frozen.legs;
            if arrival.is_some() {
                plan.arrival = arrival;
            }
        }
        Ok(())
    }

    /// What the opening can find at a trader's place to make a vehicle of (11c.5 rule 19: "its own goods, or what other pops there could
    /// swap it, animals above the standard level included"): the trader's own stock and what the others offer, by good; the head above
    /// the standard level in the place's herds, by species.
    fn available_at(
        &mut self,
        home: usize,
        pop: usize,
        view: &swap::TraderView,
    ) -> Result<Available, DataError> {
        let place = &self.state.places[home];
        let entry = self.cache.place_entry(self.rules, self.state, home)?;
        let offered = entry.snapshot.place_totals().1;
        let goods = offered
            .iter()
            .zip(&view.spare)
            .zip(&place.pops[pop].stock)
            .enumerate()
            .map(|(good, ((offered, own_spare), stock))| {
                let available = entry
                    .locks
                    .personal_available(pop, good, *stock)
                    .ok_or_else(|| {
                        missing_data("trade.look".into(), "invalid estate stock lock")
                    })?;
                Ok(offered
                    .saturating_sub(*own_spare)
                    .saturating_add(u128::from(available)))
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let mut animals = vec![0_u64; self.rules.herd_species.len()];
        for row in
            heads_for_others_with_supply(self.rules, place, entry.supply_view(place), &entry.locks)?
        {
            for (sum, heads) in animals.iter_mut().zip(row) {
                *sum = sum.saturating_add(heads);
            }
        }
        Ok(Available { goods, animals })
    }

    /// The plans to try (rule 12): on foot with 1 to `foot_people` people; or one land vehicle of each kind the trader has free (or
    /// could build), alone or with one boat of each kind it has free or could build; each with its full crew or its fewest; and a boat
    /// alone (11c.3 rule 10). Of two free vehicles of one kind the lower number is used (rule 11).
    /// A kind it lacks is among them only if its place can make it: by `available` in the opening, by `makeable` in play (CK-731).
    fn shapes(
        &self,
        home: usize,
        pop: usize,
        available: Option<&Available>,
        makeable: Option<&Makeable>,
    ) -> Result<Vec<Shape>, DataError> {
        let rules = self.rules;
        let place = &self.state.places[home];
        let culture = &place.pops[pop].culture;
        let options = |water: bool| -> Result<Vec<Held>, DataError> {
            let mut found = Vec::new();
            for (kind, definition) in rules.vehicles.iter().enumerate() {
                let moves = if water {
                    definition.water.is_some()
                } else {
                    definition.land_pace_pm.is_some() && definition.water.is_none()
                };
                if !moves {
                    continue;
                }
                let mine = || {
                    place.trade.vehicles.iter().filter(|vehicle| {
                        vehicle.pop as usize == pop && vehicle.kind as usize == kind && vehicle.free
                    })
                };
                let whole = mine().filter(|vehicle| vehicle.complete(rules));
                let free = whole.map(|vehicle| vehicle.number).min();
                if let Some(number) = free {
                    found.push(Held {
                        kind,
                        number: Some(number),
                    });
                } else if mine().next().is_some() {
                    // One that lacks an animal waits for that, and no second one is built.
                } else if (definition.cultures.is_empty() || definition.cultures.contains(culture))
                    && available.is_none_or(|available| available.makes(rules, definition))
                    && match makeable {
                        Some(makeable) => makeable.parts(rules, place, &[kind])?.is_some(),
                        None => true,
                    }
                {
                    found.push(Held { kind, number: None });
                }
            }
            Ok(found)
        };
        let (lands, boats) = (options(false)?, options(true)?);
        let mut shapes = Vec::new();
        for people in 1..=rules.expedition.foot_people {
            shapes.push(Shape {
                land: None,
                boat: None,
                crew: Crew::Foot(people),
                boat_only: false,
                out_only: None,
                back_only: None,
            });
        }
        for crew in [Crew::Full, Crew::Fewest] {
            for land in &lands {
                shapes.push(Shape {
                    land: Some(*land),
                    boat: None,
                    crew,
                    boat_only: false,
                    out_only: None,
                    back_only: None,
                });
                for boat in &boats {
                    // The way out and the way back may each be wholly on land, wholly on water, or both: a trip can carry nine units out
                    // by land and two home by water.
                    for out_only in [None, Some(Mode::Land), Some(Mode::Water)] {
                        for back_only in [None, Some(Mode::Land), Some(Mode::Water)] {
                            shapes.push(Shape {
                                land: Some(*land),
                                boat: Some(*boat),
                                crew,
                                boat_only: false,
                                out_only,
                                back_only,
                            });
                        }
                    }
                }
            }
            for boat in &boats {
                shapes.push(Shape {
                    land: None,
                    boat: Some(*boat),
                    crew,
                    boat_only: true,
                    out_only: None,
                    back_only: None,
                });
            }
        }
        Ok(shapes)
    }
}

/// Inputs fixed before the destinations of a look start.
#[derive(Clone, Copy)]
pub(super) struct LookInputs<'a> {
    pub(super) rules: &'a Rules,
    pub(super) state: &'a EconomyState,
    pub(super) now: u64,
    pub(super) opening: bool,
    pub(super) home: usize,
    pub(super) pop: usize,
    pub(super) limit: u64,
    pub(super) view: &'a swap::TraderView,
    pub(super) wants: &'a [Want],
    /// The goods the trader has to spare for a cargo ([`cargo_goods`]).
    pub(super) cargo_goods: &'a [usize],
    pub(super) available: Option<&'a Available>,
    /// What the trader can make a vehicle of, in play.
    pub(super) makeable: Option<&'a Makeable>,
    pub(super) home_snapshot: &'a swap::PlaceMarketSnapshot,
    pub(super) home_entry: &'a CachedPlace,
    /// Precomputed own-pop food parties (when `rest == 0`), shared read-only across destinations.
    pub(super) own_food_parties: &'a BTreeMap<u64, Option<FoodParty>>,
}

/// The goods a trader has to spare for a cargo, in rules order. A live animal is no cargo.
pub(super) fn cargo_goods(rules: &Rules, view: &swap::TraderView) -> Vec<usize> {
    (0..rules.goods.len())
        .filter(|&good| view.spare[good] > view.deficit[good] && species_of(rules, good).is_none())
        .collect()
}

impl LookInputs<'_> {
    /// What the trader can spare of a good for a cargo: what it could offer, less what it lacks of the good itself.
    pub(super) fn cargo_spare(&self, good: usize) -> u128 {
        self.view.spare[good].saturating_sub(self.view.deficit[good])
    }

    /// The worth of what a trip brings home, each good at the trader's willing price for it as in the market (CK-703). A good that is
    /// not among its wants is worth nothing to it.
    pub(super) fn worth_received(&self, amounts: &[u64]) -> i128 {
        let home = &self.state.places[self.home];
        worth_at(amounts, |good| {
            let want = self.wants.iter().find(|want| want.good == good);
            crate::market::willing_price(
                price(home, good),
                self.view.price_target[good],
                want.map_or(0, |want| want.deficit),
            )
        })
    }

    /// The worth of what a trip gives away, each good at the trader's asking price for it as in the market (CK-703).
    pub(super) fn worth_given(&self, amounts: &[u64]) -> i128 {
        let home = &self.state.places[self.home];
        worth_at(amounts, |good| {
            crate::market::asking_price(
                price(home, good),
                self.view.price_target[good],
                self.cargo_spare(good),
            )
        })
    }

    /// The trips a year of a plan (r5 3.5, the yearly test): the fewer of what time allows and what the need left unmet allows, so a second
    /// vehicle is judged on what the trips already under way leave unmet.
    pub(super) fn trips_a_year(&self, worked: &Worked) -> u64 {
        // The need the trips must meet is what the trader lacks (after the trips already coming, `wants`) and the home market cannot give
        // it: what the other pops of its place offer above what they want themselves (T13: the need that cannot be met at home).
        let home_offers = self.home_snapshot.place_totals().1;
        let others_want = self
            .home_snapshot
            .market_claims_of_others(self.rules.goods.len(), self.pop);
        let unmet: Vec<(u128, u64)> = worked
            .plan
            .wanted
            .iter()
            .enumerate()
            .filter(|(_, brings)| **brings > 0)
            .map(|(good, brings)| {
                let deficit = self
                    .wants
                    .iter()
                    .find(|want| want.good == good)
                    .map_or(0, |want| want.deficit);
                // The trader's own share of the offers is off its want already (`wants`).
                let at_home = home_offers[good]
                    .saturating_sub(self.view.spare[good])
                    .saturating_sub(others_want[good]);
                (deficit.saturating_sub(at_home), *brings)
            })
            .collect();
        trips_in_a_year(self.rules.expedition.year_hours, &worked.hours, &unmet)
    }

    /// Whether the year's gain pays for the vehicles a plan lacks (r5 3.5, the yearly test).
    pub(super) fn pays_for_vehicles(&self, worked: &Worked) -> Result<bool, DataError> {
        let trips = self.trips_a_year(worked);
        let yearly_gain = worked.gain.saturating_mul(i128::from(trips));
        let mut cost = 0_i128;
        for (index, kind) in worked.new.iter().enumerate() {
            cost = cost.saturating_add(self.vehicle_cost(*kind, worked.parts.get(index))?);
        }
        Ok(yearly_gain >= cost)
    }

    /// What a vehicle costs the trader to have built: its inputs and animal at home prices and the build's wages (r5 3.5).
    fn vehicle_cost(&self, kind: usize, parts: Option<&VehicleParts>) -> Result<i128, DataError> {
        let place = &self.state.places[self.home];
        let definition = &self.rules.vehicles[kind];
        let mut cost = match parts {
            Some(parts) => self.parts_price(parts)?,
            None => self.vehicle_price(kind)?,
        };
        // The hands' wages: the trader's own are not paid; otherwise the cheapest pop with enough at home, for the build's days.
        let days = u128::from(definition.build_hours.div_ceil(24).max(1));
        let own_home = place.pops[self.pop]
            .workers
            .saturating_sub(place.trade.held(self.pop));
        if own_home < definition.hands {
            let wage = (0..place.pops.len())
                .filter(|other| {
                    *other != self.pop
                        && place.pops[*other]
                            .workers
                            .saturating_sub(place.trade.held(*other))
                            >= definition.hands
                })
                .map(|other| {
                    u128::from(definition.hands)
                        * u128::from(trade::pop_wage(self.rules, place, other))
                        * days
                        / 30
                        + 1
                })
                .min();
            cost = cost.saturating_add(
                wage.map_or(i128::MAX, |wage| i128::try_from(wage).unwrap_or(i128::MAX)),
            );
        }
        Ok(cost)
    }

    /// The price at home of the parts a vehicle is to be made of (CK-731).
    fn parts_price(&self, parts: &VehicleParts) -> Result<i128, DataError> {
        let place = &self.state.places[self.home];
        let mut cost = 0_u128;
        for (_, part) in &parts.goods {
            cost = cost.saturating_add(u128::from(part.units) * price(place, part.index));
        }
        for part in &parts.animals {
            let good =
                trade::good_index(self.rules, &self.rules.herd_species[part.species].animal)?;
            cost = cost.saturating_add(part.worth(price(place, good)));
        }
        Ok(i128::try_from(cost).unwrap_or(i128::MAX))
    }

    /// As [`vehicle_price`], at home.
    pub(super) fn vehicle_price(&self, kind: usize) -> Result<i128, DataError> {
        vehicle_price(self.rules, &self.state.places[self.home], kind)
    }
}

/// A vehicle's price once: its inputs and its animal at home prices, with no wages (the opening's ranking, r141). No animal is chosen
/// for it yet, so it counts as a healthy one.
pub(crate) fn vehicle_price(
    rules: &Rules,
    place: &PlaceState,
    kind: usize,
) -> Result<i128, DataError> {
    let definition = &rules.vehicles[kind];
    let mut cost = 0_i128;
    for input in &definition.inputs {
        let (good, units) = match (&input.category, &input.good) {
            (Some(category), _) => {
                let mut best: Option<(u128, usize, u128)> = None;
                for (index, item) in rules.goods.iter().enumerate() {
                    let Some(units) = item.units_for_category(category, input.amount) else {
                        continue;
                    };
                    let value = units.saturating_mul(price(place, index));
                    if best.is_none_or(|(least, _, _)| value < least) {
                        best = Some((value, index, units));
                    }
                }
                let Some((_, index, units)) = best else {
                    return Ok(i128::MAX);
                };
                (index, units)
            }
            (None, Some(good)) => (trade::good_index(rules, good)?, u128::from(input.amount)),
            (None, None) => return Ok(i128::MAX),
        };
        cost = cost.saturating_add(
            i128::try_from(units.saturating_mul(price(place, good))).unwrap_or(i128::MAX),
        );
    }
    for animal in &definition.animals {
        let good = trade::good_index(rules, &animal.species)?;
        cost = cost.saturating_add(
            i128::try_from(u128::from(animal.count).saturating_mul(price(place, good)))
                .unwrap_or(i128::MAX),
        );
    }
    Ok(cost)
}
