//! What a building pays its homes at payday, planned on quantities and claims alone before anything moves.
//!
//! A building keeps the inputs of its next thirty days (CK-795). Hired homes are paid from the rest of its store first, and from the
//! inputs only when no more whole units of the rest fit. They may always take food. Working owners leave the whole month in the store.

use super::{
    BuildingState, DataError, Rules, building_records, church_light, contracts::PlaceEstateLocks,
    daily_production, missing_data, supply, wages,
};

/// Where the units of a payment come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    /// The fresh clip, which is not in the store yet.
    Clip,
    /// What the building made this month.
    Made,
    /// What it held before.
    Old,
}

impl Source {
    const ALL: [Self; 3] = [Self::Clip, Self::Made, Self::Old];
}

/// Units by source and good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Lots([Vec<u64>; 3]);

impl Lots {
    /// What the building may pay with: the clip and its store, less all holds. Live animals pay nobody.
    pub(super) fn of(
        rules: &Rules,
        building: &BuildingState,
        building_index: usize,
        clip: &[u64],
        locks: &PlaceEstateLocks,
    ) -> Result<Self, DataError> {
        let fault = || missing_data("wages.estate".into(), "invalid building lock");
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        let mut lots = Self([
            vec![0; clip.len()],
            vec![0; clip.len()],
            vec![0; clip.len()],
        ]);
        for (good, (&clip, &physical)) in clip.iter().zip(physical).enumerate() {
            let animal = &rules.goods[good].id;
            if rules.herd_species.iter().any(|kind| kind.animal == *animal) {
                continue;
            }
            let id = u32::try_from(good)
                .map_err(|_| missing_data("wages.estate".into(), "good index overflow"))?;
            let split = locks
                .building_good_split(building_index, id)
                .ok_or_else(fault)?;
            let made = building.monthly_make.get(&id).copied().unwrap_or(0);
            lots.0[Source::Clip as usize][good] = clip;
            lots.0[Source::Made as usize][good] = made.checked_sub(split.made).ok_or_else(fault)?;
            lots.0[Source::Old as usize][good] = physical
                .checked_sub(made)
                .and_then(|old| old.checked_sub(split.old))
                .ok_or_else(fault)?;
        }
        Ok(lots)
    }

    /// Part `kept` units of each good from these lots, old stock first and then what was made. The clip is never kept.
    fn part(&mut self, kept: impl IntoIterator<Item = u64>) -> Self {
        let mut apart = Self(self.0.each_ref().map(|row| vec![0; row.len()]));
        for (good, mut left) in kept.into_iter().enumerate() {
            for source in [Source::Old, Source::Made] {
                let held = &mut self.0[source as usize][good];
                let units = left.min(*held);
                *held -= units;
                left -= units;
                apart.0[source as usize][good] = units;
            }
        }
        apart
    }

    /// Put these lots together with others of the same building.
    fn join(&mut self, others: &Self) {
        for (row, others) in self.0.iter_mut().zip(&others.0) {
            for (units, other) in row.iter_mut().zip(others) {
                *units += other;
            }
        }
    }
}

/// Units of one good from one source, by home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Payment {
    /// Whether it pays hired homes and not the owners.
    pub(super) hired: bool,
    pub(super) source: Source,
    pub(super) good: usize,
    pub(super) units: Vec<u64>,
}

/// Pay `claims` from `lots`, source by source and in the order of the goods, as far as whole units fit.
pub(super) fn pay(
    prices: &[u64],
    lots: &mut Lots,
    claims: &mut [u64],
    hired: bool,
    payments: &mut Vec<Payment>,
) -> Result<(), DataError> {
    for source in Source::ALL {
        // Owners never take old stock for their work.
        if !hired && source == Source::Old {
            continue;
        }
        for (good, held) in lots.0[source as usize].iter_mut().enumerate() {
            let price = *prices
                .get(good)
                .ok_or_else(|| missing_data("wages.prices".into(), "missing price"))?;
            if *held == 0 {
                continue;
            }
            let units = wages::allocate_claims(claims, price, *held);
            let spent = units.iter().sum::<u64>();
            if spent == 0 {
                continue;
            }
            *held -= spent;
            for (claim, units) in claims.iter_mut().zip(&units) {
                *claim -= units * price;
            }
            payments.push(Payment {
                hired,
                source,
                good,
                units,
            });
        }
    }
    Ok(())
}

/// The hired homes' payments of one payday, and what they leave.
#[derive(Clone, Debug)]
struct Hired {
    payments: Vec<Payment>,
    /// What stays owing of the arrears and of the month's pay.
    owing: [Vec<u64>; 2],
    left: Lots,
}

impl Hired {
    /// Settle the arrears and then the month's pay, each from `free` first and then from `kept`.
    fn plan(
        prices: &[u64],
        mut free: Lots,
        mut kept: Lots,
        claims: &[Vec<u64>; 2],
    ) -> Result<Self, DataError> {
        let mut payments = Vec::new();
        let mut owing = claims.clone();
        for claims in &mut owing {
            pay(prices, &mut free, claims, true, &mut payments)?;
            pay(prices, &mut kept, claims, true, &mut payments)?;
        }
        free.join(&kept);
        Ok(Self {
            payments,
            owing,
            left: free,
        })
    }

    fn owed(claims: &[Vec<u64>; 2], home: usize) -> u128 {
        claims.iter().map(|claims| u128::from(claims[home])).sum()
    }

    /// Whether this leaves some home owed more than `other` does by over a hundredth of its claim.
    fn owes_too_much(&self, other: &Self, claims: &[Vec<u64>; 2]) -> bool {
        (0..claims[0].len()).any(|home| {
            let more = Self::owed(&self.owing, home).saturating_sub(Self::owed(&other.owing, home));
            100 * more > Self::owed(claims, home)
        })
    }
}

/// All payments of one building's payday, in the order in which they are booked.
pub(super) struct Payday {
    pub(super) payments: Vec<Payment>,
    /// What stays owing to the hired homes, of the arrears and of the month's pay.
    pub(super) owing: [Vec<u64>; 2],
}

/// Plan a payday: the hired homes' `claims`, arrears first, and then the owners' pay for their own work. `kept` is the building's own
/// month of inputs by good.
pub(super) fn plan(
    rules: &Rules,
    prices: &[u64],
    lots: Lots,
    kept: &[u64],
    claims: &[Vec<u64>; 2],
    mut owners: Vec<u64>,
) -> Result<Payday, DataError> {
    let nothing = Lots(lots.0.each_ref().map(|row| vec![0; row.len()]));
    let mut free = lots.clone();
    let goods = kept.iter().zip(&rules.goods);
    let kept_from_hired =
        free.part(goods.map(|(&units, good)| if good.food_value() > 0 { 0 } else { units }));
    let mut hired = if kept_from_hired == nothing {
        Hired::plan(prices, free, nothing, claims)?
    } else {
        let sparing = Hired::plan(prices, free, kept_from_hired, claims)?;
        if sparing.owing.iter().flatten().any(|&owed| owed > 0) {
            // A whole tool may pay a debt that smaller goods leave a part of.
            let usual = Hired::plan(prices, lots, nothing, claims)?;
            if sparing.owes_too_much(&usual, claims) {
                usual
            } else {
                sparing
            }
        } else {
            sparing
        }
    };
    hired.left.part(kept.iter().copied());
    pay(
        prices,
        &mut hired.left,
        &mut owners,
        false,
        &mut hired.payments,
    )?;
    Ok(Payday {
        payments: hired.payments,
        owing: hired.owing,
    })
}

/// The units of each good that a building keeps at payday for its next thirty days, out of its store less all holds: the inputs of its work
/// and its upkeep, and then the light for its services if it has `lamps` (CK-801).
///
/// # Errors
/// Returns an error if the building's needs cannot be reckoned.
pub fn month_of_inputs(
    rules: &Rules,
    building: &BuildingState,
    building_index: usize,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
    lamps: Option<u64>,
) -> Result<Vec<u64>, DataError> {
    let nothing = vec![0; rules.goods.len()];
    if !building_records::keeps_a_month(building) {
        return Ok(nothing);
    }
    let lots = Lots::of(rules, building, building_index, &nothing, locks)?;
    let store = lots.0[Source::Made as usize]
        .iter()
        .zip(&lots.0[Source::Old as usize])
        .map(|(made, old)| made + old)
        .collect::<Vec<_>>();
    let mut kept = supply::reserve::month_at_payday(rules, building, year, prices, &store)?;
    if let Some(lamps) = lamps {
        let free = |good: usize| store[good].saturating_sub(kept[good]);
        let (light, _) = church_light::kept(rules, building, lamps, year, prices, free);
        for (good, units) in light {
            kept[good] += units;
        }
    }
    Ok(kept)
}

impl From<Source> for daily_production::DrawSource {
    /// What was made this month is taken from what was made alone, and old stock from old stock.
    fn from(source: Source) -> Self {
        match source {
            Source::Made => Self::Owner,
            Source::Clip | Source::Old => Self::Ordinary,
        }
    }
}
