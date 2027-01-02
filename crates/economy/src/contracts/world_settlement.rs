//! Payment hosts and settlement stages in the world.

use super::{
    AnimalLot, CloseoutHost, ContractBook, ContractKind, Date, FoodReference, GameTime, Resource,
    WorldAssets,
    closeout::transfer_counted,
    contract_price_milli,
    estate_settlement::{release_settled_estates_in_transaction, settle_held_contracts_owned},
    term_end::TermRules,
};

use std::collections::{BTreeMap, BTreeSet};

/// Asset and price operations used by a contract stage; the book runs them on a clone and commits together.
pub trait SettlementHost: Clone {
    /// Move up to `requested` whole units from payer to receiver, returning the amount debited.
    ///
    /// # Errors
    /// Refuses malformed assets or failed receipt routing.
    fn transfer(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<u64, &'static str>;
    /// Current value of one whole unit at the payer's place, in billionths of a price unit.
    ///
    /// # Errors
    /// Refuses an invalid resource, place or price.
    fn unit_value(&self, payer: u64, resource: Resource) -> Result<u128, &'static str>;
    /// The food a payment may draw from the payer, in the rules' order: never a live animal. A host without food has none.
    ///
    /// # Errors
    /// Refuses malformed assets.
    fn foods(&self, _payer: u64) -> Result<Vec<(Resource, u64)>, &'static str> {
        Ok(Vec::new())
    }
}

/// Additional capacity check used before an initial payment is committed.
pub trait InitialPaymentHost: SettlementHost {
    /// Whether the receiver can hold the entire payment without the overflow route.
    ///
    /// # Errors
    /// Refuses malformed capacity or unknown identities.
    fn can_receive(
        &self,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<bool, &'static str>;
}

impl SettlementHost for WorldAssets<'_> {
    fn transfer(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<u64, &'static str> {
        if self.estates.contains(&payer) || self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (source, pop) = self.location(payer).ok_or("contract payer missing")?;
        match resource {
            Resource::Good(index) => {
                let good = usize::try_from(index).map_err(|_| "invalid contract good")?;
                let kept = self.kept_grain(source, pop, good)?;
                let held = crate::workshop_earnings::holdings(&self.state.places[source], good);
                let (paid, mut age) = crate::contracts::asset_stage::draw_good_with_make(
                    &mut self.stages[source],
                    &mut self.state.places[source],
                    pop,
                    good,
                    requested,
                    &self.locks[source],
                    &self.made_locks[source],
                    kept.as_ref(),
                    self.lots[source].as_mut().map(std::sync::Arc::make_mut),
                )
                .ok_or("contract good draw failed")?;
                crate::workshop_earnings::contract_payment(
                    self.rules,
                    &mut self.state.places[source],
                    good,
                    &held,
                )
                .map_err(|_| "contract workshop earnings failed")?;
                let total = self.stock_flows[source]
                    .paid
                    .get_mut(good)
                    .ok_or("contract good missing")?;
                *total = total.checked_add(paid).ok_or("contract payment overflow")?;
                crate::record_food_payment(
                    self.rules,
                    &mut self.state.places[source].pops[pop],
                    good,
                    paid,
                )
                .map_err(|_| "contract food payment history overflow")?;
                self.receive_good_payment(receiver, good, paid, &mut age)?;
                Ok(paid)
            }
            Resource::Herd(index) => self.transfer_herd(payer, receiver, index, requested),
        }
    }

    fn unit_value(&self, payer: u64, resource: Resource) -> Result<u128, &'static str> {
        let (place, _) = self.location(payer).ok_or("contract payer missing")?;
        let good = match resource {
            Resource::Good(index) => usize::try_from(index).map_err(|_| "invalid contract good")?,
            Resource::Herd(index) => {
                let species = self
                    .rules
                    .herd_species
                    .get(usize::try_from(index).map_err(|_| "invalid contract herd")?)
                    .ok_or("invalid contract herd")?;
                self.rules
                    .goods
                    .iter()
                    .position(|good| good.id == species.animal)
                    .ok_or("herd good missing")?
            }
        };
        u128::from(
            contract_price_milli(self.rules, &self.state.places[place], good)
                .ok_or("contract price missing")?,
        )
        .checked_mul(1_000_000)
        .ok_or("contract price overflow")
    }

    fn foods(&self, payer: u64) -> Result<Vec<(Resource, u64)>, &'static str> {
        let (place, pop) = self.location(payer).ok_or("contract payer missing")?;
        let mut foods = Vec::new();
        for (good, rule) in self.rules.goods.iter().enumerate() {
            if !rule.tags.iter().any(|tag| tag == "food") {
                continue;
            }
            let units = crate::contracts::asset_stage::drawable_good(
                &self.stages[place],
                &self.state.places[place],
                pop,
                good,
                &self.locks[place],
                self.kept_grain(place, pop, good)?.as_ref(),
                self.lots[place].as_deref(),
            )
            .ok_or("contract food check failed")?;
            if units > 0 {
                let index = u32::try_from(good).map_err(|_| "invalid contract good")?;
                foods.push((Resource::Good(index), units));
            }
        }
        Ok(foods)
    }
}

impl WorldAssets<'_> {
    /// What a home keeps of a grain that must be milled, by where it lies. No payment may take it (CK-894). None for any other good.
    ///
    /// Its part of the buildings is what it was when the stage opened, less its own payments. What another owner pays changes nothing.
    fn kept_grain(
        &self,
        place: usize,
        pop: usize,
        good: usize,
    ) -> Result<Option<crate::food_plan::Kept>, &'static str> {
        let grain = self.rules.goods.get(good);
        match &self.lots[place] {
            Some(lots) if grain.is_some_and(crate::Good::is_unmilled) => {
                crate::food_plan::kept_with(self.rules, &self.state.places[place], pop, lots)
                    .map(Some)
                    .map_err(|_| "contract grain check failed")
            }
            _ => Ok(None),
        }
    }
}

impl InitialPaymentHost for WorldAssets<'_> {
    fn can_receive(
        &self,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<bool, &'static str> {
        match resource {
            Resource::Good(index) => self.can_receive_good(
                receiver,
                usize::try_from(index).map_err(|_| "invalid contract good")?,
                requested,
            ),
            Resource::Herd(index) => self.can_receive_herd(
                receiver,
                usize::try_from(index).map_err(|_| "invalid contract herd")?,
                requested,
            ),
        }
        .ok_or("contract receipt check failed")
    }
}

impl CloseoutHost for WorldAssets<'_> {
    fn completion_context(&self, payer: u64) -> Result<Option<(u64, FoodReference)>, &'static str> {
        let (place, pop) = self.location(payer).ok_or("contract payer missing")?;
        let place = self
            .state
            .places
            .get(place)
            .ok_or("contract place missing")?;
        let pop = place.pops.get(pop).ok_or("contract payer missing")?;
        let people = pop
            .workers
            .checked_add(pop.dependents)
            .ok_or("contract population overflow")?;
        let reference = place
            .month_food_reference
            .ok_or("month food reference missing")?;
        Ok(Some((people, reference)))
    }

    fn substitutable(&self) -> Vec<Resource> {
        let mut resources = Vec::new();
        for (index, good) in self.rules.goods.iter().enumerate() {
            let Ok(index) = u32::try_from(index) else {
                break;
            };
            resources.push(Resource::Good(index));
            if let Some(species) = self
                .rules
                .herd_species
                .iter()
                .position(|species| species.animal == good.id)
                && let Ok(species) = u32::try_from(species)
            {
                resources.push(Resource::Herd(species));
            }
        }
        resources
    }

    fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str> {
        if self.estates.contains(&payer) {
            return Err("estate requires estate settlement");
        }
        let (place, pop) = self.location(payer).ok_or("contract payer missing")?;
        let mut assets = self.state.places[place].clone();
        let mut stage = self.stages[place].clone();
        match resource {
            Resource::Good(index) => {
                let good = usize::try_from(index).map_err(|_| "invalid contract good")?;
                let mut lots = self.lots[place].as_deref().cloned();
                crate::contracts::asset_stage::draw_good_with_make(
                    &mut stage,
                    &mut assets,
                    pop,
                    good,
                    u64::MAX,
                    &self.locks[place],
                    &self.made_locks[place],
                    self.kept_grain(place, pop, good)?.as_ref(),
                    lots.as_mut(),
                )
                .map(|(units, _)| units)
            }
            Resource::Herd(index) => crate::contracts::asset_stage::draw_herd(
                &mut stage,
                self.rules,
                &mut assets,
                pop,
                usize::try_from(index).map_err(|_| "invalid contract herd")?,
                u64::MAX,
                &self.locks[place],
            )
            .and_then(|taken| taken.heads().ok())
            .map(|heads| heads.saturating_sub(self.heads_aside(payer, resource))),
        }
        .ok_or("contract availability check failed")
    }

    fn lots(&self, payer: u64, resource: Resource) -> Result<Vec<AnimalLot>, &'static str> {
        let available = self.available(payer, resource)?;
        let Resource::Herd(index) = resource else {
            return Ok(vec![AnimalLot::counted(available)]);
        };
        let species = usize::try_from(index).map_err(|_| "invalid contract herd")?;
        let (place, pop) = self.location(payer).ok_or("contract payer missing")?;
        let taken = crate::contracts::asset_stage::draw_herd(
            &mut self.stages[place].clone(),
            self.rules,
            &mut self.state.places[place].clone(),
            pop,
            species,
            available,
            &self.locks[place],
        )
        .ok_or("contract availability check failed")?;
        Ok(taken.lots())
    }

    fn transfer_lots(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        lots: &[AnimalLot],
    ) -> Result<(), &'static str> {
        match resource {
            Resource::Good(_) => transfer_counted(self, payer, receiver, resource, lots),
            Resource::Herd(index) => self.transfer_herd_lots(payer, receiver, index, lots),
        }
    }
}

/// Run the existing-contract portion of one noon stage against a single opening snapshot.
/// New matching follows this operation using the same `world` and `book`. Returns the clients whose
/// clientship ended at its term today: they do not seek a lord in the matching that follows.
///
/// # Errors
/// Rejects invalid records, assets, dates or arithmetic without changing the stage or book.
#[expect(
    clippy::too_many_arguments,
    reason = "A term's end reads the kinds, the ranges and the loan's terms."
)]
pub fn settle_existing_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    forced: &[(u64, u8)],
    kinds: &[ContractKind],
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    loan_rate_pm: u16,
    loan_duration: u32,
) -> Result<BTreeSet<u64>, &'static str> {
    let staged = world.clone();
    let mut next = book.clone();
    let (staged, ended) = settle_existing_owned(
        staged,
        &mut next,
        today,
        forced,
        TermRules {
            kinds,
            nearby,
            loan_rate_pm,
            loan_duration,
        },
    )?;
    *world = staged;
    *book = next;
    Ok(ended)
}

fn settle_existing_owned<'a>(
    staged: WorldAssets<'a>,
    next: &mut ContractBook,
    today: Date,
    forced: &[(u64, u8)],
    rules: TermRules<'_>,
) -> Result<(WorldAssets<'a>, BTreeSet<u64>), &'static str> {
    next.begin_year(today.year)?;
    let mut staged = settle_held_contracts_owned(staged, next)?;
    // A death takes precedence over a previously queued forced end.
    let remaining: Vec<_> = forced
        .iter()
        .copied()
        .filter(|(number, _)| next.records.contains_key(number))
        .collect();
    crate::contracts::settlement_book::end_forced_in_transaction(
        next,
        &mut staged,
        today,
        &remaining,
        rules.kinds,
        rules.loan_rate_pm,
        rules.loan_duration,
    )?;
    release_settled_estates_in_transaction(&mut staged, next)?;
    let closing =
        crate::contracts::settlement_book::pay_due_in_transaction(next, &mut staged, today)?;
    let ended = crate::contracts::term_end::close_served_in_transaction(
        next,
        &mut staged,
        today,
        &closing,
        rules,
    )?;
    Ok((staged, ended))
}

/// Resolve saved move checks and run existing contracts, clearing checks only on success. Returns the
/// clients whose clientship ended at its term today.
///
/// # Errors
/// Rejects missing range data or any failed settlement without changing the stage or book.
pub fn settle_pending_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    kinds: &[ContractKind],
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    loan_rate_pm: u16,
    loan_duration: u32,
) -> Result<BTreeSet<u64>, &'static str> {
    let staged = world.clone();
    let mut next = book.clone();
    let (staged, ended) = settle_pending_owned(
        staged,
        &mut next,
        today,
        kinds,
        nearby,
        loan_rate_pm,
        loan_duration,
    )?;
    *world = staged;
    *book = next;
    Ok(ended)
}

/// Resolve pending checks and settle an already-private noon world.
/// On failure the caller must discard its working book as well.
pub(super) fn settle_pending_owned<'a>(
    world: WorldAssets<'a>,
    book: &mut ContractBook,
    today: Date,
    kinds: &[ContractKind],
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
    loan_rate_pm: u16,
    loan_duration: u32,
) -> Result<(WorldAssets<'a>, BTreeSet<u64>), &'static str> {
    let forced = crate::contracts::pending_forced_ends(book, kinds, nearby)?;
    let settled = settle_existing_owned(
        world,
        book,
        today,
        &forced,
        TermRules {
            kinds,
            nearby,
            loan_rate_pm,
            loan_duration,
        },
    )?;
    book.range_checks.clear();
    book.merged_pops.clear();
    Ok(settled)
}

/// Execute only the due-payment part of the daily stage on an economy state.
/// The caller must process forced ends before it and close out the returned records afterward.
///
/// # Errors
/// Refuses an invalid date, ownership snapshot, asset operation or saved contract without changing the economy.
pub fn run_due_stage(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
) -> Result<Vec<u64>, crate::DataError> {
    let fail = |problem: &str| crate::missing_data("contracts.stage".into(), problem);
    let now = GameTime::from_date(Date { hour: 12, ..today })
        .map_err(|_| fail("invalid stage date"))?
        .hours();
    let mut book = state.contracts.clone();
    book.begin_year(today.year).map_err(fail)?;
    let mut assets = WorldAssets::new(rules, state, &book, now)
        .ok_or_else(|| fail("invalid ownership or estate snapshot"))?;
    let closing =
        crate::contracts::settlement_book::pay_due(&mut book, &mut assets, today).map_err(fail)?;
    assets.state.contracts = book;
    *state = assets.state;
    Ok(closing)
}

/// Run due payments and term-end close-outs together on a cloned world.
/// Forced ends must be settled before this operation and new matches afterward.
///
/// # Errors
/// Refuses invalid dates, snapshots, contract data or asset operations without changing the world.
pub fn run_due_and_close_stage(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    nearby: &BTreeMap<String, Vec<crate::NearbyPlace>>,
) -> Result<(), crate::DataError> {
    let fail = |problem: &str| crate::missing_data("contracts.stage".into(), problem);
    let loan = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .ok_or_else(|| fail("loan kind missing"))?;
    if loan.period_days.is_some() {
        return Err(fail("loan must have a monthly period"));
    }
    let loan_rate_pm = u16::try_from(loan.rate_pm).map_err(|_| fail("loan rate invalid"))?;
    let loan_duration = loan
        .duration_periods
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| fail("loan duration invalid"))?;
    let now = GameTime::from_date(Date { hour: 12, ..today })
        .map_err(|_| fail("invalid stage date"))?
        .hours();
    let mut book = state.contracts.clone();
    book.begin_year(today.year).map_err(fail)?;
    let mut assets = WorldAssets::new(rules, state, &book, now)
        .ok_or_else(|| fail("invalid ownership or estate snapshot"))?;
    let closing =
        crate::contracts::settlement_book::pay_due_in_transaction(&mut book, &mut assets, today)
            .map_err(fail)?;
    crate::contracts::term_end::close_served_in_transaction(
        &mut book,
        &mut assets,
        today,
        &closing,
        TermRules {
            kinds: &rules.contract_kinds,
            nearby,
            loan_rate_pm,
            loan_duration,
        },
    )
    .map_err(fail)?;
    assets.state.contracts = book;
    *state = assets.state;
    Ok(())
}
