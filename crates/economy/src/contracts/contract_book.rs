//! Estate reconciliation, matching, settlement, and other contract book operations.

use super::{
    Contract, ContractBook, ContractKind, Date, EstateHold, GameTime, InitialPaymentHost,
    LimitWindow, NewCounter, NewLimit, Offer, Period, PlaceAssetStage, RangeCheck, Resource,
    Schedule,
};

impl ContractBook {
    /// Merge only one place's estate changes from a parallel collapse transition.
    /// The original snapshot must match the target estates still in this book;
    /// changes to another place or to any other part of the book are refused.
    ///
    /// # Errors
    /// Rejects a stale snapshot, changed estate identity or out-of-place mutation.
    pub fn merge_place_estate_changes(
        &mut self,
        original: &Self,
        changed: &Self,
        place: &str,
    ) -> Result<(), &'static str> {
        let mut normalized = changed.clone();
        normalized.estates.clone_from(&original.estates);
        let mut current = self.clone();
        current.estates.clone_from(&original.estates);
        if normalized != *original
            || current != *original
            || changed.estates.len() != original.estates.len()
            || self.estates.len() != original.estates.len()
            || original
                .estates
                .keys()
                .any(|id| !self.estates.contains_key(id))
        {
            return Err("collapse changed the contract book outside estates");
        }
        let mut updates = Vec::new();
        for (&id, before) in &original.estates {
            let after = changed
                .estates
                .get(&id)
                .ok_or("collapse changed estate identities")?;
            if after.pop != before.pop || after.place != before.place {
                return Err("collapse changed estate identities");
            }
            if before.place == place {
                if self.estates.get(&id) != Some(before) {
                    return Err("collapse estate snapshot is stale");
                }
                updates.push((id, after.clone()));
            } else if after != before {
                return Err("collapse changed another place's estate");
            }
        }
        for (id, estate) in updates {
            self.estates.insert(id, estate);
        }
        Ok(())
    }

    /// Open a keeper debt or add wages to the existing debtor-creditor pair.
    /// This does not deliver wages or charge credit; payday performs those steps.
    pub fn add_keeper_debt(
        &mut self,
        creditor: u64,
        debtor: u64,
        today: Date,
        amount_milli: u128,
    ) -> Option<u64> {
        if creditor == debtor || amount_milli == 0 {
            return None;
        }
        if let Some(number) = self.records.iter().find_map(|(&number, contract)| {
            (contract.kind == "debt" && contract.parties == [creditor, debtor]).then_some(number)
        }) {
            self.keeper_debts.get_mut(&number)?.add(amount_milli)?;
            let year = self.years.entry(debtor).or_default();
            year.owed = true;
            year.short = true;
            return Some(number);
        }
        let start = GameTime::from_date(today).ok()?.hours();
        let schedule = Schedule::new(today, Period::Monthly, None)?;
        let number = self.insert(Contract {
            kind: "debt".into(),
            parties: [creditor, debtor],
            start,
            number: 0,
            schedule,
            directions: Vec::new(),
        })?;
        self.keeper_debts.insert(
            number,
            crate::keeper_debt::KeeperDebt {
                principal_milli: amount_milli,
                given_value: 0,
            },
        );
        let year = self.years.entry(debtor).or_default();
        year.owed = true;
        year.short = true;
        Some(number)
    }

    /// Capture the last living ownership state before removing a pop's final person.
    ///
    /// # Errors
    /// Rejects duplicate holds, inconsistent ownership, or overflowing locks without changing the book.
    pub fn capture_estate(
        &mut self,
        place: &crate::PlaceState,
        pop: usize,
    ) -> Result<(), &'static str> {
        let id = place.pops.get(pop).ok_or("estate pop missing")?.id;
        if self.estates.contains_key(&id) {
            return Err("estate already held");
        }
        let stage = PlaceAssetStage::snapshot_with_estates(place, &self.estates)
            .ok_or("estate ownership invalid")?;
        let shares = stage
            .shares
            .iter()
            .map(|items| items.get(pop).copied().ok_or("estate share invalid"))
            .collect::<Result<Vec<_>, _>>()?;
        let mut locks = std::collections::BTreeMap::new();
        let mut made_locks = std::collections::BTreeMap::<(u32, u32), u64>::new();
        for hold in self.estates.values().filter(|hold| hold.place == place.id) {
            for (&building, resources) in &hold.buildings {
                for (&resource, &amount) in resources {
                    let total = locks.entry((building, resource)).or_insert(0_u64);
                    *total = total.checked_add(amount).ok_or("estate lock overflow")?;
                }
            }
            for (&building, goods) in &hold.building_made {
                for (&good, &amount) in goods {
                    let total = made_locks.entry((building, good)).or_default();
                    *total = total
                        .checked_add(amount)
                        .ok_or("estate make lock overflow")?;
                }
            }
        }
        let mut hold =
            EstateHold::capture(place, pop, &shares, &locks).ok_or("estate capture invalid")?;
        for (&building, resources) in &hold.buildings {
            let building_state = place
                .buildings
                .get(building as usize)
                .ok_or("estate building missing")?;
            for (&resource, &amount) in resources {
                let Resource::Good(good) = resource else {
                    continue;
                };
                let stock = building_state
                    .storehouse_accounts
                    .as_ref()
                    .map_or_else(
                        || building_state.stock.get(good as usize),
                        |accounts| accounts.communal.get(good as usize),
                    )
                    .copied()
                    .ok_or("estate good missing")?;
                let made = building_state.monthly_make.get(&good).copied().unwrap_or(0);
                let locked_make = made_locks.get(&(building, good)).copied().unwrap_or(0);
                let locked_total = locks.get(&(building, resource)).copied().unwrap_or(0);
                let locked_old = locked_total
                    .checked_sub(locked_make)
                    .ok_or("estate make lock invalid")?;
                let split = crate::daily_production::split_hold(
                    stock,
                    made,
                    locked_old,
                    locked_make,
                    amount,
                )
                .ok_or("estate stock split invalid")?;
                if split.made > 0 {
                    hold.building_made
                        .entry(building)
                        .or_default()
                        .insert(good, split.made);
                }
            }
        }
        self.estates.insert(id, hold);
        self.estate_order.push(id);
        Ok(())
    }

    /// Undo a staged final death and remove the hold it created.
    pub fn cancel_estate(&mut self, pop: u64) {
        self.estates.remove(&pop);
        self.estate_order.retain(|&id| id != pop);
    }

    /// Reduce one pop's personal estate claim to the stock surviving spoilage.
    pub(crate) fn reconcile_personal_spoilage(
        &mut self,
        place: &str,
        pop: u64,
        good: u32,
        remaining: u64,
    ) {
        if let Some(hold) = self.estates.get_mut(&pop)
            && hold.place == place
            && let Some(locked) = hold.personal.get_mut(&good)
        {
            *locked = (*locked).min(remaining);
        }
    }

    /// Reduce the dead pop's private storehouse claim to its surviving account.
    pub(crate) fn reconcile_account_spoilage(
        &mut self,
        place: &str,
        pop: u64,
        building: u32,
        good: u32,
        remaining: u64,
    ) {
        if let Some(hold) = self.estates.get_mut(&pop)
            && hold.place == place
            && let Some(locked) = hold
                .accounts
                .get_mut(&building)
                .and_then(|goods| goods.get_mut(&good))
        {
            *locked = (*locked).min(remaining);
        }
    }

    /// Keep herd locks within the surviving heads, sharing a shortfall in saved hold order.
    /// Returns the total still held; an error leaves the book unchanged.
    ///
    /// # Errors
    /// Refuses an invalid saved order or arithmetic overflow.
    pub fn reconcile_herd_locks(
        &mut self,
        place: &str,
        building: u32,
        species: u32,
        heads: u64,
    ) -> Result<u64, &'static str> {
        let unique: std::collections::BTreeSet<_> = self.estate_order.iter().copied().collect();
        if unique.len() != self.estate_order.len() || unique.len() != self.estates.len() {
            return Err("estate order invalid");
        }
        let resource = Resource::Herd(species);
        let mut ids = Vec::new();
        let mut weights = Vec::new();
        for &id in &self.estate_order {
            let hold = self.estates.get(&id).ok_or("estate order invalid")?;
            if hold.place == place {
                let amount = hold
                    .buildings
                    .get(&building)
                    .and_then(|items| items.get(&resource))
                    .copied()
                    .unwrap_or(0);
                if amount > 0 {
                    ids.push(id);
                    weights.push(amount);
                }
            }
        }
        let total = weights
            .iter()
            .try_fold(0_u64, |sum, &amount| sum.checked_add(amount))
            .ok_or("estate herd lock overflow")?;
        if total <= heads {
            return Ok(total);
        }
        let reduced = crate::largest_remainder(heads, &weights)
            .map_err(|_| "estate herd allocation invalid")?;
        for (id, amount) in ids.into_iter().zip(reduced) {
            let items = self
                .estates
                .get_mut(&id)
                .and_then(|hold| hold.buildings.get_mut(&building))
                .ok_or("estate herd lock missing")?;
            *items.get_mut(&resource).ok_or("estate herd lock missing")? = amount;
        }
        Ok(heads)
    }

    /// Reconcile surviving locked units after a loss has exhausted unlocked stock.
    /// Returns the locked month-make units lost; an error leaves all holds unchanged.
    ///
    /// # Errors
    /// Refuses an invalid saved order, hold split or survivor count.
    pub fn reconcile_good_locks(
        &mut self,
        place: &str,
        building: u32,
        good: u32,
        survivors: u64,
    ) -> Result<u64, &'static str> {
        let unique: std::collections::BTreeSet<_> = self.estate_order.iter().copied().collect();
        if unique.len() != self.estate_order.len() || unique.len() != self.estates.len() {
            return Err("estate order invalid");
        }
        let resource = Resource::Good(good);
        let mut ids = Vec::new();
        let mut splits = Vec::new();
        for &id in &self.estate_order {
            let hold = self.estates.get(&id).ok_or("estate order invalid")?;
            if hold.place != place {
                continue;
            }
            let total = hold
                .buildings
                .get(&building)
                .and_then(|items| items.get(&resource))
                .copied()
                .unwrap_or(0);
            if total == 0 {
                continue;
            }
            let made = hold
                .building_made
                .get(&building)
                .and_then(|goods| goods.get(&good))
                .copied()
                .unwrap_or(0);
            ids.push(id);
            splits.push(crate::daily_production::HoldSplit {
                old: total.checked_sub(made).ok_or("estate make lock invalid")?,
                made,
            });
        }
        let before = splits
            .iter()
            .try_fold(0_u64, |sum, split| sum.checked_add(split.made))
            .ok_or("estate make lock overflow")?;
        crate::daily_production::retain_locked(&mut splits, survivors)
            .ok_or("estate survivor allocation invalid")?;
        let after = splits
            .iter()
            .try_fold(0_u64, |sum, split| sum.checked_add(split.made))
            .ok_or("estate make lock overflow")?;
        for (id, split) in ids.into_iter().zip(splits) {
            let hold = self.estates.get_mut(&id).ok_or("estate order invalid")?;
            let lock = hold
                .buildings
                .get_mut(&building)
                .and_then(|goods| goods.get_mut(&resource))
                .ok_or("estate lock missing")?;
            *lock = split
                .old
                .checked_add(split.made)
                .ok_or("estate lock overflow")?;
            if split.made == 0 {
                if let Some(goods) = hold.building_made.get_mut(&building) {
                    goods.remove(&good);
                    if goods.is_empty() {
                        hold.building_made.remove(&building);
                    }
                }
            } else {
                hold.building_made
                    .entry(building)
                    .or_default()
                    .insert(good, split.made);
            }
        }
        before
            .checked_sub(after)
            .ok_or("estate make allocation invalid")
    }

    /// Bring the animals held in a building into line with a month's births and deaths of its herd, and give how many are still held.
    ///
    /// # Errors
    /// Returns an error if the held animals do not fit the herd.
    pub fn reconcile_herd_step(
        &mut self,
        place: &str,
        building: u32,
        species: u32,
        starting: u64,
        step: &crate::herd::ResultStep,
    ) -> Result<u64, &'static str> {
        let after_natural = starting
            .checked_sub(step.natural_deaths)
            .ok_or("natural death overflow")?;
        if after_natural
            .checked_add(step.births)
            .and_then(|heads| heads.checked_sub(step.cap_deaths))
            != Some(step.heads)
        {
            return Err("herd step inconsistent");
        }
        if self.estates.is_empty() && self.estate_order.is_empty() {
            return Ok(0);
        }
        let mut next = self.clone();
        next.reconcile_herd_locks(place, building, species, after_natural)?;
        let held = next.reconcile_herd_locks(place, building, species, step.heads)?;
        *self = next;
        Ok(held)
    }

    /// Dissolve contracts whose two parties both have unsettled estates; neither estate owes the other.
    /// Returns the removed creation numbers in order and leaves credit and locks unchanged.
    pub fn dissolve_joint_estates(&mut self) -> Vec<u64> {
        let mut removed = Vec::new();
        let estates = &self.estates;
        self.records.retain(|number, contract| {
            let both_dead = contract.parties.iter().all(|pop| estates.contains_key(pop));
            if both_dead {
                removed.push(*number);
            }
            !both_dead
        });
        for number in &removed {
            self.keeper_debts.remove(number);
        }
        removed
    }

    /// Insert a validated record and assign the next never-reused number.
    /// Returns `None` without changing the book for self-contracts, missing kinds or exhaustion.
    pub fn insert(&mut self, mut contract: Contract) -> Option<u64> {
        if contract.kind.is_empty()
            || contract.parties[0] == contract.parties[1]
            || contract
                .directions
                .iter()
                .any(|direction| direction.payer > 1)
        {
            return None;
        }
        let number = self.next_number;
        let next = number.checked_add(1)?;
        if self.records.contains_key(&number) {
            return None;
        }
        contract.number = number;
        self.records.insert(number, contract);
        self.next_number = next;
        Some(number)
    }

    /// Read the same records from either party's side, in creation order.
    pub fn for_pop(&self, pop: u64) -> impl Iterator<Item = &Contract> {
        self.records
            .values()
            .filter(move |record| record.parties.contains(&pop))
    }

    /// Identify the newer records that a merged pop cannot keep under its side's active limits.
    /// Shared active-limit groups count across all kinds declaring the same group for that side.
    /// The returned pair is the creation number and the side charged with the forced end.
    /// Returns `None` if a record refers to a missing kind.
    #[must_use]
    pub fn merge_limit_ends(&self, pop: u64, kinds: &[ContractKind]) -> Option<Vec<(u64, u8)>> {
        let mut counts = std::collections::BTreeMap::<(&str, &str), u32>::new();
        let mut ends = Vec::new();
        let mut records: Vec<_> = self.for_pop(pop).collect();
        records.sort_by_key(|record| (record.start, record.number));
        for record in records {
            let kind = kinds.iter().find(|kind| kind.id == record.kind)?;
            let side = record.parties.iter().position(|party| *party == pop)?;
            let side_name = kind.sides[side].as_str();
            if let Some(&limit) = kind.active_limits.get(side_name) {
                let group = kind.active_limit_group(side_name);
                let count = counts.entry((group, side_name)).or_default();
                *count = count.checked_add(1)?;
                if *count > limit {
                    ends.push((record.number, u8::try_from(side).ok()?));
                }
            }
        }
        Some(ends)
    }

    /// Count active records for `pop` on `side_name` across every kind sharing `group`.
    #[must_use]
    pub fn active_group_count(
        &self,
        pop: u64,
        group: &str,
        side_name: &str,
        kinds: &[ContractKind],
    ) -> usize {
        self.records
            .values()
            .filter(|record| {
                let Some(kind) = kinds.iter().find(|item| item.id == record.kind) else {
                    return false;
                };
                record.parties.iter().enumerate().any(|(side, &party)| {
                    party == pop
                        && kind.sides[side] == side_name
                        && kind.active_limit_group(side_name) == group
                })
            })
            .count()
    }

    /// Apply CK-470's shortfall credit rule (max 50 pm proportional to `short / due`) and mark clean-year flags.
    ///
    /// # Errors
    /// Refuses missing credit or invalid shortfall ratio without changing credit.
    pub fn record_shortfall(
        &mut self,
        payer: u64,
        short: u128,
        due: u128,
    ) -> Result<(), &'static str> {
        if due == 0 {
            return Ok(());
        }
        self.years.entry(payer).or_default().owed = true;
        if short > 0 {
            self.years.entry(payer).or_default().short = true;
            self.credit
                .get_mut(&payer)
                .ok_or("contract payer credit missing")?
                .proportional_loss(50, short, due)
                .ok_or("contract credit loss invalid")?;
        }
        Ok(())
    }

    /// Save the moved side and both places as they stood at this movement, before rebinding.
    /// Contracts between the merging sides dissolve and need no range check.
    pub fn note_movement(
        &mut self,
        source: u64,
        destination: u64,
        destination_place: &str,
        locations: &std::collections::BTreeMap<u64, String>,
    ) -> Option<()> {
        if source == destination || destination_place.is_empty() {
            return None;
        }
        let checks: Option<Vec<_>> = self
            .for_pop(source)
            .filter_map(|record| {
                let side = record.parties.iter().position(|id| *id == source)?;
                let other = record.parties[1 - side];
                (other != destination).then(|| {
                    Some(RangeCheck {
                        number: record.number,
                        side: u8::try_from(side).ok()?,
                        destination: destination_place.to_owned(),
                        counterparty: locations.get(&other)?.clone(),
                    })
                })
            })
            .collect();
        self.range_checks.extend(checks?);
        Some(())
    }

    /// Resolve saved movement and merge checks into the contract sides to end.
    /// `nearby` must cover every authored contract range; an absent other place is outside that range.
    ///
    /// # Errors
    /// Rejects a missing kind or neighbour row; this does not clear the saved checks.
    pub fn pending_forced_ends(
        &self,
        kinds: &[ContractKind],
        nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    ) -> Result<Vec<(u64, u8)>, &'static str> {
        let mut ends = std::collections::BTreeMap::new();
        for check in &self.range_checks {
            let Some(record) = self.records.get(&check.number) else {
                continue;
            };
            if record
                .parties
                .iter()
                .any(|pop| self.estates.contains_key(pop))
            {
                continue;
            }
            let kind = kinds
                .iter()
                .find(|kind| kind.id == record.kind)
                .ok_or("contract kind missing")?;
            let Some(range) = kind.range_m else { continue };
            let in_range = if check.destination == check.counterparty {
                true
            } else {
                nearby
                    .get(&check.destination)
                    .ok_or("contract neighbour row missing")?
                    .iter()
                    .any(|place| {
                        place.id == check.counterparty && u64::from(place.distance_m) <= range
                    })
            };
            if !in_range {
                ends.entry(check.number).or_insert(check.side);
            }
        }
        let mut remaining = self.clone();
        remaining.records.retain(|_, record| {
            !record
                .parties
                .iter()
                .any(|pop| self.estates.contains_key(pop))
        });
        for number in ends.keys() {
            remaining.records.remove(number);
        }
        for &pop in &self.merged_pops {
            for (number, side) in remaining
                .merge_limit_ends(pop, kinds)
                .ok_or("contract kind missing")?
            {
                ends.entry(number).or_insert(side);
                remaining.records.remove(&number);
            }
        }
        Ok(ends.into_iter().collect())
    }

    /// A newly created destination of a partial movement inherits its source's credit.
    /// Existing destinations keep their credit. No contracts move for a partial movement.
    pub fn note_partial_arrival(
        &mut self,
        source: u64,
        destination: u64,
        destination_is_new: bool,
    ) -> Option<()> {
        if source == destination {
            return None;
        }
        let credit = *self.credit.get(&source)?;
        if destination_is_new {
            if self.credit.contains_key(&destination) {
                return None;
            }
            self.credit.insert(destination, credit);
        } else if !self.credit.contains_key(&destination) {
            return None;
        }
        Some(())
    }

    /// A new pop, including a reused empty slot, inherits its founders' credit.
    /// A held estate or a surviving contract must never be taken over by arrivals.
    pub fn form_arrival(&mut self, source: u64, destination: u64) -> Option<()> {
        if source == destination
            || self.estates.contains_key(&destination)
            || self.for_pop(destination).next().is_some()
        {
            return None;
        }
        let credit = *self.credit.get(&source)?;
        self.credit.insert(destination, credit);
        self.years.remove(&destination);
        self.new_counts.remove(&destination);
        Some(())
    }

    /// Complete a full merge after the people and their assets move to the selected destination.
    /// Counterparty contracts dissolve without transfers; third-party contracts retain their creation order.
    /// The caller handles kind limits and any range break after this rebinding.
    pub fn merge_full(
        &mut self,
        source: u64,
        destination: u64,
        source_people: u64,
        destination_people: u64,
    ) -> Option<()> {
        if source == destination || source_people == 0 {
            return None;
        }
        let source_credit = *self.credit.get(&source)?;
        let merged = if destination_people == 0 {
            source_credit
        } else {
            self.credit.get(&destination)?.merged(
                destination_people,
                source_credit,
                source_people,
            )?
        };
        let mut next = self.clone();
        next.credit.remove(&source);
        next.credit.insert(destination, merged);
        if let Some(source_year) = next.years.remove(&source) {
            let dest_year = next.years.entry(destination).or_default();
            dest_year.owed |= source_year.owed;
            dest_year.short |= source_year.short;
        }
        if let Some(source_counts) = next.new_counts.remove(&source) {
            let dest_counts = next.new_counts.entry(destination).or_default();
            for source_count in source_counts {
                if let Some(dest_count) = dest_counts
                    .iter_mut()
                    .find(|item| item.group == source_count.group)
                {
                    if dest_count.window != source_count.window {
                        return None;
                    }
                    if source_count.number > dest_count.number {
                        *dest_count = source_count;
                    } else if source_count.number == dest_count.number {
                        dest_count.count = dest_count.count.checked_add(source_count.count)?;
                    }
                } else {
                    dest_counts.push(source_count);
                }
            }
            dest_counts.sort_by(|a, b| a.group.cmp(&b.group));
        }
        next.records.retain(|_, record| {
            for party in &mut record.parties {
                if *party == source {
                    *party = destination;
                }
            }
            record.parties[0] != record.parties[1]
        });
        next.keeper_debts
            .retain(|number, _| next.records.contains_key(number));
        let mut older = std::collections::BTreeMap::new();
        let mut duplicate = Vec::new();
        for (&number, record) in &next.records {
            if record.kind != "debt" {
                continue;
            }
            if let Some(&first) = older.get(&record.parties) {
                duplicate.push((first, number));
            } else {
                older.insert(record.parties, number);
            }
        }
        for (first, later) in duplicate {
            let additional = next.keeper_debts.remove(&later)?;
            next.keeper_debts.get_mut(&first)?.merge(&additional)?;
            next.records.remove(&later)?;
        }
        for pop in &mut next.merged_pops {
            if *pop == source {
                *pop = destination;
            }
        }
        if !next.merged_pops.contains(&destination) {
            next.merged_pops.push(destination);
        }
        *self = next;
        Some(())
    }

    /// Commit all initial transfers and one record together, or leave the book and assets unchanged.
    /// `minimum_credit` is omitted for forced contracts; ordinary offers check the seeking party.
    ///
    /// # Errors
    /// Refuses invalid parties, missing credit or failed asset operations without committing a partial match.
    pub fn commit_initial<H: InitialPaymentHost>(
        &mut self,
        host: &mut H,
        contract: Contract,
        seeker: u64,
        minimum_credit: Option<u16>,
    ) -> Result<Option<u64>, &'static str> {
        if !contract.parties.contains(&seeker)
            || contract.parties[0] == contract.parties[1]
            || contract.kind.is_empty()
        {
            return Err("invalid contract parties");
        }
        if let Some(minimum) = minimum_credit {
            if minimum > 1000 {
                return Err("invalid contract minimum credit");
            }
            if self
                .credit
                .get(&seeker)
                .ok_or("seeker credit missing")?
                .value()
                < minimum
            {
                return Ok(None);
            }
        }
        let mut next_assets = host.clone();
        for direction in &contract.directions {
            let side = usize::from(direction.payer);
            if side > 1 {
                return Err("invalid contract side");
            }
            let payer = contract.parties[side];
            let receiver = contract.parties[1 - side];
            for item in direction.initial.iter() {
                if !next_assets.can_receive(receiver, item.resource, item.value)? {
                    return Ok(None);
                }
                if next_assets.transfer(payer, receiver, item.resource, item.value)? != item.value {
                    return Ok(None);
                }
            }
        }
        let mut next_book = self.clone();
        let number = next_book
            .insert(contract)
            .ok_or("contract creation failed")?;
        *self = next_book;
        *host = next_assets;
        Ok(Some(number))
    }

    /// Consider offers nearest first, committing the first fully payable and receivable match.
    /// Limits count active records of this kind; `None` means no active-record limit.
    ///
    /// # Errors
    /// Refuses inconsistent terms or asset operations without a partial initial payment.
    #[expect(
        clippy::too_many_arguments,
        reason = "Matching uses the kind's range, limits and acceptance threshold together."
    )]
    pub fn match_offers<H: InitialPaymentHost>(
        &mut self,
        host: &mut H,
        seeker: u64,
        kind: &str,
        max_distance_m: u64,
        seeker_limit: Option<usize>,
        offerer_limit: Option<usize>,
        minimum_credit: u16,
        today: Date,
        seeker_new_limit: Option<&NewLimit>,
        offerer_new_limit: Option<&NewLimit>,
        offers: &[Offer],
    ) -> Result<Option<u64>, &'static str> {
        let count = |book: &Self, pop, side: u8| {
            book.records
                .values()
                .filter(|record| record.kind == kind && record.parties[usize::from(side)] == pop)
                .count()
        };
        let mut ordered: Vec<_> = offers.iter().collect();
        ordered.sort_by_key(|offer| (offer.distance_m, offer.order));
        for offer in ordered {
            if offer.distance_m > max_distance_m
                || offer.offerer == seeker
                || !offer.offerer_accepts
                || !offer.seeker_accepts
            {
                continue;
            }
            if offer.contract.kind != kind
                || !offer.contract.parties.contains(&seeker)
                || !offer.contract.parties.contains(&offer.offerer)
            {
                return Err("offer parties or kind differ");
            }
            let seeker_side = u8::try_from(
                offer
                    .contract
                    .parties
                    .iter()
                    .position(|&pop| pop == seeker)
                    .ok_or("seeker missing")?,
            )
            .map_err(|_| "invalid side")?;
            let offerer_side = 1 - seeker_side;
            if seeker_limit.is_some_and(|limit| count(self, seeker, seeker_side) >= limit)
                || offerer_limit
                    .is_some_and(|limit| count(self, offer.offerer, offerer_side) >= limit)
            {
                continue;
            }
            if let Some(limit) = seeker_new_limit
                && self
                    .matched_count(seeker, &limit.group, limit.window, today)
                    .ok_or("invalid seeker match counter")?
                    >= limit.count
            {
                continue;
            }
            if let Some(limit) = offerer_new_limit
                && self
                    .matched_count(offer.offerer, &limit.group, limit.window, today)
                    .ok_or("invalid offerer match counter")?
                    >= limit.count
            {
                continue;
            }
            let mut book = self.clone();
            let mut assets = host.clone();
            if let Some(number) = book.commit_initial(
                &mut assets,
                offer.contract.clone(),
                seeker,
                Some(minimum_credit),
            )? {
                if let Some(limit) = seeker_new_limit {
                    book.note_match(seeker, limit, today)
                        .ok_or("invalid seeker match counter")?;
                }
                if let Some(limit) = offerer_new_limit {
                    book.note_match(offer.offerer, limit, today)
                        .ok_or("invalid offerer match counter")?;
                }
                *self = book;
                *host = assets;
                return Ok(Some(number));
            }
        }
        Ok(None)
    }

    /// Award a clean calendar year and clear its flags, before January's forced ends and payments.
    ///
    /// # Errors
    /// Refuses flags for a pop without saved credit, leaving the book unchanged.
    pub fn finish_year(&mut self) -> Result<(), &'static str> {
        if self.years.keys().any(|pop| !self.credit.contains_key(pop)) {
            return Err("clean-year credit missing");
        }
        for (pop, flags) in std::mem::take(&mut self.years) {
            if flags.owed && !flags.short {
                self.credit
                    .get_mut(&pop)
                    .ok_or("clean-year credit missing")?
                    .award(5);
            }
        }
        Ok(())
    }

    /// Enter the first contract stage of a calendar year, settling the prior year's flags once.
    ///
    /// # Errors
    /// Refuses a backwards clock or missing credit without changing the book.
    pub fn begin_year(&mut self, year: u16) -> Result<(), &'static str> {
        if self.year.is_some_and(|previous| year < previous) {
            return Err("contract year moved backwards");
        }
        if self.year.is_some_and(|previous| year > previous) {
            self.finish_year()?;
        }
        self.year = Some(year);
        Ok(())
    }

    /// Count matching contracts in the given calendar window, treating an older window as zero.
    #[must_use]
    pub fn matched_count(
        &self,
        pop: u64,
        group: &str,
        window: LimitWindow,
        today: Date,
    ) -> Option<u32> {
        if group.is_empty() {
            return None;
        }
        let current = window.number(today)?;
        let Some(counter) = self
            .new_counts
            .get(&pop)
            .and_then(|entries| entries.iter().find(|entry| entry.group == group))
        else {
            return Some(0);
        };
        if counter.window != window || counter.number > current {
            return None;
        }
        Some(if counter.number == current {
            counter.count
        } else {
            0
        })
    }

    /// Record one successful ordinary match; forced successors and renewals do not call this.
    /// Returns `None` for an invalid date or window, exhausted limit, or overflow, without mutation.
    pub fn note_match(&mut self, pop: u64, limit: &NewLimit, today: Date) -> Option<()> {
        let count = self.matched_count(pop, &limit.group, limit.window, today)?;
        if count >= limit.count {
            return None;
        }
        let number = limit.window.number(today)?;
        let next_count = count.checked_add(1)?;
        let entries = self.new_counts.entry(pop).or_default();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.group == limit.group) {
            entry.number = number;
            entry.count = next_count;
        } else {
            entries.push(NewCounter {
                group: limit.group.clone(),
                window: limit.window,
                number,
                count: next_count,
            });
            entries.sort_by(|a, b| a.group.cmp(&b.group));
        }
        Some(())
    }
}
