//! The world asset adapter used during contract payments.

use super::closeout::CloseoutHost as _;
use super::{
    AnimalLot, Arrivals, ContractBook, HerdTransfer, PlaceAssetStage, PlaceEstateLocks, Resource,
    Stand, whole_share,
};
use std::borrow::Cow;

#[derive(Clone)]
pub(super) struct ContractStockFlow {
    pub(super) received: Vec<u64>,
    pub(super) paid: Vec<u64>,
    pub(super) alms_lost: Vec<u64>,
    pub(super) routed: Vec<u64>,
}

/// A contract-stage view of live economy assets, with the opening ownership snapshot.
#[derive(Clone)]
pub struct WorldAssets<'a> {
    pub(super) rules: &'a crate::Rules,
    /// The economy copy on which stage transfers are applied.
    pub state: crate::EconomyState,
    pub(super) stages: Vec<PlaceAssetStage>,
    pub(super) locks: Vec<std::collections::BTreeMap<(u32, Resource), u64>>,
    pub(super) made_locks: Vec<std::collections::BTreeMap<(u32, u32), u64>>,
    pub(super) estates: std::collections::BTreeSet<u64>,
    /// By place, each home's own lots of food in the buildings as the stage opened, less what has been drawn of them since. None where no
    /// grain must be milled (CK-894).
    pub(super) lots: Vec<Option<std::sync::Arc<crate::food_lots::FoodLots>>>,
    pub(super) stock_flows: Vec<ContractStockFlow>,
    /// Heads one pop keeps for a renewed contract while its old one is settled.
    pub(super) set_aside: Option<HeadsAside>,
    now: u64,
}

/// A count of one pop's live animals that neither a claim nor a substitute may draw.
#[derive(Clone, Copy, Debug)]
pub(super) struct HeadsAside {
    pub(super) pop: u64,
    pub(super) resource: Resource,
    pub(super) heads: u64,
}

impl<'a> WorldAssets<'a> {
    /// Capture ownership and existing estate locks after the noon exchange.
    /// Returns `None` for inconsistent locks, duplicate pop identities or invalid ownership.
    #[must_use]
    pub fn new(
        rules: &'a crate::Rules,
        state: &crate::EconomyState,
        book: &ContractBook,
        now: u64,
    ) -> Option<Self> {
        Self::from_state(rules, Cow::Borrowed(state), book, now)
    }

    /// Capture the same opening snapshot, taking an already private economy by ownership when supplied.
    pub(super) fn from_state(
        rules: &'a crate::Rules,
        state: Cow<'_, crate::EconomyState>,
        book: &ContractBook,
        now: u64,
    ) -> Option<Self> {
        let mut identities = std::collections::BTreeSet::new();
        if state
            .places
            .iter()
            .flat_map(|place| &place.pops)
            .any(|pop| !identities.insert(pop.id))
        {
            return None;
        }
        let stages = state
            .places
            .iter()
            .map(|place| PlaceAssetStage::snapshot_with_estates(place, &book.estates))
            .collect::<Option<Vec<_>>>()?;
        let mut locks = Vec::with_capacity(state.places.len());
        let mut made_locks = Vec::with_capacity(state.places.len());
        let mut lots = Vec::with_capacity(state.places.len());
        let mut told = Vec::with_capacity(state.places.len());
        for place in &state.places {
            let held = PlaceEstateLocks::snapshot(place, book)?;
            told.extend(crate::food_plan::milling_active(rules).then(|| held.clone()));
            lots.push(if crate::food_plan::milling_active(rules) {
                let view = held.supply_view(place, rules)?;
                let prices = &place.prices_milli;
                let divided = crate::food_lots::divide_lots(rules, &view, prices).ok()?;
                Some(std::sync::Arc::new(divided))
            } else {
                None
            });
            locks.push(
                held.buildings
                    .into_iter()
                    .map(|((building, resource), amount)| {
                        Some(((u32::try_from(building).ok()?, resource), amount))
                    })
                    .collect::<Option<std::collections::BTreeMap<_, _>>>()?,
            );
            made_locks.push(
                held.building_made
                    .into_iter()
                    .map(|((building, good), amount)| {
                        Some(((u32::try_from(building).ok()?, good), amount))
                    })
                    .collect::<Option<std::collections::BTreeMap<_, _>>>()?,
            );
        }
        let place_count = state.places.len();
        let mut state = state.into_owned();
        // The homes' grain is reckoned with the holds that the lots were divided beside.
        for (place, held) in state.places.iter_mut().zip(told) {
            crate::food_plan::tell(rules, place, &held);
        }
        Some(Self {
            rules,
            state,
            stages,
            locks,
            made_locks,
            estates: book.estates.keys().copied().collect(),
            lots,
            stock_flows: vec![
                ContractStockFlow {
                    received: vec![0; rules.goods.len()],
                    paid: vec![0; rules.goods.len()],
                    alms_lost: vec![0; rules.goods.len()],
                    routed: vec![0; rules.goods.len()],
                };
                place_count
            ],
            set_aside: None,
            now,
        })
    }

    pub(crate) fn rules(&self) -> &'a crate::Rules {
        self.rules
    }

    pub(crate) fn now(&self) -> u64 {
        self.now
    }

    pub(crate) fn is_estate(&self, pop: u64) -> bool {
        self.estates.contains(&pop)
    }

    pub(crate) fn location(&self, id: u64) -> Option<(usize, usize)> {
        self.state
            .places
            .iter()
            .enumerate()
            .find_map(|(place, value)| {
                value
                    .pops
                    .iter()
                    .position(|pop| pop.id == id)
                    .map(|pop| (place, pop))
            })
    }

    /// Compute the per-building fief draw cap `min(live_spare, remaining_allowance)` for `lord`
    /// and `species` at the moment of an offer (CK-475 §3.4).
    pub(crate) fn fief_caps(
        &self,
        book: &ContractBook,
        lord: u64,
        species: usize,
    ) -> Option<Vec<u64>> {
        let (place_index, pop_index) = self.location(lord)?;
        let place = &self.state.places[place_index];
        let stage = &self.stages[place_index];
        let resource = Resource::Herd(u32::try_from(species).ok()?);
        let estate_locks = PlaceEstateLocks::snapshot(place, book)?;
        let plan = crate::status::herd_plan(self.rules, place, book, Some(&estate_locks))?;
        let mut caps = vec![0_u64; place.buildings.len()];
        for (building_index, building) in place.buildings.iter().enumerate() {
            if building.storehouse_accounts.is_some() || species >= building.herds.len() {
                continue;
            }
            let (share, total) = stage.share_ratio(building_index, pop_index)?;
            if share == 0 || total == 0 {
                continue;
            }
            let slot = u32::try_from(building_index).ok()?;
            let locked = *self.locks[place_index].get(&(slot, resource)).unwrap_or(&0);
            let unlocked = building.herds[species].checked_sub(locked)?;
            let max = crate::herd_maximums(self.rules, building)
                .ok()?
                .get(species)
                .copied()
                .flatten();
            let ordinary_line = max.map_or(0, |m| crate::herd_standard_level(self.rules, m));
            let status_reserve = plan.reserve[building_index][species];
            let floor_line = ordinary_line.max(status_reserve);
            let excess = unlocked.saturating_sub(floor_line);
            let live_spare = whole_share(excess, share, total)?;
            let allowance = stage.remaining_allowance(pop_index, building_index, resource)?;
            caps[building_index] = live_spare.min(allowance);
        }
        Some(caps)
    }

    /// Transfer a fief herd payment using each building's live spare / daily allowance cap.
    pub(crate) fn transfer_fief_herd(
        &mut self,
        book: &ContractBook,
        lord: u64,
        client: u64,
        species: usize,
        heads: u64,
    ) -> Result<Vec<AnimalLot>, &'static str> {
        if self.estates.contains(&lord) || self.estates.contains(&client) {
            return Err("estate requires estate settlement");
        }
        let (source, pop) = self.location(lord).ok_or("contract payer missing")?;
        let caps = self
            .fief_caps(book, lord, species)
            .ok_or("invalid fief caps")?;
        let taken = crate::contracts::asset_stage::draw_herd_capped(
            &mut self.stages[source],
            self.rules,
            &mut self.state.places[source],
            pop,
            species,
            heads,
            &self.locks[source],
            Some(&caps),
        )
        .ok_or("contract fief draw failed")?;
        let lots = taken.lots();
        if crate::animal_lots::heads(&lots) == u128::from(heads) {
            self.receive_herd_payment(client, species, taken)?;
        }
        Ok(lots)
    }

    /// Up to `requested` animals of a pop to another.
    pub(super) fn transfer_herd(
        &mut self,
        payer: u64,
        receiver: u64,
        index: u32,
        requested: u64,
    ) -> Result<u64, &'static str> {
        if self.estates.contains(&payer) || self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (source, pop) = self.location(payer).ok_or("contract payer missing")?;
        let species = usize::try_from(index).map_err(|_| "invalid contract herd")?;
        let resource = Resource::Herd(index);
        let requested = if self.heads_aside(payer, resource) > 0 {
            requested.min(self.available(payer, resource)?)
        } else {
            requested
        };
        let taken = crate::contracts::asset_stage::draw_herd(
            &mut self.stages[source],
            self.rules,
            &mut self.state.places[source],
            pop,
            species,
            requested,
            &self.locks[source],
        )
        .ok_or("contract herd draw failed")?;
        let heads = taken.heads().map_err(|_| "contract herd overflow")?;
        self.receive_herd_payment(receiver, species, taken)?;
        Ok(heads)
    }

    /// These animals of a pop to another, which gets them all at once.
    pub(super) fn transfer_herd_lots(
        &mut self,
        payer: u64,
        receiver: u64,
        index: u32,
        lots: &[AnimalLot],
    ) -> Result<(), &'static str> {
        if self.estates.contains(&payer) || self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (source, pop) = self.location(payer).ok_or("contract payer missing")?;
        let species = usize::try_from(index).map_err(|_| "invalid contract herd")?;
        let taken = crate::contracts::asset_stage::draw_herd_lots(
            &mut self.stages[source],
            self.rules,
            &mut self.state.places[source],
            pop,
            species,
            lots,
            &self.locks[source],
        )
        .ok_or("contract herds have changed")?;
        self.receive_herd_payment(receiver, species, taken)
    }

    /// Check the receiving side's own storage without mutating the world or using overflow.
    #[must_use]
    pub fn can_receive_good(&self, pop: u64, good: usize, units: u64) -> Option<bool> {
        let (place, slot) = self.location(pop)?;
        let mut copy = self.state.places[place].clone();
        let receipt = crate::contracts::asset_stage::receive_good(
            &self.stages[place],
            self.rules,
            &mut copy,
            slot,
            good,
            units,
            false,
        )?;
        Some(receipt.unplaced == 0)
    }

    /// Heads of `resource` set aside for `pop`.
    pub(super) fn heads_aside(&self, pop: u64, resource: Resource) -> u64 {
        self.set_aside
            .filter(|aside| aside.pop == pop && aside.resource == resource)
            .map_or(0, |aside| aside.heads)
    }

    /// Check whether owned herds can receive the entire initial animal payment.
    #[must_use]
    pub fn can_receive_herd(&self, pop: u64, species: usize, heads: u64) -> Option<bool> {
        Some(self.herd_room(pop, species, heads)? == heads)
    }

    /// How many of `heads` offered the pop's own herds place.
    pub(crate) fn herd_room(&self, pop: u64, species: usize, heads: u64) -> Option<u64> {
        let (place, slot) = self.location(pop)?;
        let mut copy = self.state.places[place].clone();
        let receipt = crate::contracts::asset_stage::receive_herd(
            &self.stages[place],
            self.rules,
            &mut copy,
            slot,
            species,
            Arrivals::of(Stand::Apart, HerdTransfer::healthy(heads, 0)),
        )?;
        heads.checked_sub(receipt.unplaced.heads)
    }

    fn record_loss(&mut self, place: usize, pop: usize, good: usize, units: u64) -> Option<()> {
        if units == 0 {
            return Some(());
        }
        let place = self.state.places.get_mut(place)?;
        place.counters.current.losses = place.counters.current.losses.checked_add(units)?;
        crate::add_counter_units(
            &mut place.counters.current.lost,
            self.rules.goods.len(),
            good,
            units,
            "contracts.lost",
        )
        .ok()?;
        let pop = place.pops.get_mut(pop)?;
        pop.counters.current.losses = pop.counters.current.losses.checked_add(units)?;
        Some(())
    }

    fn admit_good(&mut self, place: usize, good: usize) -> Result<(), &'static str> {
        let place = &mut self.state.places[place];
        let key = u32::try_from(good).map_err(|_| "invalid contract good")?;
        let base = self
            .rules
            .goods
            .get(good)
            .ok_or("invalid contract good")?
            .base_price
            .checked_mul(1000)
            .ok_or("contract base price overflow")?;
        let was_present = place.market.0.contains_key(&key);
        place.market.enter(key, base);
        place
            .market
            .0
            .get_mut(&key)
            .ok_or("contract market entry missing")?
            .absent_days = 0;
        if !was_present {
            *place
                .prices_milli
                .get_mut(good)
                .ok_or("contract price cache missing")? = base;
            *place
                .price_drift_carries
                .get_mut(good)
                .ok_or("contract carry cache missing")? = 0;
            if let Some(opening) = place.month_opening_prices_milli.get_mut(good) {
                *opening = base;
            }
        }
        Ok(())
    }

    pub(super) fn receive_good_payment(
        &mut self,
        receiver: u64,
        good: usize,
        units: u64,
        age: &mut crate::spoilage::Ages,
    ) -> Result<(), &'static str> {
        if self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (place, pop) = self.location(receiver).ok_or("contract receiver missing")?;
        let receipt = crate::contracts::asset_stage::receive_good_with_age(
            &self.stages[place],
            self.rules,
            &mut self.state.places[place],
            pop,
            good,
            units,
            true,
            age,
        )
        .ok_or("contract good receipt failed")?;
        let credited = receipt
            .held
            .checked_add(receipt.overflowed)
            .ok_or("contract receipt overflow")?;
        let routed = self.stock_flows[place]
            .routed
            .get_mut(good)
            .ok_or("contract good missing")?;
        *routed = routed
            .checked_add(units)
            .ok_or("contract receipt overflow")?;
        let total = self.stock_flows[place]
            .received
            .get_mut(good)
            .ok_or("contract good missing")?;
        *total = total
            .checked_add(credited)
            .ok_or("contract receipt overflow")?;
        self.record_loss(place, pop, good, receipt.unplaced)
            .ok_or("contract loss overflow")?;
        if receipt.held > 0 || receipt.overflowed > 0 {
            self.admit_good(place, good)?;
        }
        Ok(())
    }

    pub(super) fn receive_herd_payment(
        &mut self,
        receiver: u64,
        species: usize,
        taken: Arrivals,
    ) -> Result<(), &'static str> {
        let arrived = !taken.is_empty();
        if self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (place, pop) = self.location(receiver).ok_or("contract receiver missing")?;
        let animal = self
            .rules
            .herd_species
            .get(species)
            .ok_or("invalid contract herd")?;
        let good = self
            .rules
            .goods
            .iter()
            .position(|good| good.id == animal.animal)
            .ok_or("herd good missing")?;
        let receipt = crate::contracts::asset_stage::receive_herd(
            &self.stages[place],
            self.rules,
            &mut self.state.places[place],
            pop,
            species,
            taken,
        )
        .ok_or("contract herd receipt failed")?;
        let held_starved = self
            .hold_unplaced_herd(place, pop, species, receipt.unplaced)
            .ok_or("contract held-herd overflow")?;
        self.record_loss(place, pop, good, receipt.starved + held_starved)
            .ok_or("contract herd loss overflow")?;
        if arrived {
            self.admit_good(place, good)?;
        }
        Ok(())
    }

    /// Holds on offer what no herd had room for. Returns the heads that starved as they came together.
    fn hold_unplaced_herd(
        &mut self,
        place: usize,
        pop: usize,
        species: usize,
        held: HerdTransfer,
    ) -> Option<u64> {
        if held.heads == 0 {
            return (held.fleece == 0).then_some(0);
        }
        let number = self.state.trade.jobs.checked_add(1)?;
        let mut animals = vec![0; self.rules.herd_species.len()];
        *animals.get_mut(species)? = held.heads;
        let mut job = crate::Job {
            number,
            pop: u32::try_from(pop).ok()?,
            kind: crate::JobKind::Held { origin: animals },
            made: self.now,
            need_goods: vec![0; self.rules.goods.len()],
            need_animals: vec![0; self.rules.herd_species.len()],
            stock: vec![0; self.rules.goods.len()],
            animals: vec![0; self.rules.herd_species.len()],
            fleece: std::collections::BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            hands: None,
            given_up: Some(self.now),
        };
        let starved = crate::herd_condition::herd_of_job(&mut job, self.rules, species)
            .put(held)
            .ok()?;
        self.state.places.get_mut(place)?.trade.jobs.push(job);
        self.state.trade.jobs = number;
        Some(starved)
    }
}
