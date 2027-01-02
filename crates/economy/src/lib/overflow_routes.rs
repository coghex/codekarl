//! Overflow routes.

use crate::BTreeMap;
use crate::BuildingState;
use crate::DataError;
use crate::PopState;
use crate::ReceiptCaps;
use crate::Rules;
use crate::StorehouseAccounts;
use crate::building_room;
use crate::food_plan::AlmsDay;
use crate::is_craft_workshop;
use crate::largest_remainder;
use crate::ledger_ops::made_room::made_room_ml;
use crate::missing_data;
use crate::receive_pop;
use crate::resolve_owner_shares_for;
use crate::split_with_caps;
use crate::spoilage;
use crate::stock_receipts::receive_building_with_caps;
use crate::stock_receipts::receive_storehouse_with_caps;
use crate::store_capacity_ml;
use crate::workshop_earnings::makes;

/// A pop's held kcal over its daily burn, kept as the two whole numbers and compared by cross-multiplying.
struct AlmsRatio(u128, u128);

impl AlmsRatio {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        if let (Some(left), Some(right)) =
            (self.0.checked_mul(other.1), other.0.checked_mul(self.1))
        {
            return left.cmp(&right);
        }
        (num_bigint::BigUint::from(self.0) * num_bigint::BigUint::from(other.1))
            .cmp(&(num_bigint::BigUint::from(other.0) * num_bigint::BigUint::from(self.1)))
    }
}

/// The account table of every storehouse of a place.
#[must_use]
pub fn storehouse_accounts(buildings: &[BuildingState]) -> Vec<&StorehouseAccounts> {
    buildings
        .iter()
        .filter_map(|building| building.storehouse_accounts.as_ref())
        .collect()
}

/// The pops that take alms, in order: labourers, then the pops short of sixty days of food, the hungriest first.
/// A pop's food counts its own store, its pantry and its account at every storehouse in `accounts`.
///
/// # Errors
/// Returns an error when the people or their food overflow.
pub fn alms_order(
    rules: &Rules,
    alms: &AlmsDay,
    pops: &[PopState],
    accounts: &[&StorehouseAccounts],
) -> Result<Vec<usize>, DataError> {
    let mut order = Vec::new();
    for (index, _) in pops
        .iter()
        .enumerate()
        .filter(|(_, pop)| pop.kind == "labourer")
    {
        order.push(index);
    }
    let mut hungry = Vec::<(AlmsRatio, usize)>::new();
    for (index, pop) in pops
        .iter()
        .enumerate()
        .filter(|(_, pop)| pop.kind != "labourer")
    {
        let people = pop.workers.checked_add(pop.dependents).ok_or_else(|| {
            missing_data("alms.population".to_owned(), "population size overflow")
        })?;
        if people == 0 {
            continue;
        }
        let mut food = 0_u128;
        for (good_index, good) in rules.goods.iter().enumerate() {
            if good.kcal == 0 {
                continue;
            }
            let held = accounts
                .iter()
                .filter_map(|table| table.pops.get(index)?.get(good_index))
                .fold(
                    u128::from(pop.stock.get(good_index).copied().unwrap_or(0)),
                    |held, &units| held + u128::from(units),
                );
            food = food
                .checked_add(
                    held.checked_mul(u128::from(good.kcal)).ok_or_else(|| {
                        missing_data("alms.food".to_owned(), "food value overflow")
                    })?,
                )
                .ok_or_else(|| missing_data("alms.food".to_owned(), "food total overflow"))?;
        }
        let pantry = crate::food_plan::ready_pantry(rules, &pop.consumption.pantry_kcal)
            .map(u128::from)
            .sum::<u128>();
        food = food
            .checked_add(pantry)
            .ok_or_else(|| missing_data("alms.food".into(), "food total overflow"))?;
        let burn = pop.consumption.last_food_burn;
        let ratio = if burn > 0 {
            AlmsRatio(food, u128::from(burn))
        } else {
            AlmsRatio(food, u128::from(people) * 2400)
        };
        if crate::state_records::food::in_need(alms, index, ratio.0, ratio.1)? {
            hungry.push((ratio, index));
        }
    }
    hungry.sort_unstable_by(|(left, left_index), (right, right_index)| {
        left.compare(right)
            .then_with(|| left_index.cmp(right_index))
    });
    order.extend(hungry.into_iter().map(|(_, index)| index));
    Ok(order)
}

/// Where one share of a surplus landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Landing {
    /// A pop's account at a storehouse.
    Account { building: usize, pop: usize },
    /// A building's own stock.
    Building(usize),
    /// A pop's personal store.
    Pop(usize),
}

/// Units of one good on their way to a store: in the live place, at the opening's payday, or in the opening's receipts of a day.
/// The route decides where they go; this decides what fits there and carries their age and records along.
pub trait Surplus {
    /// The rules of the game.
    fn rules(&self) -> &Rules;
    /// The buildings of the place.
    fn buildings(&self) -> &[BuildingState];
    /// The good, by its place among the goods.
    fn good(&self) -> usize;
    /// The units not placed yet.
    fn left(&self) -> u64;
    /// How many of the units left an ordinary building would take.
    ///
    /// # Errors
    /// Returns an error for a building or stock that does not fit the rules.
    fn room(&self, building: usize) -> Result<u64, DataError>;
    /// Offer units to a building that is not a storehouse.
    ///
    /// # Errors
    /// Returns an error for a building or stock that does not fit the rules.
    fn give_building(&mut self, building: usize, offered: u64) -> Result<(), DataError>;
    /// Offer everything left to a pop's account at a storehouse.
    ///
    /// # Errors
    /// Returns an error for an account or stock that does not fit the rules.
    fn give_account(&mut self, building: usize, pop: usize) -> Result<(), DataError>;
    /// Offer everything left to a pop's personal store.
    ///
    /// # Errors
    /// Returns an error for a store that does not fit the rules.
    fn give_pop(&mut self, pop: usize) -> Result<(), DataError>;
    /// The homes that take alms, in order.
    ///
    /// # Errors
    /// Returns an error when the people or their food overflow.
    fn alms_order(&self) -> Result<Vec<usize>, DataError>;
}

/// How far along the owner's order a pop's surplus may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The pop's own stores: its buildings, its granaries and barns, and its accounts at storehouses it owns a share of.
    OwnStores,
    /// Its own stores, then its account at any other local storehouse.
    Voucher,
    /// All of the order, down to alms.
    Alms,
}

/// Whose surplus is placed, and what the caller leaves out.
pub struct Route<'a> {
    /// The pop whose surplus it is.
    pub giver: usize,
    /// The ownership shares of every building of the place, by building and pop.
    pub shares: &'a [Vec<u64>],
    /// A building that receives nothing at any step.
    pub left_out: Option<usize>,
    /// Pops that receive no alms, besides the giver.
    pub no_alms: &'a [usize],
    /// Whether the giver may keep goods on account at a storehouse. A pop with nobody left may not.
    pub accounts: bool,
    /// How far the surplus may go.
    pub reach: Reach,
}

/// What a route placed. The rest is still with the surplus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// Units in the pop's own stores.
    pub own: u64,
    /// Units placed after its own stores.
    pub beyond: u64,
}

/// Place what a pop's personal store cannot hold, in the owner's order (nobles-food r196, CK-661): the ordinary buildings it owns
/// by its shares, its granaries, its barns, its accounts at its own storehouses, a voucher at another storehouse, its workplaces if
/// it owns no building, the local religious buildings, then alms.
///
/// # Errors
/// Returns an error when a store on the way cannot be read or take its part.
pub fn place_surplus(
    goods: &mut impl Surplus,
    route: &Route<'_>,
    caps: &impl ReceiptCaps,
) -> Result<Placed, DataError> {
    let offered = goods.left();
    if offered == 0 {
        return Ok(Placed::default());
    }
    let mut ordinary = Vec::new();
    let mut stores = Vec::new();
    let mut own_storehouses = Vec::new();
    let mut other_storehouses = Vec::new();
    for (index, building) in goods.buildings().iter().enumerate() {
        if Some(index) == route.left_out {
            continue;
        }
        let share = route.shares[index][route.giver];
        let larger_first = std::cmp::Reverse(share);
        if building.storehouse_accounts.is_some() {
            if !route.accounts {
                continue;
            }
            if share > 0 {
                own_storehouses.push((larger_first, index));
            } else {
                other_storehouses.push(index);
            }
        } else if share > 0 {
            if building.storage.is_some() {
                stores.push((building.kind != "granary", larger_first, index));
            } else if has_use(goods.rules(), building, goods.good(), caps)? {
                ordinary.push((index, share));
            }
        }
    }
    stores.sort_unstable();
    own_storehouses.sort_unstable();
    split_among(goods, &ordinary)?;
    for (_, _, index) in stores {
        goods.give_building(index, goods.left())?;
    }
    for (_, index) in own_storehouses {
        goods.give_account(index, route.giver)?;
    }
    let own = offered - goods.left();
    if route.reach != Reach::OwnStores {
        for index in other_storehouses {
            goods.give_account(index, route.giver)?;
        }
    }
    if route.reach == Reach::Alms {
        if route.shares.iter().all(|shares| shares[route.giver] == 0) {
            let staffed = open_buildings(goods, route.left_out, |building| {
                building
                    .employment
                    .get(route.giver)
                    .map_or(0, |entry| entry.workers)
            });
            let mut workplaces = Vec::new();
            for (index, workers) in staffed {
                if has_use(goods.rules(), &goods.buildings()[index], goods.good(), caps)? {
                    workplaces.push((index, workers));
                }
            }
            split_among(goods, &workplaces)?;
        }
        give_away(goods, route.left_out, Some(route.giver), route.no_alms)?;
    }
    Ok(Placed {
        own,
        beyond: offered - own - goods.left(),
    })
}

/// Whether surplus of this good may enter an ordinary building. A workshop or lumber camp takes only what it makes or uses, because
/// other goods would take the room of its own products.
fn has_use(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    caps: &impl ReceiptCaps,
) -> Result<bool, DataError> {
    if !is_craft_workshop(&building.kind) && building.kind != "lumber_camp" {
        return Ok(true);
    }
    Ok(makes(rules, &building.kind, good) || caps.target(rules, building, good)? > 0)
}

/// How much of `offered` surplus may enter the building at all, before its caps. What a workshop only uses enters only the room that its
/// own products do not need: its store without the room for two months of its make (CK-821). Goods outside take no room. `stock` is
/// what counts as standing in the building.
///
/// # Errors
/// Returns an error for a building or stock that does not fit the rules.
pub fn open_to_surplus(
    rules: &Rules,
    building: &BuildingState,
    stock: &[u64],
    good: usize,
    offered: u64,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    if !has_use(rules, building, good, caps)? {
        return Ok(0);
    }
    let item = &rules.goods[good];
    if !is_craft_workshop(&building.kind)
        || makes(rules, &building.kind, good)
        || item.stacked_outside
        || item.volume_ml == 0
    {
        return Ok(offered);
    }
    let materials = rules
        .goods
        .iter()
        .zip(stock)
        .enumerate()
        .filter(|(index, (item, _))| !item.stacked_outside && !makes(rules, &building.kind, *index))
        .map(|(_, (item, units))| u128::from(item.volume_ml) * u128::from(*units))
        .sum::<u128>();
    let room = store_capacity_ml(rules, building)?
        .saturating_sub(made_room_ml(rules, building)?)
        .saturating_sub(materials);
    Ok(
        u64::try_from(room / u128::from(item.volume_ml))
            .map_or(offered, |units| units.min(offered)),
    )
}

/// The last two steps: the local religious buildings by their levels, then alms.
///
/// # Errors
/// Returns an error when a store on the way cannot be read or take its part.
pub fn give_away(
    goods: &mut impl Surplus,
    left_out: Option<usize>,
    giver: Option<usize>,
    no_alms: &[usize],
) -> Result<(), DataError> {
    if goods.left() == 0 {
        return Ok(());
    }
    let religious = open_buildings(goods, left_out, |building| {
        let church = goods
            .rules()
            .buildings
            .iter()
            .any(|kind| kind.id == building.kind && kind.church);
        if church {
            u64::from(building.levels)
        } else {
            0
        }
    });
    split_among(goods, &religious)?;
    // Alms are ready to eat. Grain that must be milled first is none (CK-894).
    if goods.left() == 0 || goods.rules().goods[goods.good()].is_unmilled() {
        return Ok(());
    }
    for pop in goods.alms_order()? {
        if Some(pop) != giver && !no_alms.contains(&pop) {
            goods.give_pop(pop)?;
        }
    }
    Ok(())
}

/// The buildings with a weight, but no storehouse, granary or barn and not the one left out.
fn open_buildings(
    goods: &impl Surplus,
    left_out: Option<usize>,
    weight: impl Fn(&BuildingState) -> u64,
) -> Vec<(usize, u64)> {
    goods
        .buildings()
        .iter()
        .enumerate()
        .filter(|(index, building)| {
            Some(*index) != left_out
                && building.storage.is_none()
                && building.storehouse_accounts.is_none()
        })
        .map(|(index, building)| (index, weight(building)))
        .filter(|(_, weight)| *weight > 0)
        .collect()
}

/// Split what is left among buildings by weight. The part that does not fit in one is shared again among the others.
fn split_among(goods: &mut impl Surplus, weighted: &[(usize, u64)]) -> Result<(), DataError> {
    if goods.left() == 0 || weighted.is_empty() {
        return Ok(());
    }
    let rooms = weighted
        .iter()
        .map(|&(index, _)| goods.room(index))
        .collect::<Result<Vec<_>, _>>()?;
    let weights = weighted
        .iter()
        .map(|&(_, weight)| weight)
        .collect::<Vec<_>>();
    let shares = split_with_caps(goods.left(), &weights, &rooms)
        .map_err(|error| missing_data("surplus.split".to_owned(), error))?;
    for (&(index, _), share) in weighted.iter().zip(shares) {
        goods.give_building(index, share)?;
    }
    Ok(())
}

/// A surplus in the live place. It moves the goods' age with them and lists where they landed.
pub struct LiveSurplus<'a, C> {
    rules: &'a Rules,
    alms: &'a AlmsDay,
    caps: &'a C,
    pops: &'a mut [PopState],
    buildings: &'a mut [BuildingState],
    good: usize,
    key: u32,
    left: u64,
    age: &'a mut spoilage::Ages,
    landings: Vec<(Landing, u64)>,
}

impl<'a, C: ReceiptCaps> LiveSurplus<'a, C> {
    /// The surplus of the places within reach, still to be counted.
    ///
    /// # Errors
    /// Refuses a good whose index is too large.
    #[expect(
        clippy::too_many_arguments,
        reason = "A surplus goes its way with the day it is given on, the caps of the stores and its giver."
    )]
    pub fn new(
        rules: &'a Rules,
        alms: &'a AlmsDay,
        caps: &'a C,
        pops: &'a mut [PopState],
        buildings: &'a mut [BuildingState],
        good: usize,
        units: u64,
        age: &'a mut spoilage::Ages,
    ) -> Result<Self, DataError> {
        let key = u32::try_from(good)
            .map_err(|_| missing_data("spoilage.route".into(), "good index overflow"))?;
        Ok(Self {
            rules,
            alms,
            caps,
            pops,
            buildings,
            good,
            key,
            left: units,
            age,
            landings: Vec::new(),
        })
    }

    /// Where the units landed, in the order they were placed.
    pub(super) fn into_landings(self) -> Vec<(Landing, u64)> {
        self.landings
    }

    /// Offer everything left to the common stock of the place's first storehouse. Only an ownerless building's goods go there.
    pub(super) fn give_common_stock(&mut self) -> Result<(), DataError> {
        let Some((index, building)) = self
            .buildings
            .iter_mut()
            .enumerate()
            .find(|(_, building)| building.storehouse_accounts.is_some())
        else {
            return Ok(());
        };
        let before = building
            .storehouse_accounts
            .as_ref()
            .map_or(0, |accounts| accounts.communal[self.good]);
        let received = self.left
            - receive_storehouse_with_caps(
                self.rules, building, None, self.good, self.left, self.caps,
            )?;
        carry_age(
            self.age,
            &mut building.recipe_state.communal_spoilage,
            self.key,
            &mut self.left,
            received,
            before,
        )?;
        self.landed(Landing::Building(index), received);
        Ok(())
    }

    /// Offer up to `offered` of the units left to a pop's personal store.
    pub(super) fn give_home(&mut self, index: usize, offered: u64) -> Result<(), DataError> {
        if offered == 0 {
            return Ok(());
        }
        let pop = &mut self.pops[index];
        let before = pop.stock[self.good];
        let received = offered - receive_pop(self.rules, pop, self.good, offered)?;
        carry_age(
            self.age,
            &mut pop.consumption.stock_spoilage,
            self.key,
            &mut self.left,
            received,
            before,
        )?;
        self.landed(Landing::Pop(index), received);
        Ok(())
    }

    /// Stack everything left at the building that made it, above its limit and outside the month's make (CK-686).
    pub(super) fn stack_at(&mut self, index: usize) -> Result<(), DataError> {
        if self.left == 0 {
            return Ok(());
        }
        let building = &mut self.buildings[index];
        let before = building.stock[self.good];
        let stacked = self.left;
        building.stock[self.good] = before
            .checked_add(stacked)
            .ok_or_else(|| missing_data("storage.stack".into(), "stacked stock overflow"))?;
        carry_age(
            self.age,
            &mut building.recipe_state.stock_spoilage,
            self.key,
            &mut self.left,
            stacked,
            before,
        )?;
        self.landed(Landing::Building(index), stacked);
        Ok(())
    }

    fn landed(&mut self, landing: Landing, received: u64) {
        if received > 0 {
            self.landings.push((landing, received));
        }
    }
}

/// Take units off a surplus with their part of its age.
fn carry_age(
    age: &mut spoilage::Ages,
    target: &mut spoilage::Ages,
    key: u32,
    left: &mut u64,
    received: u64,
    before: u64,
) -> Result<(), DataError> {
    if received > 0 {
        age.transfer(target, key, *left, received, before, 1)
            .ok_or_else(|| missing_data("spoilage.route".into(), "invalid receipt age"))?;
        *left -= received;
    }
    Ok(())
}

impl<C: ReceiptCaps> Surplus for LiveSurplus<'_, C> {
    fn rules(&self) -> &Rules {
        self.rules
    }

    fn buildings(&self) -> &[BuildingState] {
        self.buildings
    }

    fn good(&self) -> usize {
        self.good
    }

    fn left(&self) -> u64 {
        self.left
    }

    fn room(&self, index: usize) -> Result<u64, DataError> {
        let building = &self.buildings[index];
        let offered = open_to_surplus(
            self.rules,
            building,
            &building.stock,
            self.good,
            self.left,
            self.caps,
        )?;
        building_room(self.rules, building, self.good, offered, self.caps)
    }

    fn give_building(&mut self, index: usize, offered: u64) -> Result<(), DataError> {
        if offered == 0 {
            return Ok(());
        }
        let building = &mut self.buildings[index];
        let before = building.stock[self.good];
        let received = offered
            - receive_building_with_caps(self.rules, building, self.good, offered, self.caps)?;
        carry_age(
            self.age,
            &mut building.recipe_state.stock_spoilage,
            self.key,
            &mut self.left,
            received,
            before,
        )?;
        self.landed(Landing::Building(index), received);
        Ok(())
    }

    fn give_account(&mut self, index: usize, pop: usize) -> Result<(), DataError> {
        if self.left == 0 {
            return Ok(());
        }
        let building = &mut self.buildings[index];
        let before = building
            .storehouse_accounts
            .as_ref()
            .and_then(|accounts| accounts.pops.get(pop)?.get(self.good))
            .copied()
            .unwrap_or(0);
        let received = self.left
            - receive_storehouse_with_caps(
                self.rules,
                building,
                Some(pop),
                self.good,
                self.left,
                self.caps,
            )?;
        if received > 0 {
            let owner = u32::try_from(pop)
                .map_err(|_| missing_data("spoilage.route".into(), "pop index overflow"))?;
            let ages = building
                .recipe_state
                .account_spoilage
                .entry(owner)
                .or_default();
            carry_age(self.age, ages, self.key, &mut self.left, received, before)?;
            if ages.is_empty() {
                building.recipe_state.account_spoilage.remove(&owner);
            }
        }
        self.landed(
            Landing::Account {
                building: index,
                pop,
            },
            received,
        );
        Ok(())
    }

    fn give_pop(&mut self, index: usize) -> Result<(), DataError> {
        self.give_home(index, self.left)
    }

    fn alms_order(&self) -> Result<Vec<usize>, DataError> {
        alms_order(
            self.rules,
            self.alms,
            self.pops,
            &storehouse_accounts(self.buildings),
        )
    }
}

/// What each store of a place still takes of one good. Reading it changes nothing.
pub trait Rooms {
    /// The rules of the game.
    fn rules(&self) -> &Rules;
    /// The buildings of the place.
    fn buildings(&self) -> &[BuildingState];
    /// The room of a home's own store.
    ///
    /// # Errors
    /// Returns an error for a store that does not fit the rules.
    fn home(&self, pop: usize) -> Result<u64, DataError>;
    /// The room of a building that is not a storehouse.
    ///
    /// # Errors
    /// Returns an error for a building that does not fit the rules.
    fn building(&self, index: usize) -> Result<u64, DataError>;
    /// The room of a storehouse for a home's account, or for its common stock.
    ///
    /// # Errors
    /// Returns an error for a storehouse or account that does not fit the rules.
    fn storehouse(&self, index: usize, account: Option<usize>) -> Result<u64, DataError>;
    /// The homes that take alms, in order, each with what it is `given` beside what it has.
    ///
    /// # Errors
    /// Returns an error when the people or their food overflow.
    fn alms_order(&self, given: &StorehouseAccounts) -> Result<Vec<usize>, DataError>;
}

/// A surplus that is only reckoned (CK-822): it goes the way of a real one, and each store's room is counted down as it is offered.
pub struct Reckoned<'a, R> {
    rooms: &'a R,
    good: usize,
    left: u64,
    homes: BTreeMap<usize, u64>,
    stores: BTreeMap<usize, u64>,
    /// What each home has of this surplus, in its own store and on account. It is no longer hungry if that feeds it.
    given: StorehouseAccounts,
}

impl<'a, R: Rooms> Reckoned<'a, R> {
    /// These units of a good, with no room used yet.
    pub fn new(rooms: &'a R, good: usize, units: u64) -> Self {
        Self {
            rooms,
            good,
            left: units,
            homes: BTreeMap::new(),
            stores: BTreeMap::new(),
            given: StorehouseAccounts {
                pops: Vec::new(),
                communal: Vec::new(),
            },
        }
    }

    fn gave(&mut self, pop: usize, units: u64) {
        let pops = &mut self.given.pops;
        if pops.len() <= pop {
            pops.resize(pop + 1, Vec::new());
        }
        pops[pop].resize(self.good + 1, 0);
        pops[pop][self.good] += units;
    }

    /// Units that a building's store takes before the owners' order begins.
    pub fn taken_by(&mut self, building: usize, units: u64) {
        let units = units.min(self.left);
        *self.stores.entry(building).or_default() += units;
        self.left -= units;
    }

    /// Offer a home up to `offered` of the units left.
    pub(super) fn give_home(&mut self, pop: usize, offered: u64) -> Result<(), DataError> {
        let taken = self.homes.entry(pop).or_default();
        let units = self
            .rooms
            .home(pop)?
            .saturating_sub(*taken)
            .min(offered)
            .min(self.left);
        *taken += units;
        self.left -= units;
        self.gave(pop, units);
        Ok(())
    }

    fn give_store(&mut self, index: usize, account: Option<usize>) -> Result<(), DataError> {
        let taken = self.stores.entry(index).or_default();
        let room = self.rooms.storehouse(index, account)?;
        let units = room.saturating_sub(*taken).min(self.left);
        *taken += units;
        self.left -= units;
        if let Some(pop) = account {
            self.gave(pop, units);
        }
        Ok(())
    }

    /// Send what is left the way of a building's own output past its store: to its owners by their shares, then to the common steps.
    /// An ownerless building's goes as alms and to the common stock. Returns the units that find no room.
    ///
    /// # Errors
    /// Returns an error for invalid owners or a store on the way that cannot be read.
    pub fn past_store(
        mut self,
        source: usize,
        shares: &[Vec<u64>],
        caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        if shares[source].iter().all(|share| *share == 0) {
            for pop in self.rooms.alms_order(&self.given)? {
                self.give_pop(pop)?;
            }
            let buildings = self.rooms.buildings();
            if let Some(index) = buildings
                .iter()
                .position(|building| building.storehouse_accounts.is_some())
                // A storehouse that made the goods has filled its own store already.
                .filter(|&index| index != source)
            {
                self.give_store(index, None)?;
            }
            return Ok(self.left);
        }
        let parts = largest_remainder(self.left, &shares[source])
            .map_err(|problem| missing_data("surplus.owners".into(), problem))?;
        let mut unplaced = 0;
        for (owner, units) in parts.into_iter().enumerate() {
            self.left = units;
            self.give_pop(owner)?;
            place_surplus(
                &mut self,
                &Route {
                    giver: owner,
                    shares,
                    left_out: Some(source),
                    no_alms: &[],
                    accounts: true,
                    reach: Reach::Voucher,
                },
                caps,
            )?;
            unplaced += self.left;
        }
        self.left = unplaced;
        give_away(&mut self, Some(source), None, &[])?;
        Ok(self.left)
    }
}

impl<R: Rooms> Surplus for Reckoned<'_, R> {
    fn rules(&self) -> &Rules {
        self.rooms.rules()
    }

    fn buildings(&self) -> &[BuildingState] {
        self.rooms.buildings()
    }

    fn good(&self) -> usize {
        self.good
    }

    fn left(&self) -> u64 {
        self.left
    }

    fn room(&self, building: usize) -> Result<u64, DataError> {
        let taken = self.stores.get(&building).copied().unwrap_or(0);
        let room = self.rooms.building(building)?.saturating_sub(taken);
        Ok(room.min(self.left))
    }

    fn give_building(&mut self, building: usize, offered: u64) -> Result<(), DataError> {
        if offered > 0 {
            let units = self.room(building)?.min(offered);
            self.taken_by(building, units);
        }
        Ok(())
    }

    fn give_account(&mut self, building: usize, pop: usize) -> Result<(), DataError> {
        if self.left > 0 {
            self.give_store(building, Some(pop))?;
        }
        Ok(())
    }

    fn give_pop(&mut self, pop: usize) -> Result<(), DataError> {
        if self.left > 0 {
            self.give_home(pop, self.left)?;
        }
        Ok(())
    }

    fn alms_order(&self) -> Result<Vec<usize>, DataError> {
        self.rooms.alms_order(&self.given)
    }
}

/// The ownership shares of every building of a place.
pub(super) fn resolve_all_shares(
    pops: &[PopState],
    buildings: &mut [BuildingState],
) -> Result<Vec<Vec<u64>>, DataError> {
    (0..buildings.len())
        .map(|index| resolve_owner_shares_for(pops, buildings, index))
        .collect()
}

/// Place a pop's surplus as far as it goes and return what is lost.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "A surplus goes its way with the day it is given on, the caps of the stores and its giver."
)]
pub fn route_pop_surplus(
    rules: &Rules,
    alms: &AlmsDay,
    caps: &impl ReceiptCaps,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    remaining: u64,
) -> Result<u64, DataError> {
    route_pop_surplus_aged(
        rules,
        alms,
        caps,
        pops,
        buildings,
        giver,
        good,
        remaining,
        &mut spoilage::Ages::default(),
    )
}

/// Sends what a home has too much of on its way, with its age. Returns what nobody takes.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[expect(
    clippy::too_many_arguments,
    reason = "A surplus goes its way with the day it is given on, its age and its giver."
)]
pub fn route_pop_surplus_aged(
    rules: &Rules,
    alms: &AlmsDay,
    caps: &impl ReceiptCaps,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    remaining: u64,
    age: &mut spoilage::Ages,
) -> Result<u64, DataError> {
    route_pop_surplus_excluding(
        rules,
        alms,
        caps,
        pops,
        buildings,
        giver,
        good,
        remaining,
        None,
        &[],
        age,
    )
}

/// As [`route_pop_surplus_aged`], past one building and some homes.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[expect(
    clippy::too_many_arguments,
    reason = "Liquidation carries its excluded debtor and owners through every surplus route."
)]
pub fn route_pop_surplus_excluding(
    rules: &Rules,
    alms: &AlmsDay,
    caps: &impl ReceiptCaps,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    remaining: u64,
    excluded_building: Option<usize>,
    excluded_pops: &[usize],
    age: &mut spoilage::Ages,
) -> Result<u64, DataError> {
    if remaining == 0 {
        return Ok(0);
    }
    let shares = resolve_all_shares(pops, buildings)?;
    let mut goods = LiveSurplus::new(rules, alms, caps, pops, buildings, good, remaining, age)?;
    place_surplus(
        &mut goods,
        &Route {
            giver,
            shares: &shares,
            left_out: excluded_building,
            no_alms: excluded_pops,
            accounts: true,
            reach: Reach::Alms,
        },
        caps,
    )?;
    Ok(goods.left())
}

/// Place what a pop with nobody left still held, past its accounts, and return what is lost.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[expect(
    clippy::too_many_arguments,
    reason = "A surplus goes its way with the day it is given on, its age and its giver."
)]
pub fn route_past_account(
    rules: &Rules,
    alms: &AlmsDay,
    caps: &impl ReceiptCaps,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    giver: usize,
    good: usize,
    remaining: u64,
    age: &mut spoilage::Ages,
) -> Result<u64, DataError> {
    if remaining == 0 {
        return Ok(0);
    }
    let shares = resolve_all_shares(pops, buildings)?;
    let mut goods = LiveSurplus::new(rules, alms, caps, pops, buildings, good, remaining, age)?;
    place_surplus(
        &mut goods,
        &Route {
            giver,
            shares: &shares,
            left_out: None,
            no_alms: &[],
            accounts: false,
            reach: Reach::Alms,
        },
        caps,
    )?;
    Ok(goods.left())
}

/// The storehouses of a place, in building order. A home may have an account in each of them.
pub fn storehouses(buildings: &[BuildingState]) -> impl Iterator<Item = usize> + use<> {
    let found: Vec<_> = (0..buildings.len())
        .filter(|&index| buildings[index].storehouse_accounts.is_some())
        .collect();
    found.into_iter()
}

/// The buildings of a place in the order in which a home draws from them: ordinary ones, then barns, then granaries.
#[must_use]
pub fn needs_draw_order(buildings: &[BuildingState]) -> Vec<usize> {
    let mut order = (0..buildings.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| {
        let building = &buildings[index];
        let tier = match building.kind.as_str() {
            "barn" if building.storage.is_some() => 1,
            "granary" if building.storage.is_some() => 2,
            _ => 0,
        };
        (tier, index)
    });
    order
}

/// Whether a building is a church.
#[must_use]
pub fn is_church(rules: &Rules, building: &BuildingState) -> bool {
    rules
        .buildings
        .iter()
        .any(|kind| kind.id == building.kind && kind.church)
}
