//! Which group is offered what, in which order, and what it eats of it in the end (CK-887).

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;

use super::{
    Table, fail,
    ration::{self, Ask, Lack},
    unit_ticks,
};
use crate::{DataError, Job, PlaceState, Rules, food_plan::GrainSource};

/// Whose animals a group are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Home {
    /// The herd of a building.
    Building(usize),
    /// Animals held for a job of this pop, by the order of the job.
    Lot {
        /// The place of the job among the jobs.
        job: usize,
        /// The pop that holds the animals.
        pop: usize,
    },
    /// The team of a vehicle of this pop, by the order of the vehicle (CK-882).
    Team {
        /// The place of the vehicle among the vehicles.
        vehicle: usize,
        /// The pop that holds the vehicle.
        pop: usize,
    },
}

impl Home {
    /// Whether these animals are fed before the others: those of a vehicle, and those held to pull one.
    pub(crate) fn in_harness(self, place: &PlaceState) -> bool {
        match self {
            Self::Building(_) => false,
            Self::Lot { job, .. } => place.trade.jobs.get(job).is_some_and(Job::for_harness),
            Self::Team { .. } => true,
        }
    }

    /// The pop whose animals they are, if they are of one.
    pub(crate) fn pop(self) -> Option<usize> {
        match self {
            Self::Building(_) => None,
            Self::Lot { pop, .. } | Self::Team { pop, .. } => Some(pop),
        }
    }
}

/// The animals of one species in one place to stand, which grazing has left hungry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eater {
    /// Whose they are.
    pub home: Home,
    /// Their species, by its place among the species of the rules.
    pub species: usize,
    /// How many they are.
    pub heads: u64,
    /// What they have grazed, in days of one head.
    pub grazed: ExactRatio,
}

/// Free feed of one good that lies together and belongs to one pop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Lot {
    pub(super) source: GrainSource,
    /// Whether it has been opened before.
    pub(super) open: bool,
    pub(super) ticks: u128,
}

/// The lots of one good in the order in which they are drawn, all that is open first. Those of one row give in proportion to what they have.
pub(super) type Rows = Vec<Vec<usize>>;

/// Feed that may go to the same groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pool {
    pub(super) eaters: Vec<usize>,
    pub(super) rows: BTreeMap<usize, Rows>,
}

/// Feed of one good that is set aside for a group in one round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Award {
    pub(super) pool: usize,
    step: usize,
    good: usize,
    ticks: u128,
}

/// What is set aside by group, and what each pool gives for it by lot.
pub(super) type Offered = (Vec<Vec<Award>>, Vec<BTreeMap<usize, u128>>);

/// A group at its meal: what it still lacks and what each feed may still cover.
struct Meal<'a> {
    table: &'a Table,
    species: usize,
    lack: Lack,
    /// What the feeds of each step may cover together.
    together: Vec<ExactRatio>,
    alone: BTreeMap<usize, ExactRatio>,
    eaten: ExactRatio,
}

impl<'a> Meal<'a> {
    fn new(table: &'a Table, species: usize, heads: u64, grazed: &ExactRatio) -> Self {
        let (units, feeds) = &table.species[species];
        let lack = Lack::after_grazing(heads, *units, grazed);
        let limit = |good: &usize| lack.limit(feeds[good].most_pct);
        Self {
            table,
            species,
            together: table.steps.iter().map(|step| limit(&step[0])).collect(),
            alone: feeds.keys().map(|good| (*good, limit(good))).collect(),
            lack,
            eaten: ExactRatio::ZERO,
        }
    }

    fn ask(&self, step: usize, good: usize) -> Result<Ask, DataError> {
        let worth = self.table.species[self.species].1[&good];
        let limits = [&self.together[step], &self.alone[&good]];
        Ask::of(&self.lack, worth, &limits).ok_or_else(fail)
    }

    fn eat(&mut self, step: usize, good: usize, eaten: &ExactRatio) {
        let alone = self.alone.get_mut(&good).expect("every feed has a limit");
        ration::eat(
            &mut self.lack,
            &mut [&mut self.together[step], alone],
            eaten,
        );
        self.eaten += eaten;
    }
}

/// Offers the pools in their order to the groups.
pub(super) fn offer(
    rules: &Rules,
    table: &Table,
    prices: &[u64],
    eaters: &[Eater],
    pools: &[Pool],
    lots: &[Lot],
) -> Result<Offered, DataError> {
    let mut left = lots.iter().map(|lot| lot.ticks).collect::<Vec<_>>();
    let mut given = vec![BTreeMap::new(); pools.len()];
    let mut awards = vec![Vec::new(); eaters.len()];
    let mut meals = eaters
        .iter()
        .map(|eater| Meal::new(table, eater.species, eater.heads, &eater.grazed))
        .collect::<Vec<_>>();
    for (number, pool) in pools.iter().enumerate() {
        for (step, goods) in table.steps.iter().enumerate() {
            let there = |good: usize, left: &[u128]| {
                let rows = pool.rows.get(&good).into_iter().flatten();
                rows.flatten().map(|&lot| left[lot]).sum::<u128>()
            };
            let present = goods.iter().filter(|&&good| there(good, &left) > 0);
            let present = present.copied().collect::<Vec<_>>();
            if present.is_empty() {
                continue;
            }
            let order = pool.eaters.iter().map(|&eater| {
                let feeds = &table.species[eaters[eater].species].1;
                cheapest_first(rules, prices, feeds, &present)
            });
            let order = order.collect::<Result<Vec<_>, _>>()?;
            for round in 0..present.len() {
                // All requests of a round are known before any of them is met.
                let mut asked = BTreeMap::<usize, Vec<(usize, Ask)>>::new();
                for (&eater, order) in pool.eaters.iter().zip(&order) {
                    let Some(&good) = order.get(round) else {
                        continue;
                    };
                    let ask = meals[eater].ask(step, good)?;
                    if ask.ticks > 0 {
                        asked.entry(good).or_default().push((eater, ask));
                    }
                }
                for (good, asks) in asked {
                    let wanted = asks.iter().map(|(_, ask)| ask.ticks).collect::<Vec<_>>();
                    let shares = ration::divide(there(good, &left), &wanted).ok_or_else(fail)?;
                    let all = shares.iter().sum();
                    let unit = unit_ticks(rules, good)?.into();
                    for (lot, part) in draw(lots, &pool.rows[&good], unit, all, |lot| left[lot])? {
                        left[lot] -= part;
                        *given[number].entry(lot).or_default() += part;
                    }
                    for ((eater, ask), ticks) in asks.into_iter().zip(shares) {
                        if ticks > 0 {
                            meals[eater].eat(step, good, &ask.eaten(ticks));
                            awards[eater].push(Award {
                                pool: number,
                                step,
                                good,
                                ticks,
                            });
                        }
                    }
                }
            }
        }
    }
    Ok((awards, given))
}

/// The feeds that a species can use, by what a useful unit costs, then the one that spoils first, then the order of the goods.
fn cheapest_first(
    rules: &Rules,
    prices: &[u64],
    feeds: &BTreeMap<usize, ration::Worth>,
    goods: &[usize],
) -> Result<Vec<usize>, DataError> {
    let units = |good: usize| {
        let kilos = u128::from(rules.goods[good].weight_g);
        kilos.checked_mul(feeds[&good].units_per_kg.into())
    };
    let mut rows = Vec::with_capacity(goods.len());
    for &good in goods {
        let units = units(good).ok_or_else(fail)?;
        if units > 0 {
            let price = u128::from(*prices.get(good).ok_or_else(fail)?);
            rows.push((ExactRatio::from_unsigned(price, units), good));
        }
    }
    rows.sort_by(|(a, x), (b, y)| {
        let sooner = rules.goods[*y].spoil_ppm.cmp(&rules.goods[*x].spoil_ppm);
        a.cmp(b).then(sooner).then(x.cmp(y))
    });
    Ok(rows.into_iter().map(|(_, good)| good).collect())
}

/// Takes `ticks` of a good, whose whole units have `unit`, out of the lots of a pool, which `have` as much: what was open before, then the
/// rest of units that others have opened by now, and then no more whole units than it needs. Within a row open feed goes in proportion to what
/// each lot has, and so do the units.
pub(super) fn draw(
    lots: &[Lot],
    rows: &Rows,
    unit: u128,
    ticks: u128,
    have: impl Fn(usize) -> u128,
) -> Result<Vec<(usize, u128)>, DataError> {
    let mut drawing = Drawing {
        lots,
        ticks,
        from: Vec::new(),
    };
    drawing.loose(rows, &have, true)?;
    drawing.loose(rows, &|lot| have(lot) % unit, false)?;
    drawing.whole(rows, &have, unit)?;
    drawing.done()
}

/// The same out of what was promised to a herd of each lot, when it may need less by now. The part of a unit that was promised goes last, so
/// that no more units are opened than the herd needs.
pub(super) fn draw_promised(
    lots: &[Lot],
    rows: &Rows,
    unit: u128,
    ticks: u128,
    promised: impl Fn(usize) -> u128,
) -> Result<Vec<(usize, u128)>, DataError> {
    let mut drawing = Drawing {
        lots,
        ticks,
        from: Vec::new(),
    };
    drawing.loose(rows, &promised, true)?;
    drawing.whole(rows, &promised, unit)?;
    drawing.loose(rows, &|lot| promised(lot) % unit, false)?;
    drawing.done()
}

/// Feed of one good on its way out of the lots.
struct Drawing<'a> {
    lots: &'a [Lot],
    /// What is still to come.
    ticks: u128,
    /// The ticks by lot. A lot may stand here twice.
    from: Vec<(usize, u128)>,
}

impl Drawing<'_> {
    fn of<'b>(&self, row: &'b [usize], open: bool) -> impl Iterator<Item = usize> + use<'b, '_> {
        let lots = self.lots;
        row.iter()
            .copied()
            .filter(move |&lot| lots[lot].open == open)
    }

    /// Takes loose feed out of the lots that were `open` before, or out of the others.
    fn loose(
        &mut self,
        rows: &Rows,
        have: &impl Fn(usize) -> u128,
        open: bool,
    ) -> Result<(), DataError> {
        for row in rows {
            let held = self.of(row, open).map(have).collect::<Vec<_>>();
            let part = self.ticks.min(held.iter().sum());
            if part > 0 {
                let parts = ration::divide(part, &held).ok_or_else(fail)?;
                let parts = self.of(row, open).zip(parts).collect::<Vec<_>>();
                self.from.extend(parts.into_iter().filter(|row| row.1 > 0));
                self.ticks -= part;
            }
        }
        Ok(())
    }

    /// Takes whole units. What the last of them has too much stays in the last lot that gives any.
    fn whole(
        &mut self,
        rows: &Rows,
        have: &impl Fn(usize) -> u128,
        unit: u128,
    ) -> Result<(), DataError> {
        for row in rows {
            let held = self.of(row, false).map(|lot| have(lot) / unit);
            let held = held.collect::<Vec<_>>();
            let units = self.ticks.div_ceil(unit).min(held.iter().sum());
            if units > 0 {
                let parts = ration::divide(units, &held).ok_or_else(fail)?;
                let parts = self.of(row, false).zip(parts).filter(|row| row.1 > 0);
                let mut parts = parts
                    .map(|(lot, units)| (lot, units * unit))
                    .collect::<Vec<_>>();
                let too_much = (units * unit).saturating_sub(self.ticks);
                parts.last_mut().ok_or_else(fail)?.1 -= too_much;
                self.from.extend(parts);
                self.ticks -= units * unit - too_much;
            }
        }
        Ok(())
    }

    fn done(self) -> Result<Vec<(usize, u128)>, DataError> {
        if self.ticks > 0 {
            Err(fail())
        } else {
            Ok(self.from)
        }
    }
}

/// What a group eats: the days of one head that it covers, and the ticks by pool and good.
type Eaten = (ExactRatio, Vec<((usize, usize), u128)>);

/// What `heads` animals of a group eat of what was set aside for it when it had more: the same rounds with their own need and limits.
/// Nobody eats more than was set aside.
pub(super) fn eaten(
    table: &Table,
    eater: &Eater,
    heads: u64,
    awards: &[Award],
) -> Result<Eaten, DataError> {
    let mut meal = Meal::new(table, eater.species, heads, &eater.grazed);
    let mut used = Vec::new();
    for award in awards {
        let ask = meal.ask(award.step, award.good)?;
        let ticks = ask.ticks.min(award.ticks);
        meal.eat(award.step, award.good, &ask.eaten(ticks));
        if ticks > 0 {
            used.push(((award.pool, award.good), ticks));
        }
    }
    let units = table.species[eater.species].0;
    Ok((Lack::head_days(units, &meal.eaten), used))
}
