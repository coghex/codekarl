//! What a vehicle a trader lacks can be made of at its place in this hour, and from whom (CK-731).

use super::{
    BTreeMap, CachedPlace, DataError, EconomyState, Looker, PlaceState, Rules, missing_data, price,
    swap, trade,
};

/// One good or kind of animal in a vehicle: how much of it, and how much of that is the trader's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// The good's or the species' index.
    pub(crate) index: usize,
    pub(crate) units: u64,
    pub(crate) own: u64,
}

/// What one vehicle is to be made of. Its order asks for exactly this.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VehicleParts {
    pub(crate) goods: Vec<Part>,
    pub(crate) animals: Vec<Part>,
}

/// What the look reads of a place's supply that is the same for every trader there.
pub(super) struct PlaceSupply {
    /// What the waiting jobs of all its households still lack, by good and by species.
    lacked: (Vec<u64>, Vec<u64>),
    /// The heads each building's herds have for others, by building and species.
    heads: Vec<Vec<u64>>,
}

impl PlaceSupply {
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
    ) -> Result<Self, DataError> {
        let (goods, animals) = trade::lacks(rules, place);
        let total = |rows: Vec<Vec<u64>>, width| {
            rows.iter().fold(vec![0_u64; width], |mut sum, row| {
                for (sum, units) in sum.iter_mut().zip(row) {
                    *sum = sum.saturating_add(*units);
                }
                sum
            })
        };
        Ok(Self {
            lacked: (
                total(goods, rules.goods.len()),
                total(animals, rules.herd_species.len()),
            ),
            heads: heads_for_others(rules, place, locks)?,
        })
    }
}

/// The heads of each herd above the number it normally keeps and above its owners' standing reserve, by building and species, as the
/// market offers them.
pub(super) fn heads_for_others(
    rules: &Rules,
    place: &PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Vec<Vec<u64>>, DataError> {
    let fail = |problem: &'static str| missing_data("trade.look".into(), problem);
    let status = crate::status::herd_plan_with_locks(rules, place, locks, true)
        .ok_or_else(|| fail("invalid status herd plan"))?;
    let supply = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place, rules)
                .ok_or_else(|| fail("invalid estate locks"))?,
        )
    };
    place
        .buildings
        .iter()
        .enumerate()
        .map(|(index, building)| {
            let view = supply
                .as_ref()
                .map_or(building, |view| &view.buildings[index]);
            crate::herd_levels(rules, view)?
                .into_iter()
                .enumerate()
                .map(|(species, (above, _))| {
                    let resource = crate::contracts::Resource::Herd(
                        u32::try_from(species).map_err(|_| fail("herd index overflow"))?,
                    );
                    let unlocked = locks
                        .building_available(
                            index,
                            resource,
                            building.herds.get(species).copied().unwrap_or(0),
                        )
                        .ok_or_else(|| fail("invalid estate herd lock"))?;
                    Ok(above.min(unlocked.saturating_sub(status.reserve[index][species])))
                })
                .collect()
        })
        .collect()
}

/// What a trader can have of a good or a species in this hour: its own, as an order of its would take it, and the others'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Supply {
    pub(super) own: u128,
    pub(super) others: u128,
}

impl Supply {
    /// Takes the units for a part, the trader's own first; nothing if there are too few.
    fn draw(&mut self, index: usize, units: u64) -> Option<Part> {
        let own = self.own.min(u128::from(units));
        let bought = u128::from(units) - own;
        self.others = self.others.checked_sub(bought)?;
        self.own -= own;
        Some(Part {
            index,
            units,
            own: u64::try_from(own).ok()?,
        })
    }
}

/// What a trader can make a vehicle of in this hour, and what it has to pay with.
pub(super) struct Makeable {
    pub(super) goods: Vec<Supply>,
    pub(super) animals: Vec<Supply>,
    /// What the trader could offer, by good.
    pub(super) spare: Vec<u128>,
}

impl Makeable {
    /// The parts of these vehicles, made together from what there is, or nothing if they cannot all be made or the trader cannot pay
    /// for what is not its own. What is named comes first, over all the vehicles; then each category is filled with the one good that
    /// costs least of those there is enough of, equal costs in the goods' order.
    pub(super) fn parts(
        &self,
        rules: &Rules,
        place: &PlaceState,
        kinds: &[usize],
    ) -> Result<Option<Vec<VehicleParts>>, DataError> {
        let (mut goods, mut animals) = (self.goods.clone(), self.animals.clone());
        let mut vehicles = vec![VehicleParts::default(); kinds.len()];
        for (vehicle, kind) in vehicles.iter_mut().zip(kinds) {
            let kind = &rules.vehicles[*kind];
            for input in kind.inputs.iter().filter(|input| input.category.is_none()) {
                let id = input.good.as_deref().ok_or_else(|| {
                    missing_data(format!("vehicles.{}", kind.id), "an input names nothing")
                })?;
                let good = trade::good_index(rules, id)?;
                let Some(part) = goods[good].draw(good, input.amount) else {
                    return Ok(None);
                };
                vehicle.goods.push(part);
            }
            for animal in &kind.animals {
                let species = species_index(rules, &animal.species)?;
                let Some(part) = animals[species].draw(species, animal.count) else {
                    return Ok(None);
                };
                vehicle.animals.push(part);
            }
        }
        for (vehicle, kind) in vehicles.iter_mut().zip(kinds) {
            for input in &rules.vehicles[*kind].inputs {
                let Some(category) = &input.category else {
                    continue;
                };
                let cheapest = rules
                    .goods
                    .iter()
                    .enumerate()
                    .filter_map(|(good, item)| {
                        let units = item.units_for_category(category, input.amount)?;
                        let supply = goods[good];
                        (supply.own.saturating_add(supply.others) >= units)
                            .then(|| (units.saturating_mul(price(place, good)), good, units))
                    })
                    .min();
                let part = cheapest.and_then(|(_, good, units)| {
                    goods[good].draw(good, u64::try_from(units).ok()?)
                });
                let Some(part) = part else {
                    return Ok(None);
                };
                vehicle.goods.push(part);
            }
        }
        Ok(self.pays(rules, place, &vehicles)?.then_some(vehicles))
    }

    /// Whether what the trader has left to offer, once its own parts are set aside, is worth what has to be bought.
    fn pays(
        &self,
        rules: &Rules,
        place: &PlaceState,
        vehicles: &[VehicleParts],
    ) -> Result<bool, DataError> {
        let mut left = self.spare.clone();
        let mut bought = 0_u128;
        let mut set_aside = |good: usize, part: &Part| {
            left[good] = left[good].saturating_sub(u128::from(part.own));
            let units = u128::from(part.units - part.own);
            bought = bought.saturating_add(units.saturating_mul(price(place, good)));
        };
        for vehicle in vehicles {
            for part in &vehicle.goods {
                set_aside(part.index, part);
            }
            for part in &vehicle.animals {
                let id = &rules.herd_species[part.index].animal;
                set_aside(trade::good_index(rules, id)?, part);
            }
        }
        let offered = left.iter().enumerate().fold(0_u128, |sum, (good, units)| {
            sum.saturating_add(units.saturating_mul(price(place, good)))
        });
        Ok(offered >= bought)
    }
}

fn species_index(rules: &Rules, id: &str) -> Result<usize, DataError> {
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == id)
        .ok_or_else(|| missing_data(format!("animals.{id}"), "species is missing"))
}

impl Looker<'_> {
    /// What the trader can make a vehicle of in this hour. Its own part is found by a trial draw of what an order would take, on a copy
    /// of its place.
    pub(super) fn makeable_at(
        &mut self,
        home: usize,
        pop: usize,
        view: &swap::TraderView,
    ) -> Result<Makeable, DataError> {
        let (rules, state): (&Rules, &EconomyState) = (self.rules, self.state);
        let place = &state.places[home];
        let entry: &CachedPlace = self.cache.place_entry(rules, state, home)?;
        let supply = entry.supply(rules, place)?;
        let (goods, animals) = most_needed(rules)?;
        let own = trade::take(
            rules,
            &mut place.clone(),
            &place.prices_milli,
            pop,
            &goods,
            &animals,
            &entry.locks,
            &vec![0; rules.goods.len()],
            &mut crate::spoilage::Ages::default(),
            true,
        )?;
        let mut heads = vec![0_u128; rules.herd_species.len()];
        for (building, row) in supply.heads.iter().enumerate() {
            let (shares, _) = crate::owner_shares_readonly(place, building)?;
            if shares.get(pop).is_some_and(|share| *share > 0) {
                continue;
            }
            for (sum, heads) in heads.iter_mut().zip(row) {
                *sum = sum.saturating_add(u128::from(*heads));
            }
        }
        let without = |offered: u128, lacked: &u64| offered.saturating_sub(u128::from(*lacked));
        Ok(Makeable {
            goods: entry
                .snapshot
                .place_totals()
                .1
                .iter()
                .zip(&view.spare)
                .zip(own.goods.iter().zip(&supply.lacked.0))
                .map(|((offered, spare), (own, lacked))| Supply {
                    own: u128::from(*own),
                    others: without(offered.saturating_sub(*spare), lacked),
                })
                .collect(),
            animals: heads
                .into_iter()
                .zip(own.animals.iter().zip(&supply.lacked.1))
                .map(|(heads, (own, lacked))| Supply {
                    own: u128::from(*own),
                    others: without(heads, lacked),
                })
                .collect(),
            spare: view.spare.clone(),
        })
    }
}

/// The most of each good and species that all kinds of vehicle together could ask for.
fn most_needed(rules: &Rules) -> Result<(Vec<u64>, Vec<u64>), DataError> {
    let mut goods = vec![0_u64; rules.goods.len()];
    let mut animals = BTreeMap::<usize, u64>::new();
    for kind in &rules.vehicles {
        for input in &kind.inputs {
            for (good, most) in rules.goods.iter().zip(&mut goods) {
                let units = match (&input.category, &input.good) {
                    (Some(category), _) => good.units_for_category(category, input.amount),
                    (None, id) => {
                        (id.as_ref() == Some(&good.id)).then_some(u128::from(input.amount))
                    }
                };
                *most = most.saturating_add(
                    units.map_or(0, |units| u64::try_from(units).unwrap_or(u64::MAX)),
                );
            }
        }
        for animal in &kind.animals {
            let most = animals
                .entry(species_index(rules, &animal.species)?)
                .or_default();
            *most = most.saturating_add(animal.count);
        }
    }
    let animals = (0..rules.herd_species.len())
        .map(|species| animals.get(&species).copied().unwrap_or(0))
        .collect();
    Ok((goods, animals))
}
