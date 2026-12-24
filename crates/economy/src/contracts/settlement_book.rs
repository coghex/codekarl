//! Ordered settlement and closing of contract-book records.

use super::{
    BundleItem, CloseoutHost, ContractBook, ContractKind, Date, DebtResolution, ForcedEnd,
    GameTime, OrderedBundle, SettlementHost,
    closeout::{FiefClaim, close_direction_with_fief},
    completion_reward,
    other_food::{Lacking, make_up},
    successor_loan,
};

type CloseRecords<H> =
    fn(&mut ContractBook, &mut H, Date, &[u64], u16, u32) -> Result<(), &'static str>;

/// Records to close, in creation order.
///
/// # Errors
/// Refuses a record named twice.
pub(super) fn close_order(closing: &[u64]) -> Result<Vec<u64>, &'static str> {
    let mut ordered = closing.to_vec();
    ordered.sort_unstable();
    if ordered.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("duplicate close-out record");
    }
    Ok(ordered)
}

impl ContractBook {
    /// Pay the day's due terms in creation order and return the records reaching their last period.
    /// Arrears are paid before new units in each direction, and what is lacking then is made up in the payer's other food (CK-718).
    /// All changes commit together.
    ///
    /// # Errors
    /// Refuses an invalid schedule, missing credit or failed/overflowing asset operation without changing either input.
    pub fn pay_due<H: SettlementHost>(
        &mut self,
        host: &mut H,
        today: Date,
    ) -> Result<Vec<u64>, &'static str> {
        let mut book = self.clone();
        let mut assets = host.clone();
        let closing = book.pay_due_in_transaction(&mut assets, today)?;
        *self = book;
        *host = assets;
        Ok(closing)
    }

    /// Pay due terms on a private book and host. An error invalidates both.
    #[expect(
        clippy::too_many_lines,
        reason = "The atomic due pass keeps ordered accrual, transfers and credit accounting together."
    )]
    pub(super) fn pay_due_in_transaction<H: SettlementHost>(
        &mut self,
        assets: &mut H,
        today: Date,
    ) -> Result<Vec<u64>, &'static str> {
        let book = self;
        let mut closing = Vec::new();
        for (number, record) in &mut book.records {
            if record.kind == "debt" {
                continue;
            }
            let Some(last) = record.schedule.take_due(today)? else {
                continue;
            };
            for direction in &mut record.directions {
                let side = usize::from(direction.payer);
                if side > 1 {
                    return Err("invalid contract side");
                }
                let payer = record.parties[side];
                let receiver = record.parties[1 - side];
                let mut due_value = 0_u128;
                let mut lacking = Vec::new();
                let mut due_items = Vec::new();
                for entry in direction.term.iter_mut() {
                    let resource = entry.resource;
                    let item = &mut entry.value;
                    let fresh = item
                        .carry
                        .accrue(item.base_millionths, direction.rate_pm, last)
                        .ok_or("term accrual overflow")?;
                    let due = item
                        .arrears
                        .checked_add(fresh)
                        .ok_or("contract arrears overflow")?;
                    if due == 0 {
                        continue;
                    }
                    direction.term_due_once = true;
                    let value = assets.unit_value(payer, resource)?;
                    if value == 0 {
                        return Err("contract unit value is zero");
                    }
                    due_value = due_value
                        .checked_add(
                            u128::from(due)
                                .checked_mul(value)
                                .ok_or("contract value overflow")?,
                        )
                        .ok_or("contract value overflow")?;
                    due_items.push((resource, fresh, value));
                }
                if !due_items.is_empty() {
                    book.years.entry(payer).or_default().owed = true;
                }
                // Every old arrear in this direction is settled before any new term unit.
                for (resource, _, value) in &due_items {
                    let item = direction
                        .term
                        .get_mut(*resource)
                        .ok_or("contract term missing")?;
                    if item.arrears == 0 {
                        continue;
                    }
                    let paid = assets.transfer(payer, receiver, *resource, item.arrears)?;
                    if paid > item.arrears {
                        return Err("contract transfer exceeds arrears");
                    }
                    direction.given_value = direction
                        .given_value
                        .checked_add(
                            u128::from(paid)
                                .checked_mul(*value)
                                .ok_or("contract value overflow")?,
                        )
                        .ok_or("contract value overflow")?;
                    item.arrears -= paid;
                }
                for (resource, fresh, value) in due_items {
                    let item = direction
                        .term
                        .get_mut(resource)
                        .ok_or("contract term missing")?;
                    let paid = if fresh == 0 {
                        0
                    } else {
                        assets.transfer(payer, receiver, resource, fresh)?
                    };
                    if paid > fresh {
                        return Err("contract transfer exceeds due");
                    }
                    direction.given_value = direction
                        .given_value
                        .checked_add(
                            u128::from(paid)
                                .checked_mul(value)
                                .ok_or("contract value overflow")?,
                        )
                        .ok_or("contract value overflow")?;
                    item.arrears = item
                        .arrears
                        .checked_add(fresh - paid)
                        .ok_or("contract arrears overflow")?;
                    lacking.push(Lacking {
                        resource,
                        units: item.arrears,
                        value,
                    });
                }
                let short_value = make_up(assets, payer, receiver, direction, &lacking)?;
                if short_value > 0 {
                    book.years.entry(payer).or_default().short = true;
                    book.credit
                        .get_mut(&payer)
                        .ok_or("contract payer credit missing")?
                        .proportional_loss(50, short_value, due_value)
                        .ok_or("contract credit loss invalid")?;
                }
            }
            if last {
                closing.push(*number);
            }
        }
        Ok(closing)
    }

    /// Close records in creation order by the plain close, which asks for a fief whole. A clientship whose
    /// term is served goes to `close_served_in_transaction` instead.
    /// Forced loans are booked without transferring their principal again.
    /// Each payer receives completion credit only for a settled direction with an obligation after creation.
    ///
    /// # Errors
    /// Refuses missing records or credit, invalid terms, failed transfers or arithmetic overflow without committing changes.
    pub(crate) fn close_records<H: CloseoutHost>(
        &mut self,
        host: &mut H,
        today: Date,
        closing: &[u64],
        loan_rate_pm: u16,
        loan_duration: u32,
    ) -> Result<(), &'static str> {
        let mut book = self.clone();
        let mut assets = host.clone();
        book.close_records_in_transaction(
            &mut assets,
            today,
            closing,
            loan_rate_pm,
            loan_duration,
        )?;
        *self = book;
        *host = assets;
        Ok(())
    }

    /// Close records on a private book and host. An error invalidates both.
    pub(super) fn close_records_in_transaction<H: CloseoutHost>(
        &mut self,
        assets: &mut H,
        today: Date,
        closing: &[u64],
        loan_rate_pm: u16,
        loan_duration: u32,
    ) -> Result<(), &'static str> {
        for number in close_order(closing)? {
            self.close_record_in_transaction(
                assets,
                today,
                number,
                FiefClaim::Owed,
                loan_rate_pm,
                loan_duration,
            )?;
        }
        Ok(())
    }

    /// Close one record on a private book and host, asking for its fief as `fief` says.
    /// An error invalidates both.
    pub(super) fn close_record_in_transaction<H: CloseoutHost>(
        &mut self,
        assets: &mut H,
        today: Date,
        number: u64,
        fief: FiefClaim,
        loan_rate_pm: u16,
        loan_duration: u32,
    ) -> Result<(), &'static str> {
        let record = self
            .records
            .remove(&number)
            .ok_or("close-out record missing")?;
        let after_creation = GameTime::from_date(today)
            .map_err(|_| "invalid contract close date")?
            .hours()
            / 24
            > record.start / 24;
        for direction in &record.directions {
            let side = usize::from(direction.payer);
            if side > 1 {
                return Err("invalid contract side");
            }
            let payer = record.parties[side];
            let receiver = record.parties[1 - side];
            let gives_back = direction.final_payment.values().any(|&units| units > 0);
            let fief = if gives_back { fief } else { FiefClaim::Owed };
            let claimed = direction.term.values().any(|item| item.arrears > 0)
                || (gives_back && fief != FiefClaim::Kept)
                || direction.principal.values().any(|part| part.millionths > 0);
            if !claimed && !direction.term_due_once {
                continue;
            }
            if claimed {
                self.years.entry(payer).or_default().owed = true;
            }
            let closed = close_direction_with_fief(
                assets,
                payer,
                receiver,
                direction,
                record.kind == "loan",
                fief,
            )?;
            match closed.outcome {
                DebtResolution::Paid => {
                    let given = direction
                        .given_value
                        .checked_add(if after_creation { closed.paid_value } else { 0 })
                        .ok_or("contract value overflow")?;
                    let reward = assets
                        .completion_context(payer)?
                        .and_then(|(people, reference)| completion_reward(given, people, reference))
                        .unwrap_or(0);
                    self.credit
                        .get_mut(&payer)
                        .ok_or("contract payer credit missing")?
                        .award(reward);
                }
                DebtResolution::WrittenOff { loss_pm } => {
                    self.years.entry(payer).or_default().short = true;
                    let credit = self
                        .credit
                        .get_mut(&payer)
                        .ok_or("contract payer credit missing")?;
                    credit.0 = credit.0.saturating_sub(loss_pm);
                }
                outcome @ (DebtResolution::Successor { .. } | DebtResolution::Renewal { .. }) => {
                    self.years.entry(payer).or_default().short = true;
                    let (principal, loss) = match outcome {
                        DebtResolution::Successor { principal, loss_pm } => (principal, loss_pm),
                        DebtResolution::Renewal { principal } => (principal, 50),
                        _ => unreachable!(),
                    };
                    let credit = self
                        .credit
                        .get_mut(&payer)
                        .ok_or("contract payer credit missing")?;
                    credit.0 = credit.0.saturating_sub(loss);
                    let parts = OrderedBundle::new(
                        closed
                            .resources
                            .into_iter()
                            .zip(principal)
                            .map(|(resource, value)| BundleItem { resource, value })
                            .collect(),
                    )
                    .ok_or("duplicate successor resource")?;
                    let rate = if record.kind == "loan" {
                        direction.rate_pm
                    } else {
                        loan_rate_pm
                    };
                    let duration = if record.kind == "loan" {
                        record.schedule.duration.ok_or("loan duration missing")?
                    } else {
                        loan_duration
                    };
                    let loan = successor_loan(receiver, payer, today, parts, rate, duration)
                        .ok_or("invalid successor loan")?;
                    self.insert(loan).ok_or("successor creation failed")?;
                }
            }
        }
        Ok(())
    }

    /// Apply forced ends in contract creation order on a transactional copy.
    /// Each entry names the record and the side charged by the move or merge.
    ///
    /// # Errors
    /// Rejects duplicates, unknown records or kinds, invalid sides, or a failed close-out without mutation.
    pub fn end_forced<H: CloseoutHost>(
        &mut self,
        host: &mut H,
        today: Date,
        ends: &[(u64, u8)],
        kinds: &[ContractKind],
        loan_rate_pm: u16,
        loan_duration: u32,
    ) -> Result<(), &'static str> {
        let mut book = self.clone();
        let mut assets = host.clone();
        book.end_forced_with(
            &mut assets,
            today,
            ends,
            kinds,
            loan_rate_pm,
            loan_duration,
            Self::close_records,
        )?;
        *self = book;
        *host = assets;
        Ok(())
    }

    /// End forced records on a private book and host. An error invalidates both.
    pub(super) fn end_forced_in_transaction<H: CloseoutHost>(
        &mut self,
        assets: &mut H,
        today: Date,
        ends: &[(u64, u8)],
        kinds: &[ContractKind],
        loan_rate_pm: u16,
        loan_duration: u32,
    ) -> Result<(), &'static str> {
        self.end_forced_with(
            assets,
            today,
            ends,
            kinds,
            loan_rate_pm,
            loan_duration,
            Self::close_records_in_transaction,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The shared loop takes the forced-end context and the caller's close-out transaction boundary."
    )]
    fn end_forced_with<H: CloseoutHost>(
        &mut self,
        assets: &mut H,
        today: Date,
        ends: &[(u64, u8)],
        kinds: &[ContractKind],
        loan_rate_pm: u16,
        loan_duration: u32,
        close_records: CloseRecords<H>,
    ) -> Result<(), &'static str> {
        let book = self;
        let mut ordered = ends.to_vec();
        ordered.sort_unstable_by_key(|entry| entry.0);
        if ordered.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("duplicate forced end");
        }
        for (number, side) in ordered {
            let record = book.records.get(&number).ok_or("forced record missing")?;
            let kind = kinds
                .iter()
                .find(|kind| kind.id == record.kind)
                .ok_or("forced kind missing")?;
            let consequence = kind
                .forced_end
                .get(usize::from(side))
                .ok_or("invalid forced side")?;
            match consequence {
                ForcedEnd::Forfeit => {
                    book.records.remove(&number);
                }
                ForcedEnd::CloseOut => {
                    close_records(book, assets, today, &[number], loan_rate_pm, loan_duration)?;
                }
            }
        }
        Ok(())
    }
}
