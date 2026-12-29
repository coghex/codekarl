//! A place's supper: its homes' shares, the keeper's work and the second helpings, in that order (CK-793), and the evening's rows of the
//! ledger.

use super::{
    BTreeMap, DailyConsumptionLedger, DataError, Date, PlaceState, Rules, contracts, daily_ledger,
    evening_keeping, food_energy::supper, meal_energy::credit_meal, missing_data,
    supper_state::SupperPlace, total_stored_goods,
};

/// What the evening has moved out of a place's stores and into them, by good.
#[derive(Clone, Debug)]
pub(super) struct Moves {
    pub(super) opened: Vec<u64>,
    pub(super) ticked: Vec<u64>,
    pub(super) butchered: Vec<u64>,
    pub(super) lost: Vec<u64>,
}

impl Moves {
    pub(super) fn so_far(ledger: &DailyConsumptionLedger) -> Self {
        Self {
            opened: ledger.opened.clone(),
            ticked: ledger.ticked.clone(),
            butchered: ledger.butchered.clone(),
            lost: ledger.lost.clone(),
        }
    }

    /// What was moved after `before`. None if something moved back.
    pub(super) fn since(&self, before: &Self) -> Option<Self> {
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
            lost: less(&self.lost, &before.lost)?,
        })
    }

    pub(super) fn segment(
        self,
        phase: daily_ledger::Phase,
        opening: Vec<u64>,
        closing: Vec<u64>,
    ) -> Option<daily_ledger::Segment> {
        let segment = daily_ledger::Segment {
            phase,
            opening,
            entered: BTreeMap::from([("emergency butchering".into(), self.butchered)]),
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
pub(super) struct FirstRows {
    /// What the first pass moved.
    before_keeper: Moves,
    after_first_pass: Vec<u64>,
    kept: daily_ledger::Segment,
}

impl FirstRows {
    /// The evening's rows: the hours since noon, the meal before the keeper, the keeper's work, and what was moved after it, with the lords'
    /// winter meal at this place. Each opens with what the one before it closed with. `moved` is what all the meals moved.
    pub(super) fn rows(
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
        let helpings = after.segment(
            daily_ledger::Phase::Helpings,
            self.kept.closing.clone(),
            closing,
        )?;
        Some([interval, meal, self.kept, helpings])
    }
}

/// What a place's evening gives besides its changed stores.
pub(super) struct Served {
    pub(super) evening: supper::Evening,
    pub(super) intake: Vec<u16>,
    pub(super) rows: FirstRows,
}

/// Feeds a place's homes in three passes, each through all homes before the next begins.
#[expect(
    clippy::too_many_arguments,
    reason = "The passes share the place's rights, holds, day and ledger."
)]
pub(super) fn serve<'c>(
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
            let culture = culture(&place.pops[pop].culture);
            let begun = table.begin(place, &mut evening, pop, culture, ledger);
            Some(begun.ok_or_else(fail)?)
        });
    }
    let before_keeper = Moves::so_far(ledger).since(&before).ok_or_else(fail)?;
    let after_first_pass = total_stored_goods(rules, place)?;
    let kept = evening_keeping::work_place(
        rules,
        place,
        book,
        table.prices,
        date,
        keeping,
        after_first_pass.clone(),
    )?;
    if !keeping.is_empty() {
        let locks = contracts::PlaceEstateLocks::snapshot(place, book)
            .ok_or_else(|| missing_data("consumption.estate".into(), "invalid estate locks"))?;
        table
            .after_keeper(place, &mut evening, locks, &kept.received)
            .ok_or_else(fail)?;
    }
    let mut intake = vec![0; place.pops.len()];
    for (pop, meal) in meals.into_iter().enumerate() {
        let Some(meal) = meal else { continue };
        let meal = table.finish(place, &mut evening, pop, meal, ledger);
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
        },
    })
}
