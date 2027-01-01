//! Held contracts, keeper debts, alms, and release of settled estates.

use super::closeout::{lot_value, pay_taken, transfer_counted};
use super::{
    AnimalLot, CloseoutHost, ContractBook, EstateHold, Resource, SettlementHost, WorldAssets,
    settle_estate_direction,
};

/// A settlement view which draws one deceased payer's saved locks without reapplying an ownership share.
#[derive(Clone)]
pub struct EstateAssets<'a> {
    /// The mutable contract-stage world.
    pub world: WorldAssets<'a>,
    /// The estate whose locked assets are collected.
    pub hold: EstateHold,
}

impl EstateAssets<'_> {
    fn reconcile_spent_locks(&mut self, before: &EstateHold, place: usize) -> Option<()> {
        for (&building, resources) in &before.buildings {
            for (&resource, &old) in resources {
                let left = self
                    .hold
                    .buildings
                    .get(&building)
                    .and_then(|items| items.get(&resource))
                    .copied()
                    .unwrap_or(0);
                let spent = old.checked_sub(left)?;
                if spent == 0 {
                    continue;
                }
                let total = self
                    .world
                    .locks
                    .get_mut(place)?
                    .get_mut(&(building, resource))?;
                *total = total.checked_sub(spent)?;
                if let Resource::Good(good) = resource {
                    let old_make = before
                        .building_made
                        .get(&building)
                        .and_then(|goods| goods.get(&good))
                        .copied()
                        .unwrap_or(0);
                    let left_make = self
                        .hold
                        .building_made
                        .get(&building)
                        .and_then(|goods| goods.get(&good))
                        .copied()
                        .unwrap_or(0);
                    let spent_make = old_make.checked_sub(left_make)?;
                    if spent_make > 0 {
                        let total_make = self
                            .world
                            .made_locks
                            .get_mut(place)?
                            .get_mut(&(building, good))?;
                        *total_make = total_make.checked_sub(spent_make)?;
                    }
                }
            }
        }
        Some(())
    }
}

impl SettlementHost for EstateAssets<'_> {
    fn transfer(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<u64, &'static str> {
        if payer != self.hold.pop || self.world.estates.contains(&receiver) {
            return Err("invalid estate settlement parties");
        }
        let mut next = self.clone();
        let (place, slot) = next.world.location(payer).ok_or("estate payer missing")?;
        let before = next.hold.clone();
        let paid = match resource {
            Resource::Good(index) => {
                let good = usize::try_from(index)
                    .ok()
                    .filter(|&good| good < next.world.rules.goods.len())
                    .ok_or("invalid contract good")?;
                let held =
                    crate::workshop_earnings::holdings(&next.world.state.places[place], good);
                let (units, mut age) = next
                    .hold
                    .draw_good_with_age(&mut next.world.state.places[place], index, requested)
                    .ok_or("estate good draw failed")?;
                // Personal fuel alone backs the comfort set-aside, and the fall of the personal lock is what was drawn from it.
                let locked = |hold: &EstateHold| hold.personal.get(&index).copied().unwrap_or(0);
                let personal = locked(&before)
                    .checked_sub(locked(&next.hold))
                    .ok_or("estate locks inconsistent")?;
                crate::fuel::debit_comfort_first(
                    next.world.rules,
                    &mut next.world.state.places[place].pops[slot],
                    good,
                    personal,
                );
                crate::workshop_earnings::contract_payment(
                    next.world.rules,
                    &mut next.world.state.places[place],
                    good,
                    &held,
                )
                .map_err(|_| "estate workshop earnings failed")?;
                let total = next.world.stock_flows[place]
                    .paid
                    .get_mut(good)
                    .ok_or("contract good missing")?;
                *total = total
                    .checked_add(units)
                    .ok_or("contract payment overflow")?;
                next.reconcile_spent_locks(&before, place)
                    .ok_or("estate locks inconsistent")?;
                next.world
                    .receive_good_payment(receiver, good, units, &mut age)?;
                units
            }
            Resource::Herd(index) => {
                let taken = self.held_herd(index, requested)?;
                self.transfer_herd(receiver, index, &taken)?;
                let heads = crate::animal_lots::heads(&taken);
                return u64::try_from(heads).map_err(|_| "contract herd overflow");
            }
        };
        *self = next;
        Ok(paid)
    }
    fn unit_value(&self, payer: u64, resource: Resource) -> Result<u128, &'static str> {
        if payer != self.hold.pop {
            return Err("invalid estate payer");
        }
        self.world.unit_value(payer, resource)
    }
}

impl CloseoutHost for EstateAssets<'_> {
    fn substitutable(&self) -> Vec<Resource> {
        self.world.substitutable()
    }
    fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str> {
        if payer != self.hold.pop {
            return Err("invalid estate payer");
        }
        let (place, _) = self.world.location(payer).ok_or("estate payer missing")?;
        let mut next = self.world.state.places[place].clone();
        let mut hold = self.hold.clone();
        match resource {
            Resource::Good(good) => hold.draw_good(&mut next, good, u64::MAX),
            Resource::Herd(species) => hold
                .draw_herd(self.world.rules, &mut next, species, u64::MAX)
                .and_then(|taken| taken.heads().ok()),
        }
        .ok_or("estate availability check failed")
    }
    fn lots(&self, payer: u64, resource: Resource) -> Result<Vec<AnimalLot>, &'static str> {
        match resource {
            Resource::Good(_) => Ok(vec![AnimalLot::counted(self.available(payer, resource)?)]),
            Resource::Herd(_) if payer != self.hold.pop => Err("invalid estate payer"),
            Resource::Herd(species) => self.held_herd(species, u64::MAX),
        }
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
            Resource::Herd(_) if payer != self.hold.pop => Err("invalid estate payer"),
            Resource::Herd(index) => self.transfer_herd(receiver, index, lots),
        }
    }
}

impl EstateAssets<'_> {
    /// The first `most` animals that are held for the estate, in the order in which they are drawn.
    fn held_herd(&self, species: u32, most: u64) -> Result<Vec<AnimalLot>, &'static str> {
        let (place, _) = self
            .world
            .location(self.hold.pop)
            .ok_or("estate payer missing")?;
        let mut next = self.world.state.places[place].clone();
        let taken = self
            .hold
            .clone()
            .draw_herd(self.world.rules, &mut next, species, most)
            .ok_or("estate availability check failed")?;
        Ok(taken.lots())
    }

    /// These animals that are held for the estate to its creditor, who gets them all at once.
    fn transfer_herd(
        &mut self,
        receiver: u64,
        index: u32,
        lots: &[AnimalLot],
    ) -> Result<(), &'static str> {
        let mut next = self.clone();
        let payer = self.hold.pop;
        let (place, _) = self.world.location(payer).ok_or("estate payer missing")?;
        let before = self.hold.clone();
        let taken = next
            .hold
            .draw_herd_lots(
                next.world.rules,
                &mut next.world.state.places[place],
                index,
                lots,
            )
            .ok_or("estate herd draw failed")?;
        next.reconcile_spent_locks(&before, place)
            .ok_or("estate locks inconsistent")?;
        let species = usize::try_from(index).map_err(|_| "invalid contract herd")?;
        next.world.receive_herd_payment(receiver, species, taken)?;
        *self = next;
        Ok(())
    }
}

// Keeper debts are valued claims, so exhaust each estate source before trying
// the next, ranking the goods in that source by unit value.
pub(super) fn settle_keeper_debt_estate(
    assets: &mut EstateAssets<'_>,
    debtor: u64,
    creditor: u64,
    principal_milli: u128,
) -> Result<(), &'static str> {
    let mut left = principal_milli
        .checked_mul(1_000_000)
        .ok_or("debt value overflow")?;
    for source in 0..3 {
        let full = assets.hold.clone();
        if source != 0 {
            assets.hold.personal.clear();
        }
        if source != 1 {
            assets.hold.buildings.clear();
        }
        if source != 2 {
            assets.hold.accounts.clear();
        }
        let mut goods = Vec::new();
        for resource in assets.substitutable() {
            let value = assets.unit_value(debtor, resource)?;
            for lot in assets.lots(debtor, resource)? {
                let value = lot_value(value, lot.pm()).ok_or("debt value overflow")?;
                goods.push(((resource, lot), value));
            }
        }
        goods.sort_by_key(|(_, value)| std::cmp::Reverse(*value));
        let mut taken = Vec::new();
        for ((resource, lot), value) in goods {
            if left == 0 {
                break;
            }
            if value == 0 {
                continue;
            }
            let amount = u64::try_from((left / value).min(u128::from(lot.heads)))
                .map_err(|_| "debt unit overflow")?;
            if amount == 0 {
                continue;
            }
            taken.push((
                resource,
                AnimalLot {
                    heads: amount,
                    ..lot
                },
            ));
            left = left
                .checked_sub(
                    u128::from(amount)
                        .checked_mul(value)
                        .ok_or("debt value overflow")?,
                )
                .ok_or("debt overpayment")?;
        }
        pay_taken(assets, debtor, creditor, taken)?;
        let filtered = std::mem::replace(&mut assets.hold, full);
        match source {
            0 => assets.hold.personal = filtered.personal,
            1 => {
                assets.hold.buildings = filtered.buildings;
                assets.hold.building_made = filtered.building_made;
            }
            _ => assets.hold.accounts = filtered.accounts,
        }
    }
    Ok(())
}

/// Settle and remove contracts with at least one dead party, leaving their remaining holds for release.
/// Both-dead contracts dissolve; amounts owed to a dead party lapse, without changing credit.
///
/// # Errors
/// Refuses inconsistent saved holds or failed transfers without changing the book or world.
pub fn settle_held_contracts(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    book: &mut ContractBook,
    now: u64,
) -> Result<(), &'static str> {
    let mut next = book.clone();
    let mut world = WorldAssets::new(rules, state, &next, now).ok_or("invalid estate world")?;
    settle_held_contracts_in_world(&mut world, &mut next)?;
    *state = world.state;
    *book = next;
    Ok(())
}

/// Settle estates against an existing stage snapshot, retaining its remaining allowances.
///
/// # Errors
/// Rejects inconsistent holds or transfers without changing the book or stage.
pub fn settle_held_contracts_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
) -> Result<(), &'static str> {
    let mut next = book.clone();
    let staged = world.clone();
    let staged = settle_held_contracts_owned(staged, &mut next)?;
    *world = staged;
    *book = next;
    Ok(())
}

/// Settle held contracts on an owned private world and working book.
/// An error invalidates the enclosing transaction, including the book.
pub(super) fn settle_held_contracts_owned<'a>(
    mut staged: WorldAssets<'a>,
    next: &mut ContractBook,
) -> Result<WorldAssets<'a>, &'static str> {
    let ending: Vec<_> = next
        .records
        .iter()
        .filter(|(_, contract)| {
            contract
                .parties
                .iter()
                .any(|pop| next.estates.contains_key(pop))
        })
        .map(|(&number, _)| number)
        .collect();
    for number in ending {
        let record = next
            .records
            .remove(&number)
            .ok_or("estate contract missing")?;
        if record.kind == "debt" {
            let debt = next
                .keeper_debts
                .remove(&number)
                .ok_or("estate debt missing")?;
            let [creditor, debtor] = record.parties;
            if !next.estates.contains_key(&creditor)
                && let Some(hold) = next.estates.remove(&debtor)
            {
                let mut assets = EstateAssets {
                    world: staged,
                    hold,
                };
                settle_keeper_debt_estate(&mut assets, debtor, creditor, debt.principal_milli)?;
                next.estates.insert(debtor, assets.hold);
                staged = assets.world;
            }
            continue;
        }
        if record
            .parties
            .iter()
            .all(|pop| next.estates.contains_key(pop))
        {
            continue;
        }
        for direction in &record.directions {
            let side = usize::from(direction.payer);
            if side > 1 {
                return Err("invalid contract side");
            }
            let payer = record.parties[side];
            let Some(hold) = next.estates.remove(&payer) else {
                continue;
            };
            let mut assets = EstateAssets {
                world: staged,
                hold,
            };
            settle_estate_direction(&mut assets, payer, record.parties[1 - side], direction)?;
            next.estates.insert(payer, assets.hold);
            staged = assets.world;
        }
    }
    Ok(staged)
}

/// The living peasant and labourer pops of a place, in alms order.
fn alms_receivers(
    rules: &crate::Rules,
    place: &crate::PlaceState,
) -> Result<Vec<usize>, &'static str> {
    let mut order = crate::alms_order(
        rules,
        &crate::food_plan::AlmsDay::of(rules, place).map_err(|_| "estate alms day invalid")?,
        &place.pops,
        &crate::storehouse_accounts(&place.buildings),
    )
    .map_err(|_| "estate alms order invalid")?;
    order.retain(|&index| {
        let pop = &place.pops[index];
        matches!(pop.kind.as_str(), "peasant" | "labourer")
            && (pop.workers > 0 || pop.dependents > 0)
    });
    Ok(order)
}

/// Pass the free vehicles of a released estate, or of any pop with nobody left, to the largest living owner of the place's first
/// owned church, else to the first pop that alms reach. With neither they stay with the dead pop's slot, as does a vehicle that the
/// plan of a job it still holds names: a saved plan's vehicles are its trader's.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn release_vehicles(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    dead: usize,
) -> Result<(), &'static str> {
    let slot = u32::try_from(dead).map_err(|_| "estate pop invalid")?;
    let mut passed: std::collections::BTreeSet<_> = place
        .trade
        .vehicles
        .iter()
        .filter(|vehicle| vehicle.pop == slot && vehicle.free)
        .map(|vehicle| vehicle.number)
        .collect();
    for job in place.trade.jobs.iter().filter(|job| job.pop == slot) {
        if let crate::trade_data::JobKind::Trade { plan } = &job.kind {
            passed.retain(|number| !plan.vehicles.contains(number));
        }
    }
    if passed.is_empty() {
        return Ok(());
    }
    // Reading the owners settles the buildings' records, so it is done on a copy.
    let mut buildings = place.buildings.clone();
    let mut receiver = None;
    for index in 0..buildings.len() {
        if !is_church(rules, &buildings[index]) {
            continue;
        }
        let shares = crate::resolve_owner_shares_for(&place.pops, &mut buildings, index)
            .map_err(|_| "estate church owners invalid")?;
        receiver = (0..shares.len())
            .filter(|&pop| {
                shares[pop] > 0 && (place.pops[pop].workers > 0 || place.pops[pop].dependents > 0)
            })
            .max_by_key(|&pop| (shares[pop], std::cmp::Reverse(pop)));
        if receiver.is_some() {
            break;
        }
    }
    if receiver.is_none() {
        receiver = alms_receivers(rules, place)?.first().copied();
    }
    let Some(receiver) = receiver else {
        return Ok(());
    };
    let receiver = u32::try_from(receiver).map_err(|_| "estate pop invalid")?;
    for vehicle in &mut place.trade.vehicles {
        if passed.contains(&vehicle.number) {
            vehicle.pop = receiver;
        }
    }
    Ok(())
}

fn is_church(rules: &crate::Rules, building: &crate::BuildingState) -> bool {
    rules
        .buildings
        .iter()
        .any(|kind| kind.id == building.kind && kind.church)
}

fn estate_alms(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    good: usize,
    mut remaining: u64,
) -> Result<u64, &'static str> {
    let mut indexes = Vec::new();
    let mut weights = Vec::new();
    let mut caps = Vec::new();
    for (index, building) in place.buildings.iter().enumerate() {
        if !is_church(rules, building) {
            continue;
        }
        let mut copy = building.clone();
        let left = if copy.storehouse_accounts.is_some() {
            crate::receive_storehouse(rules, &mut copy, None, good, remaining)
        } else {
            crate::receive_building(rules, &mut copy, good, remaining)
        }
        .map_err(|_| "estate church receipt failed")?;
        indexes.push(index);
        weights.push(u64::from(building.levels));
        caps.push(remaining - left);
    }
    let shares = crate::split_with_caps(remaining, &weights, &caps)?;
    for (index, share) in indexes.into_iter().zip(shares) {
        let building = &mut place.buildings[index];
        let left = if building.storehouse_accounts.is_some() {
            crate::receive_storehouse(rules, building, None, good, share)
        } else {
            crate::receive_building(rules, building, good, share)
        }
        .map_err(|_| "estate church receipt failed")?;
        remaining -= share - left;
    }
    for index in alms_receivers(rules, place)? {
        if remaining == 0 {
            break;
        }
        remaining = crate::receive_pop(rules, &mut place.pops[index], good, remaining)
            .map_err(|_| "estate alms receipt failed")?;
        for building in &mut place.buildings {
            if remaining == 0 {
                break;
            }
            if building.storehouse_accounts.is_some() {
                remaining =
                    crate::receive_storehouse(rules, building, Some(index), good, remaining)
                        .map_err(|_| "estate alms account failed")?;
            }
        }
    }
    Ok(remaining)
}

/// Release settled holds: building assets remain in place; personal and account goods go to alms.
///
/// # Errors
/// Refuses unsettled contracts, inconsistent locks or invalid receipts without changing state or book.
pub fn release_settled_estates(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    book: &mut ContractBook,
) -> Result<(), &'static str> {
    check_estates_settled(book)?;
    let mut next = state.clone();
    let mut next_book = book.clone();
    release_estates(rules, &mut next, &mut next_book)?;
    *state = next;
    *book = next_book;
    Ok(())
}

fn check_estates_settled(book: &ContractBook) -> Result<(), &'static str> {
    if book.records.values().any(|record| {
        record
            .parties
            .iter()
            .any(|pop| book.estates.contains_key(pop))
    }) {
        return Err("estate contracts not settled");
    }
    Ok(())
}

// Receivers take no age, so each debit moves its share into a fresh age and drops it.
fn debit_released_personal(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    good: u32,
    amount: u64,
) -> Result<(), &'static str> {
    let index = usize::try_from(good)
        .ok()
        .filter(|&index| index < rules.goods.len())
        .ok_or("estate good invalid")?;
    let stock = *pop.stock.get(index).ok_or("estate stock missing")?;
    let left = stock.checked_sub(amount).ok_or("estate stock missing")?;
    pop.consumption
        .stock_spoilage
        .transfer(
            &mut crate::spoilage::Ages::default(),
            good,
            stock,
            amount,
            0,
            1,
        )
        .ok_or("estate stock age invalid")?;
    crate::fuel::debit_comfort_first(rules, pop, index, amount);
    pop.stock[index] = left;
    Ok(())
}

// The comfort set-aside is backed by personal fuel alone, so an account debit leaves it.
fn debit_released_account(
    building: &mut crate::BuildingState,
    pop: usize,
    good: u32,
    amount: u64,
) -> Result<(), &'static str> {
    let index = usize::try_from(good).map_err(|_| "estate good invalid")?;
    let owner = u32::try_from(pop).map_err(|_| "estate pop invalid")?;
    let stock = building
        .storehouse_accounts
        .as_ref()
        .and_then(|accounts| accounts.pops.get(pop)?.get(index).copied())
        .filter(|&stock| amount <= stock)
        .ok_or("estate account missing")?;
    // No entry means no age to move, but a saved empty entry is itself invalid.
    if let Some(ages) = building.recipe_state.account_spoilage.get_mut(&owner) {
        if ages.is_empty() {
            return Err("estate account age invalid");
        }
        ages.transfer(
            &mut crate::spoilage::Ages::default(),
            good,
            stock,
            amount,
            0,
            1,
        )
        .ok_or("estate account age invalid")?;
        if ages.is_empty() {
            building.recipe_state.account_spoilage.remove(&owner);
        }
    }
    crate::debit_storehouse(building, Some(pop), index, amount)
        .map_err(|_| "estate account missing")
}

fn release_estates(
    rules: &crate::Rules,
    next: &mut crate::EconomyState,
    next_book: &mut ContractBook,
) -> Result<(), &'static str> {
    let holds = std::mem::take(&mut next_book.estates);
    next_book.estate_order.clear();
    for hold in holds.into_values() {
        let place = next
            .places
            .iter_mut()
            .find(|place| place.id == hold.place)
            .ok_or("estate place missing")?;
        let pop = place
            .pops
            .iter()
            .position(|pop| pop.id == hold.pop)
            .ok_or("estate pop missing")?;
        // Before the goods go out, so that the vehicles follow the same alms order as the first of them.
        release_vehicles(rules, place, pop)?;
        // Released building locks become old stock; their physical goods stay in place.
        for (&building, goods) in &hold.building_made {
            for (&good, &amount) in goods {
                let state = place
                    .buildings
                    .get_mut(building as usize)
                    .ok_or("estate building missing")?;
                let make = state
                    .monthly_make
                    .get_mut(&good)
                    .ok_or("estate make missing")?;
                *make = make.checked_sub(amount).ok_or("estate make underflow")?;
                if *make == 0 {
                    state.monthly_make.remove(&good);
                }
            }
        }
        let mut amounts = hold.personal;
        for (&good, &amount) in &amounts {
            debit_released_personal(rules, &mut place.pops[pop], good, amount)?;
        }
        for (slot, goods) in hold.accounts {
            let building = place
                .buildings
                .get_mut(usize::try_from(slot).map_err(|_| "estate building invalid")?)
                .ok_or("estate building missing")?;
            for (good, amount) in goods {
                debit_released_account(building, pop, good, amount)?;
                let total = amounts.entry(good).or_default();
                *total = total.checked_add(amount).ok_or("estate amount overflow")?;
            }
        }
        for (good, amount) in amounts {
            let good = usize::try_from(good).map_err(|_| "estate good invalid")?;
            let lost = estate_alms(rules, place, good, amount)?;
            if lost > 0 {
                place.counters.current.losses = place
                    .counters
                    .current
                    .losses
                    .checked_add(lost)
                    .ok_or("estate loss overflow")?;
                crate::add_counter_units(
                    &mut place.counters.current.lost,
                    rules.goods.len(),
                    good,
                    lost,
                    "contracts.lost",
                )
                .map_err(|_| "estate loss overflow")?;
                place.pops[pop].counters.current.losses = place.pops[pop]
                    .counters
                    .current
                    .losses
                    .checked_add(lost)
                    .ok_or("estate loss overflow")?;
            }
        }
    }
    for place in &mut next.places {
        crate::food_plan::renew(rules, place, next_book).map_err(|_| "estate food plan invalid")?;
    }
    Ok(())
}

/// Release estates inside an existing contract stage without resetting its ownership allowances.
///
/// # Errors
/// Refuses unsettled contracts, inconsistent locks or failed routing without changing the stage or book.
pub fn release_settled_estates_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
) -> Result<(), &'static str> {
    let mut staged = world.clone();
    let mut next = book.clone();
    release_settled_estates_in_transaction(&mut staged, &mut next)?;
    *world = staged;
    *book = next;
    Ok(())
}

/// Release holds on the enclosing private stage. On error, discard the stage and book.
pub(super) fn release_settled_estates_in_transaction(
    staged: &mut WorldAssets<'_>,
    next: &mut ContractBook,
) -> Result<(), &'static str> {
    for hold in next.estates.values() {
        let place = staged
            .state
            .places
            .iter()
            .position(|place| place.id == hold.place)
            .ok_or("estate place missing")?;
        for (&building, resources) in &hold.buildings {
            for (&resource, &quantity) in resources {
                let total = staged.locks[place]
                    .get_mut(&(building, resource))
                    .ok_or("estate lock missing")?;
                *total = total.checked_sub(quantity).ok_or("estate lock underflow")?;
            }
        }
        for (&building, goods) in &hold.building_made {
            for (&good, &quantity) in goods {
                let total = staged.made_locks[place]
                    .get_mut(&(building, good))
                    .ok_or("estate make lock missing")?;
                *total = total
                    .checked_sub(quantity)
                    .ok_or("estate make lock underflow")?;
            }
        }
        staged.estates.remove(&hold.pop);
    }
    let loss_before: Vec<Vec<u64>> = staged
        .state
        .places
        .iter()
        .map(|place| place.counters.current.lost.clone())
        .collect();
    check_estates_settled(next)?;
    release_estates(staged.rules, &mut staged.state, next)?;
    for (index, place) in staged.state.places.iter().enumerate() {
        for good in 0..staged.rules.goods.len() {
            let before = loss_before[index].get(good).copied().unwrap_or(0);
            let after = place.counters.current.lost.get(good).copied().unwrap_or(0);
            let loss = after
                .checked_sub(before)
                .ok_or("estate loss counter decreased")?;
            staged.stock_flows[index].alms_lost[good] = staged.stock_flows[index].alms_lost[good]
                .checked_add(loss)
                .ok_or("estate loss overflow")?;
        }
    }
    Ok(())
}
