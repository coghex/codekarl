//! A place's supper: its homes' shares, the keeper's work, the second helpings (CK-793), what the hungry eat before it spoils (CK-832) and the
//! last resort (CK-895), in that order, and the evening's rows of the ledger.

use super::{
    BTreeMap, DailyConsumptionLedger, DataError, Date, PlaceState, Rules, contracts, daily_ledger,
    evening_keeping, food_energy::supper, meal_energy::credit_meal, missing_data,
    supper_state::SupperPlace, total_stored_goods,
};
use crate::supper_state::{SupperState, fail, household_pantries};

/// What the evening has moved out of a place's stores and into them, by good.
#[derive(Clone, Debug)]
pub struct Moves {
    /// Units opened for meals.
    pub opened: Vec<u64>,
    /// Units that the ticks of the stores used up.
    pub ticked: Vec<u64>,
    /// What the animals that the hungry killed gave.
    pub butchered: Vec<u64>,
    /// What the homes made from the day's meals.
    pub made: Vec<u64>,
    /// What came out of vehicles that the homes took apart.
    pub taken_apart: Vec<u64>,
    /// What spoiled or found no room.
    pub lost: Vec<u64>,
}

impl Moves {
    /// What the ledger of the day has counted until now.
    #[must_use]
    pub fn so_far(ledger: &DailyConsumptionLedger) -> Self {
        Self {
            opened: ledger.opened.clone(),
            ticked: ledger.ticked.clone(),
            butchered: ledger.butchered.clone(),
            made: ledger.made.clone(),
            taken_apart: ledger.taken_apart.clone(),
            lost: ledger.lost.clone(),
        }
    }

    /// What was moved after `before`. None if something moved back.
    #[must_use]
    pub fn since(&self, before: &Self) -> Option<Self> {
        let less = |now: &[u64], before: &[u64]| -> Option<Vec<u64>> {
            now.iter()
                .zip(before)
                .map(|(now, before)| now.checked_sub(*before))
                .collect()
        };
        Some(Self {
            opened: less(&self.opened, &before.opened)?,
            ticked: less(&self.ticked, &before.ticked)?,
            butchered: less(&self.butchered, &before.butchered)?,
            made: less(&self.made, &before.made)?,
            taken_apart: less(&self.taken_apart, &before.taken_apart)?,
            lost: less(&self.lost, &before.lost)?,
        })
    }

    /// The moves as a part of the ledger of the day, from `opening` to `closing`. None if an amount is too large.
    #[must_use]
    pub fn segment(
        self,
        phase: daily_ledger::Phase,
        opening: Vec<u64>,
        closing: Vec<u64>,
    ) -> Option<daily_ledger::Segment> {
        let mut entered = BTreeMap::from([("emergency butchering".into(), self.butchered)]);
        if self.made.iter().any(|&units| units > 0) {
            entered.insert("made from meals".into(), self.made);
        }
        if self.taken_apart.iter().any(|&units| units > 0) {
            entered.insert("vehicles taken apart".into(), self.taken_apart);
        }
        let segment = daily_ledger::Segment {
            phase,
            opening,
            entered,
            left: BTreeMap::from([
                ("goods opened".into(), self.opened),
                ("goods ticked".into(), self.ticked),
                ("overflow lost".into(), self.lost),
            ]),
            closing,
        };
        segment.reconciles().then_some(segment)
    }
}

/// A place's evening up to the third pass, for its rows of the ledger.
pub struct FirstRows {
    /// What the first pass moved.
    before_keeper: Moves,
    after_first_pass: Vec<u64>,
    kept: daily_ledger::Segment,
    /// The units of each good that were opened in the last helping.
    early: Vec<u64>,
}

impl FirstRows {
    /// The evening's rows: the hours since noon, the meal before the keeper, the keeper's work, and what was moved after it, with the lords'
    /// winter meal at this place. Each opens with what the one before it closed with. `moved` is what all the meals moved.
    #[must_use]
    pub fn rows(
        self,
        saved: &SupperPlace,
        opening: Vec<u64>,
        moved: &Moves,
        closing: Vec<u64>,
    ) -> Option<[daily_ledger::Segment; 4]> {
        let after = moved.since(&self.before_keeper)?;
        let interval = saved.interval(opening.clone())?;
        let meal = self.before_keeper.segment(
            daily_ledger::Phase::Supper,
            opening,
            self.after_first_pass,
        )?;
        let mut helpings = after.segment(
            daily_ledger::Phase::Helpings,
            self.kept.closing.clone(),
            closing,
        )?;
        if self.early.iter().any(|&units| units > 0) {
            let opened = helpings.left.get_mut("goods opened")?;
            for (opened, early) in opened.iter_mut().zip(&self.early) {
                *opened = opened.checked_sub(*early)?;
            }
            let early = ("eaten before spoilage".into(), self.early);
            helpings.left.extend([early]);
        }
        Some([interval, meal, self.kept, helpings])
    }
}

/// What a place's evening gives besides its changed stores.
pub struct Served {
    /// What the takes of the evening changed besides the place and its ledger.
    pub evening: supper::Evening,
    /// How much of its need each home had eaten of food, in thousandths.
    pub intake: Vec<u16>,
    /// The rows of the ledger for the evening.
    pub rows: FirstRows,
}

/// Feeds a place's homes in three passes, each through all homes before the next begins. Then the hungry eat what would spoil in the
/// buildings, and each home's day of food is settled once.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[expect(
    clippy::too_many_arguments,
    reason = "The passes share the place's rights, holds, day and ledger."
)]
pub fn serve<'c>(
    rules: &Rules,
    place: &mut PlaceState,
    book: &contracts::ContractBook,
    date: Date,
    table: &supper::Table<'_>,
    keeping: &[evening_keeping::EveningWork],
    (locks, allowances): (contracts::PlaceEstateLocks, Vec<Vec<u64>>),
    culture: impl Fn(&str) -> Option<&'c [crate::culture_goods::CultureGood]>,
    ledger: &mut DailyConsumptionLedger,
) -> Result<Served, DataError> {
    let fail = || missing_data("food.supper".into(), "invalid food cohort or arithmetic");
    let before = Moves::so_far(ledger);
    let mut evening = table.lay(place, locks, allowances).ok_or_else(fail)?;
    let mut meals = Vec::with_capacity(place.pops.len());
    for pop in 0..place.pops.len() {
        meals.push(if table.no_supper[pop] {
            None
        } else {
            // None too for a home with nobody to eat.
            let culture = culture(&place.pops[pop].culture);
            let begun = table.begin(place, &mut evening, pop, culture, ledger);
            begun.ok_or_else(fail)?
        });
    }
    let before_keeper = Moves::so_far(ledger).since(&before).ok_or_else(fail)?;
    let after_first_pass = total_stored_goods(rules, place)?;
    let salted = crate::salting::good(rules).filter(|_| !keeping.is_empty());
    let on_plates = salted.map_or(0, |good| {
        let plates = meals.iter().flatten();
        plates.map(|meal| u128::from(meal.on_plate(good))).sum()
    });
    let kept = evening_keeping::work_place(
        rules,
        place,
        book,
        table.prices,
        date,
        keeping,
        after_first_pass.clone(),
        on_plates,
    )?;
    if !keeping.is_empty() {
        let locks = contracts::PlaceEstateLocks::snapshot(place, book)
            .ok_or_else(|| missing_data("consumption.estate".into(), "invalid estate locks"))?;
        crate::food_plan::tell(rules, place, &locks);
        table
            .after_keeper(place, &mut evening, locks, &kept.received)
            .ok_or_else(fail)?;
    }
    for (pop, meal) in meals.iter_mut().enumerate() {
        if let Some(meal) = meal {
            let eaten = table.finish(place, &mut evening, pop, meal, ledger);
            eaten.ok_or_else(fail)?;
        }
    }
    let ordinary = ledger.opened.clone();
    let helpings = table.last_helping(place, &mut evening, &meals, ledger);
    let mut helpings = helpings.ok_or_else(fail)?;
    let early: Vec<_> = ledger
        .opened
        .iter()
        .zip(&ordinary)
        .map(|(now, before)| now - before)
        .collect();
    if !helpings.balance(rules, &early) {
        return Err(fail());
    }
    table
        .last_resort(place, &mut evening, &mut meals, &helpings, culture, ledger)
        .ok_or_else(fail)?;
    let mut intake = vec![0; place.pops.len()];
    for (pop, meal) in meals.into_iter().enumerate() {
        if table.no_supper[pop] {
            continue;
        }
        let helping = helpings.plates.remove(&pop);
        let meal = table.settle(place, &evening, pop, meal, helping, ledger);
        credit_meal(rules, place, pop, &meal.ok_or_else(fail)?, ledger)?;
        intake[pop] = place.pops[pop].consumption.food_part_pm;
    }
    Ok(Served {
        evening,
        intake,
        rows: FirstRows {
            before_keeper,
            after_first_pass,
            kept: kept.segment,
            early,
        },
    })
}

/// Keep what the noon leaves at each place, from which the supper goes on.
///
/// # Errors
/// Returns an error if the supper does not fit the places.
// The closing boundary is captured after the daily ledger and all
// intervening noon transactions have been reconciled.
pub fn finish_noon(
    supper: &mut SupperState,
    rules: &Rules,
    places: &[PlaceState],
) -> Result<(), DataError> {
    let Some(pending) = supper.pending.as_mut() else {
        return Ok(());
    };
    for place in places {
        let row = pending.places.get_mut(&place.id).ok_or_else(fail)?;
        row.noon_close = total_stored_goods(rules, place)?;
        row.noon_pantry = household_pantries(rules, place)?;
        row.keeping = evening_keeping::at_close(rules, place, std::mem::take(&mut row.keeping))?;
        row.allowances
            .retain(|id, _| place.pops.iter().any(|pop| pop.id == *id));
        if let Some(stage) = &mut row.stage {
            stage.retain_live(place);
        }
    }
    Ok(())
}
