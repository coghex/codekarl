//! Animals on offer or in payment (CK-881).
//!
//! One list names them, in the order in which they leave: where they stand, in what condition, and how many. Those that fetch the same are
//! shown as one ware, but each part is withdrawn from its own source and keeps its condition until it joins a herd.

use super::{DataError, GroupMarket, ParticipantKind, Sale, SourceDebit, Ware, missing_data};
use crate::animal_lots::{
    AnimalLot, Arrivals, Stand, first, heads, of_given_up_jobs, remove, take_first,
};
use crate::swap::Exchange;

/// Animals by what they fetch: each ware, with the lots that it is made of.
pub(super) type AnimalWares = Vec<(Ware, Vec<AnimalLot>)>;

/// The lots by what they fetch, in the order of the first of each.
fn wares(good: usize, lots: &[AnimalLot]) -> AnimalWares {
    let mut wares = Vec::<(Ware, Vec<AnimalLot>)>::new();
    for &lot in lots {
        let ware = Ware { good, pm: lot.pm() };
        match wares.iter_mut().find(|other| other.0 == ware) {
            Some((_, lots)) => lots.push(lot),
            None => wares.push((ware, vec![lot])),
        }
    }
    wares
}

fn counts(good: usize, lots: &[AnimalLot]) -> Vec<(Ware, u128)> {
    let wares = wares(good, lots).into_iter();
    wares.map(|(ware, lots)| (ware, heads(&lots))).collect()
}

/// What leaves with these animals, for the checks that read only the place and the number.
fn debit(animals: Vec<AnimalLot>) -> SourceDebit {
    let source = |lot: &AnimalLot| match lot.from {
        Stand::Building(building) => (building + 1, lot.heads),
        Stand::Job(_) | Stand::Apart => (0, lot.heads),
    };
    SourceDebit {
        sources: animals.iter().map(source).collect(),
        animals,
        ..SourceDebit::default()
    }
}

/// The first `units` of some lots, if there are so many.
fn exactly(mut lots: Vec<AnimalLot>, units: u64) -> Option<SourceDebit> {
    let taken = take_first(&mut lots, units.into());
    (heads(&taken) == u128::from(units)).then(|| debit(taken))
}

impl Sale {
    /// Takes animals that have left out of what is on offer.
    pub(super) fn withdraw(&mut self, gone: &[AnimalLot]) {
        remove(&mut self.animals, gone);
        self.amount = self.amount.min(heads(&self.animals));
    }
}

impl GroupMarket<'_> {
    /// A household's spare animals of a species: first the `own` ones that its given-up jobs hold, and then its parts of the herds.
    fn household_animals(
        &self,
        (lp, pop): (usize, usize),
        good: usize,
        species: usize,
        own: u128,
    ) -> Result<Vec<AnimalLot>, DataError> {
        let place = &self.places[lp];
        let mut lots = of_given_up_jobs(place, (pop, species), own);
        let exchange = self.exchange_for(lp);
        for &building in &self.pop_buildings[lp][pop] {
            let nominal = self.days[lp].parts.spare[building][pop][good];
            let heads = exchange.live_source_spare(place, building + 1, good, nominal)?;
            if heads > 0 {
                let conditions = &place.buildings[building].recipe_state.conditions;
                lots.push(AnimalLot {
                    from: Stand::Building(building),
                    points: conditions.points(species),
                    heads: u64::try_from(heads).unwrap_or(u64::MAX),
                });
            }
        }
        Ok(lots)
    }

    /// The animals of a species that a participant can sell, or pay with, when it wants to keep `want` of them. A caravan sells all that it
    /// brought.
    fn animals(
        &self,
        part: usize,
        good: usize,
        species: usize,
        want: u128,
    ) -> Result<Vec<AnimalLot>, DataError> {
        let part = self.participants[part];
        let day = &self.days[part.local_place];
        match part.kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                let visit = &day.visitors[visit_index];
                let hold = AnimalLot {
                    from: Stand::Apart,
                    points: visit.cargo_conditions.points(species),
                    heads: visit.cargo[good],
                };
                Ok(first(vec![hold], u128::MAX))
            }
            ParticipantKind::Pop(pop) => {
                let own = day.book.raw_position(pop, good).spare;
                let lots = self.household_animals((part.local_place, pop), good, species, own)?;
                let all = heads(&lots);
                Ok(first(lots, all.saturating_sub(want)))
            }
        }
    }

    /// The animals of a good that a participant can put up for sale and has not yet, by what they fetch, and how many it can sell of the
    /// good in all. Each ware is posted once, and again if a herd has come into another condition.
    pub(super) fn new_animals(
        &self,
        part: usize,
        good: usize,
        species: usize,
        wants: Option<&[u128]>,
    ) -> Result<(AnimalWares, u128), DataError> {
        let mut lots = self.animals(part, good, species, self.turn_want(part, good, wants))?;
        let surplus = heads(&lots);
        if let Some(posted) = self.posted_animals.get(&(part, good)) {
            lots.retain(|lot| {
                if posted.iter().any(|other| other.from == lot.from) {
                    !posted.iter().any(|other| other.is_as(lot))
                } else {
                    !posted.iter().any(|other| other.pm() == lot.pm())
                }
            });
        }
        Ok((wares(good, &lots), surplus))
    }

    /// What a participant can sell of each ware of a good, or pay with.
    pub(super) fn ware_surpluses(
        &self,
        part: usize,
        good: usize,
        wants: Option<&[u128]>,
    ) -> Result<Vec<(Ware, u128)>, DataError> {
        if let Some(species) = self.live[good] {
            let want = self.turn_want(part, good, wants);
            return Ok(counts(good, &self.animals(part, good, species, want)?));
        }
        let units = self.turn_surplus(part, good, wants)?;
        Ok(if units > 0 {
            vec![(good.into(), units)]
        } else {
            Vec::new()
        })
    }

    /// The animals of a sale that its seller still has past its own wants, where they stood and as they were when they were offered.
    fn still_on_offer(&self, sale: &Sale, species: usize) -> Result<Vec<AnimalLot>, DataError> {
        let want = self.participant_want(sale.seller, sale.good);
        let mut lots = self.animals(sale.seller, sale.good, species, want)?;
        for lot in &mut lots {
            let posted = sale.animals.iter().find(|posted| posted.is_as(lot));
            lot.heads = posted.map_or(0, |posted| posted.heads.min(lot.heads));
        }
        lots.retain(|lot| lot.heads > 0);
        Ok(lots)
    }

    /// What the seller of a sale has past its own wants of what is on offer there.
    pub(super) fn sale_surplus(&self, sale: &Sale) -> Result<u128, DataError> {
        match self.live[sale.good] {
            Some(species) => Ok(heads(&self.still_on_offer(sale, species)?)),
            None => self.participant_surplus(sale.seller, sale.good),
        }
    }

    /// Plans which of the animals on offer go to a buyer of `units`.
    pub(super) fn plan_animal_sale(
        &self,
        sale: &Sale,
        species: usize,
        units: u64,
    ) -> Result<Option<SourceDebit>, DataError> {
        Ok(exactly(self.still_on_offer(sale, species)?, units))
    }

    /// The wares in `units` of a good that a household may give, `own` of them out of its own store or its given-up jobs.
    pub(super) fn household_wares(
        &self,
        home: (usize, usize),
        good: usize,
        units: u128,
        own: u128,
    ) -> Result<Vec<(Ware, u128)>, DataError> {
        let Some(species) = self.live[good] else {
            return Ok(vec![(good.into(), units)]);
        };
        let lots = self.household_animals(home, good, species, own)?;
        Ok(counts(good, &first(lots, units)))
    }

    /// Plans which of a household's animals it pays with, of those that fetch what the ware does.
    pub(super) fn plan_animal_debit(
        &self,
        home: (usize, usize),
        ware: Ware,
        species: usize,
        units: u64,
        own: u128,
    ) -> Result<Option<SourceDebit>, DataError> {
        let mut lots = self.household_animals(home, ware.good, species, own)?;
        lots.retain(|lot| lot.pm() == ware.pm);
        Ok(exactly(lots, units))
    }

    /// The same for a caravan, which has them all in one hold.
    pub(super) fn plan_hold_debit(
        &self,
        part: usize,
        ware: Ware,
        species: usize,
        units: u64,
    ) -> Result<Option<SourceDebit>, DataError> {
        let mut lots = self.animals(part, ware.good, species, 0)?;
        lots.retain(|lot| lot.pm() == ware.pm);
        Ok(exactly(lots, units))
    }

    /// Takes the planned animals from where a household has them. Each source is checked again, and keeps its animals apart.
    pub(super) fn debit_animals(
        &mut self,
        (lp, pop): (usize, usize),
        good: usize,
        species: usize,
        animals: &[AnimalLot],
    ) -> Result<Arrivals, DataError> {
        let locks = self.days[lp].estate_locks.clone();
        let exchange = Exchange {
            rules: self.rules,
            estate_locks: Some(&locks),
            accounts: true,
            kept: crate::food_plan::Kept::default(),
        };
        let mut leaving = Arrivals::default();
        for lot in animals {
            let taken = exchange.pay_animals(&mut self.places[lp], pop, species, lot)?;
            leaving.push(lot.from, taken);
            let day = &mut self.days[lp];
            let spare = match lot.from {
                Stand::Building(building) => &mut day.parts.spare[building][pop][good],
                Stand::Job(_) | Stand::Apart => &mut day.book.holding[pop][good],
            };
            *spare = spare.checked_sub(lot.heads.into()).ok_or_else(|| {
                missing_data("swap.pair".into(), "more animals leave than were spare")
            })?;
        }
        Ok(leaving)
    }

    /// Brings a visitor the animals that it bought, or was paid with, all those of a species at once.
    pub(super) fn credit_hold(
        &mut self,
        (lp, visit): (usize, usize),
        good: usize,
        species: usize,
        animals: crate::herd_condition::HerdTransfer,
    ) -> Result<(), DataError> {
        let visit = &mut self.days[lp].visitors[visit];
        let starved = visit
            .received_herd(self.rules, species, good)
            .put(animals)?;
        let place = &mut self.places[lp];
        crate::herd_condition::record_starved(self.rules, place, None, species, starved)
    }
}
