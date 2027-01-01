//! The room for what is made to order: in the building's own store and in the homes that have ordered it (CK-877).
//!
//! Whoever plans the work first works out what an order can really use of the time, the grain and the stone, and only then takes room for
//! it here. So an order that cannot be worked on takes no room from the next one.

use ck_sim::exact_ratio::ExactRatio;

use super::{DataError, Order, Task, ToOrder, fail};
use crate::{
    BTreeMap, BuildingState, BuildingType, LiveCaps, PlaceState, PopState, RecipeState, Rules,
    daily_recipe::{MorningPlan, Plan},
    fractions::Fraction,
    stock_receipts::{HomeSize, ProjectedStock, pop_store_accepts},
};

/// The store of a home as it will be once what is on its way has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HomeStore {
    people: u64,
    stock: Vec<u64>,
    /// The feed that lies open in it (CK-887).
    open_feed: crate::stored_feed::OpenFeed,
}

impl HomeStore {
    fn of(pop: &PopState) -> Result<Self, DataError> {
        Ok(Self {
            people: pop.workers.checked_add(pop.dependents).ok_or_else(fail)?,
            stock: pop.stock.clone(),
            open_feed: pop.consumption.open_feed.clone(),
        })
    }

    fn takes(&self, rules: &Rules, good: usize, units: u64) -> Result<u64, DataError> {
        let home = HomeSize {
            people: self.people,
            open_ml: self.open_feed.volume_ml(rules)?,
        };
        pop_store_accepts(rules, home, &self.stock, good, units)
    }
}

/// The stores of homes, by pop slot.
pub(crate) type Homes = BTreeMap<u32, HomeStore>;

/// The units that are on their way to homes, by pop slot and good.
pub(crate) type Promised = BTreeMap<(u32, u32), u64>;

/// Notes the stores of the homes that a building works for, with what is `promised` to them by other buildings.
///
/// # Errors
/// Returns an error for an order of an unknown home.
pub(crate) fn note_homes(
    pops: &[PopState],
    promised: &Promised,
    order: &mut ToOrder,
) -> Result<(), DataError> {
    order.homes.clear();
    for slot in order.orders.iter().filter_map(|order| order.recipient) {
        if order.homes.contains_key(&slot) {
            continue;
        }
        let mut home = HomeStore::of(pops.get(slot as usize).ok_or_else(fail)?)?;
        for (&(_, good), units) in promised.range((slot, 0)..=(slot, u32::MAX)) {
            let held = home.stock.get_mut(good as usize).ok_or_else(fail)?;
            *held = held.checked_add(*units).ok_or_else(fail)?;
        }
        order.homes.insert(slot, home);
    }
    Ok(())
}

/// Notes them for every building of a place as they are now.
///
/// # Errors
/// Returns an error for an order of an unknown home.
pub(crate) fn note_rooms(place: &mut PlaceState) -> Result<(), DataError> {
    for building in &mut place.buildings {
        let order = &mut building.recipe_state.to_order;
        note_homes(&place.pops, &Promised::new(), order)?;
    }
    Ok(())
}

/// The room that is left while work to order is planned.
pub(crate) struct Room<'a> {
    rules: &'a Rules,
    building: &'a BuildingState,
    /// What is to come into the building's store, and what lies in it beside the stock that the work may use.
    kept: Vec<u64>,
    homes: Homes,
}

impl<'a> Room<'a> {
    /// The room in a day's work, once what the orders have made today is put away.
    pub(crate) fn today(rules: &'a Rules, building: &'a BuildingState) -> Result<Self, DataError> {
        let order = &building.recipe_state.to_order;
        let mut room = Self {
            rules,
            building,
            kept: vec![0; building.stock.len()],
            homes: order.homes.clone(),
        };
        for item in &order.orders {
            let slots = item.recipient.as_slice();
            let fits = room.takes(item.good, slots, item.made, &building.stock)?;
            room.put(item.good, slots, fits)?;
        }
        Ok(room)
    }

    /// How many of these units find room in the homes of `slots` and then in the building's own store, when of its stock only `left` is still
    /// there.
    fn takes(&self, good: u32, slots: &[u32], units: u64, left: &[u64]) -> Result<u64, DataError> {
        let index = good as usize;
        let mut rest = units;
        for slot in slots {
            if let Some(home) = self.homes.get(slot) {
                rest -= home.takes(self.rules, index, rest)?;
            }
        }
        let stock = left.iter().zip(&self.kept);
        let stock = stock.map(|(left, kept)| left.checked_add(*kept));
        let accounts = self.building.storehouse_accounts.as_ref();
        let store = ProjectedStock {
            stock: stock.collect::<Option<_>>().ok_or_else(fail)?,
            communal: accounts.map(|accounts| accounts.communal.clone()),
        };
        let kept = store.own_make_accepts(self.rules, self.building, index, rest, &LiveCaps)?;
        Ok(units - rest + kept)
    }

    /// Puts units away for which there is room, in the homes first.
    fn put(&mut self, good: u32, slots: &[u32], units: u64) -> Result<(), DataError> {
        let index = good as usize;
        let mut rest = units;
        for slot in slots {
            if let Some(home) = self.homes.get_mut(slot) {
                let taken = home.takes(self.rules, index, rest)?;
                home.stock[index] = home.stock[index].checked_add(taken).ok_or_else(fail)?;
                rest -= taken;
            }
        }
        let kept = self.kept.get_mut(index).ok_or_else(fail)?;
        *kept = kept.checked_add(rest).ok_or_else(fail)?;
        Ok(())
    }

    /// Gives new work to the one who has ordered it, as far as what it finishes finds room when of the building's stock only `left` is still
    /// there. The home takes what it has room for and the store takes the rest. The unit that is begun is finished first, so it goes where the
    /// first of them goes.
    fn share_out(
        &self,
        work: &Ordered,
        new: &ExactRatio,
        left: &[u64],
    ) -> Result<Shares, DataError> {
        // With a unit that is begun it may take one more than there is new work.
        let offered = whole(&new.ceil())?.checked_add(1).ok_or_else(fail)?;
        let mut over = new.clone();
        let mut begun = work.begun.clone();
        let mut home = None;
        let recipient = work.recipient;
        if let Some((slot, store)) = recipient.and_then(|slot| Some((slot, self.homes.get(&slot)?)))
        {
            let units = store.takes(self.rules, work.good as usize, offered)?;
            if units > 0 {
                let part = over.clone().min(ExactRatio::from(units) - &begun);
                over -= &part;
                home = Some((slot, whole(&(part + begun))?));
                begun = ExactRatio::ZERO;
            }
        }
        let units = self.takes(work.good, &[], offered, left)?;
        let mut store = 0;
        if units > 0 && over > ExactRatio::ZERO {
            let part = over.clone().min(ExactRatio::from(units) - &begun);
            over -= &part;
            store = whole(&(part + begun))?;
        }
        Ok(Shares { home, store, over })
    }

    /// Cuts the work that was `chosen` to what finds room, the unit that is begun included, and takes the room of the units that it
    /// finishes. `batches` has the batches of some work, `left` the building's stock once its inputs are opened, and `within` chooses anew
    /// for fewer batches. None if nothing finds room: what cannot be put away is not begun upon.
    ///
    /// Fewer batches may open fewer sacks and free less room, so the units go down until they fit.
    fn fit<T>(
        &mut self,
        work: &Ordered,
        mut chosen: T,
        batches: impl Fn(&T) -> ExactRatio,
        left: impl Fn(&T) -> Result<Vec<u64>, DataError>,
        within: impl Fn(&ExactRatio) -> Result<T, DataError>,
    ) -> Result<Option<T>, DataError> {
        let per_batch = ExactRatio::from_unsigned(work.made.into(), 1000);
        loop {
            let new = batches(&chosen) * &per_batch;
            if new <= ExactRatio::ZERO {
                return Ok(None);
            }
            let shares = self.share_out(work, &new, &left(&chosen)?)?;
            if shares.over <= ExactRatio::ZERO {
                self.take(work.good, &shares)?;
                return Ok(Some(chosen));
            }
            let most = new - shares.over;
            if most <= ExactRatio::ZERO {
                return Ok(None);
            }
            chosen = within(&(most / &per_batch))?;
        }
    }

    /// Takes the room of what was shared out.
    fn take(&mut self, good: u32, shares: &Shares) -> Result<(), DataError> {
        let index = good as usize;
        if let Some((slot, units)) = shares.home {
            let home = self.homes.get_mut(&slot).ok_or_else(fail)?;
            home.stock[index] = home.stock[index].checked_add(units).ok_or_else(fail)?;
        }
        self.put(good, &[], shares.store)
    }
}

/// Where the units go that some work finishes.
struct Shares {
    /// The slot of the home, with what it takes.
    home: Option<(u32, u64)>,
    store: u64,
    /// The work whose goods find no room.
    over: ExactRatio,
}

/// Work to order as the room sees it.
struct Ordered {
    good: u32,
    /// The slot of the home that has ordered it, or none for a sale.
    recipient: Option<u32>,
    /// The part of a unit that is begun for it.
    begun: ExactRatio,
    /// The thousandths of the good in a batch.
    made: u64,
}

fn whole(amount: &ExactRatio) -> Result<u64, DataError> {
    u64::try_from(amount.floor().to_integer()).map_err(|_| fail())
}

/// Cuts a recipe's plan for a task to what finds room, as [`Room::fit`] does. A task that is not done to order stays as it is. `left` has
/// the building's stock once the plan's inputs are opened with those of the plans before it, and `within` plans for fewer days of work.
#[expect(
    clippy::too_many_arguments,
    reason = "Two planners share it, each with its own reservations."
)]
pub(crate) fn fit_task<'a, T>(
    rules: &'a Rules,
    building: &'a BuildingState,
    room: &mut Option<Room<'a>>,
    task: &Task,
    work_milli: u64,
    chosen: (T, Plan),
    left: impl Fn(&Plan) -> Result<Vec<u64>, DataError>,
    within: impl Fn(&Fraction) -> Result<(T, Plan), DataError>,
) -> Result<Option<(T, Plan)>, DataError> {
    let Some(ordered) = &task.order else {
        return Ok(Some(chosen));
    };
    if room.is_none() {
        *room = Some(Room::today(rules, building)?);
    }
    let room = room.as_mut().ok_or_else(fail)?;
    let order = building.recipe_state.to_order.orders.get(ordered.index);
    let order = order.ok_or_else(fail)?;
    let work = Ordered {
        good: order.good,
        recipient: order.recipient,
        begun: ordered.begun.clone(),
        made: ordered.made,
    };
    let days = ExactRatio::from_unsigned(work_milli.into(), 1000);
    room.fit(
        &work,
        chosen,
        |(_, plan)| plan.batches.to_exact_ratio(),
        |(_, plan)| left(plan),
        |batches| {
            let days = Fraction::from_nonnegative_rational(&(batches * &days));
            within(&days.ok_or_else(fail)?)
        },
    )
}

/// What a look at the room of a whole plan finds.
enum Look {
    /// All of it fits. These are the homes once its goods are put away.
    Fits(Homes),
    /// The work at this place in the plan has room for so many batches only, or for none.
    Cut(usize, ExactRatio),
}

/// Looks for the first work in a plan of nothing but orders that finds no room. `building` still has the inputs that the plan has reserved.
fn look(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    plan: &MorningPlan,
) -> Result<Look, DataError> {
    let mut room = Room::today(rules, building)?;
    let left = without(&building.stock, &plan.reservation.stock)?;
    let mut state: RecipeState = building.recipe_state.clone();
    for (at, item) in plan.recipes.iter().enumerate() {
        let Some(index) = item.order else { continue };
        let order: Order = state.to_order.orders.get(index).ok_or_else(fail)?.clone();
        let begun = state.to_order.begun(order.good, order.recipient)?;
        let id = &rules.goods.get(order.good as usize).ok_or_else(fail)?.id;
        let recipe = &definition.methods[item.method].recipes[item.recipe];
        let made = recipe.outputs_milli.get(id).copied().ok_or_else(fail)?;
        let work = Ordered {
            good: order.good,
            recipient: order.recipient,
            begun,
            made,
        };
        let per_batch = ExactRatio::from_unsigned(made.into(), 1000);
        let new = item.plan.batches.to_exact_ratio() * &per_batch;
        let shares = room.share_out(&work, &new, &left)?;
        if shares.over > ExactRatio::ZERO {
            return Ok(Look::Cut(at, (new - shares.over) / &per_batch));
        }
        room.take(order.good, &shares)?;
        let output = item.plan.output_milli(&item.inputs, recipe);
        super::book(rules, &mut state, index, &output.ok_or_else(fail)?)?;
    }
    Ok(Look::Fits(room.homes))
}

/// Takes from a plan of nothing but orders the work whose goods no longer find room, before any of its inputs are used. It only takes away:
/// nothing is planned anew, and the time and the inputs of the rest stay as they were. Work that is gone may leave a sack closed and so its
/// place in the store taken, so the plan is looked at again until all that is left of it fits. Returns what it will bring to the homes.
///
/// # Errors
/// Returns an error for a plan that does not fit the building, or for overflow.
pub(crate) fn keep_what_fits(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    orders: &mut MorningPlan,
) -> Result<Promised, DataError> {
    loop {
        match look(rules, definition, building, orders)? {
            Look::Fits(homes) => return brings(&building.recipe_state.to_order.homes, &homes),
            Look::Cut(at, batches) => {
                let batches = Fraction::from_nonnegative_rational(&batches).ok_or_else(fail)?;
                orders.cut(rules, building, at, &batches)?;
            }
        }
    }
}

/// What has come to the homes between two looks at them.
fn brings(before: &Homes, after: &Homes) -> Result<Promised, DataError> {
    let mut more = Promised::new();
    for (&slot, home) in after {
        let held = &before.get(&slot).ok_or_else(fail)?.stock;
        for ((good, now), before) in (0..).zip(&home.stock).zip(held) {
            let units = now.checked_sub(*before).ok_or_else(fail)?;
            if units > 0 {
                more.insert((slot, good), units);
            }
        }
    }
    Ok(more)
}

/// Counts what a plan that has just been made will bring to the homes, for the buildings that plan after this one.
///
/// # Errors
/// Returns an error for a plan that does not fit the building, or for overflow.
pub(crate) fn promise(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    plan: &MorningPlan,
    promised: &mut Promised,
) -> Result<(), DataError> {
    let orders = plan.orders(rules, building)?;
    let Look::Fits(homes) = look(rules, definition, building, &orders)? else {
        return Err(fail());
    };
    for (key, units) in brings(&building.recipe_state.to_order.homes, &homes)? {
        let sum = promised.entry(key).or_default();
        *sum = sum.checked_add(units).ok_or_else(fail)?;
    }
    Ok(())
}

/// The stock that is left once these units are opened.
pub(crate) fn without(stock: &[u64], opened: &[u64]) -> Result<Vec<u64>, DataError> {
    let left = stock.iter().zip(opened);
    let left = left.map(|(held, units)| held.checked_sub(*units));
    left.collect::<Option<_>>().ok_or_else(fail)
}

/// Holds room in the building's store, until the goods come in, for what the morning has planned to make to order. The store still has the
/// sacks that this work will open.
///
/// # Errors
/// Returns an error for a plan that does not fit the building, or for overflow.
pub(crate) fn hold_planned(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    plan: &MorningPlan,
) -> Result<(), DataError> {
    if building.recipe_state.to_order.orders.is_empty() {
        return Ok(());
    }
    let orders = plan.orders(rules, building)?;
    let mut after = building.recipe_state.clone();
    orders.book_orders(rules, definition, &mut after)?;
    let left = without(&building.stock, &orders.reservation.stock)?;
    hold(rules, building, &after.to_order.finished, &left)
}

/// Gives back the room that the morning has held for the goods of the work to order.
pub(crate) fn release(rules: &Rules, definition: &BuildingType, building: &mut BuildingState) {
    let methods = definition.methods.iter();
    let to_order = methods.filter(|method| method.made_to_order.is_some());
    for id in to_order
        .flat_map(|method| &method.recipes)
        .flat_map(|it| it.outputs_milli.keys())
    {
        let good = rules
            .good_index_by_id(id)
            .and_then(|good| u32::try_from(good).ok());
        if let Some(good) = good {
            building.recipe_state.held_room.remove(&good);
        }
    }
}

/// Holds the room that the building's store has for these units by good when of its stock only `left` is still there.
pub(super) fn hold(
    rules: &Rules,
    building: &mut BuildingState,
    units: &BTreeMap<u32, u64>,
    left: &[u64],
) -> Result<(), DataError> {
    for (&good, &units) in units {
        let accounts = building.storehouse_accounts.as_ref();
        let store = ProjectedStock {
            stock: left.to_vec(),
            communal: accounts.map(|accounts| accounts.communal.clone()),
        };
        let kept = store.own_make_accepts(rules, building, good as usize, units, &LiveCaps)?;
        if kept > 0 {
            building.recipe_state.held_room.insert(good, kept);
        }
    }
    Ok(())
}
