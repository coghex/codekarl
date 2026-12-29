//! Whether loads fit a leg, for a trader who tries many of them with the same vehicles, people and supplies.

use std::cell::RefCell;

use super::cargo_and_pace::{
    Item, LegLoad, assign_leg, cargo_item, first_fit, leg_load, species_of,
};
use super::{ExpeditionVehicle, Mode};
use crate::Rules;

/// A good as the packer places it. The order of the goods is that of the packer and is the same for every load.
struct Packed {
    good: usize,
    weight_g: u64,
    space_ml: u64,
    supplies: u64,
}

/// What [`assign_leg`] works out anew for each load, though it is the same for all: the carriers with the vehicles that ride whole
/// already aboard, the order in which goods are placed and the people left once each moving vehicle has its fewest crew.
pub(crate) struct LegFit<'a> {
    rules: &'a Rules,
    vehicles: &'a [ExpeditionVehicle],
    people: u64,
    supplies: &'a [u64],
    mode: Mode,
    /// None if not even an empty load can make the leg.
    ready: Option<Ready>,
}

struct Ready {
    /// Free grams and millilitres of each carrier.
    rooms: Vec<(u64, u64)>,
    scratch: RefCell<Vec<(u64, u64)>>,
    packed: Vec<Packed>,
    /// Animals that walk with drovers.
    driven: Vec<usize>,
    /// Animals no trip can load on this leg.
    refused: Vec<usize>,
    spare_people: u64,
}

impl<'a> LegFit<'a> {
    pub(crate) fn new(
        rules: &'a Rules,
        vehicles: &'a [ExpeditionVehicle],
        people: u64,
        supplies: &'a [u64],
        mode: Mode,
    ) -> Self {
        Self {
            rules,
            vehicles,
            people,
            supplies,
            mode,
            ready: Ready::new(rules, vehicles, people, supplies, mode),
        }
    }

    /// Whether [`assign_leg`] would take the load.
    pub(crate) fn fits(&self, cargo: &[u64]) -> bool {
        let fits = self.ready.as_ref().is_some_and(|ready| {
            ready
                .place(cargo, self.rules.expedition.animals_per_drover)
                .is_some()
        });
        debug_assert_eq!(
            fits,
            assign_leg(
                self.rules,
                self.vehicles,
                self.people,
                cargo,
                self.supplies,
                self.mode
            )
            .is_some(),
            "the prepared leg and the packer differ on a load"
        );
        fits
    }
}

impl Ready {
    fn new(
        rules: &Rules,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        supplies: &[u64],
        mode: Mode,
    ) -> Option<Self> {
        let LegLoad {
            kinds,
            moving,
            mut rooms,
            mut items,
            ..
        } = leg_load(rules, vehicles, people, &[], &[], mode)?;
        items.sort_by(Item::placed_before);
        for item in &items {
            first_fit(&mut rooms, item)?;
        }
        let rooms = rooms
            .iter()
            .map(|room| {
                Some((
                    room.weight_g.try_into().ok()?,
                    room.space_ml.try_into().ok()?,
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let (mut goods, mut driven, mut refused) = (Vec::new(), Vec::new(), Vec::new());
        for (good, item) in rules.goods.iter().enumerate() {
            let species = species_of(rules, good);
            let taken = supplies.get(good).copied().unwrap_or(0);
            if species.is_some() {
                if taken != 0 {
                    return None;
                }
                if mode == Mode::Land {
                    driven.push(good);
                    continue;
                }
            }
            match cargo_item(rules, good, item, species, taken) {
                Some(item) => goods.push(item),
                None => refused.push(good),
            }
        }
        goods.sort_by(Item::placed_before);
        let packed = goods
            .iter()
            .map(|item| {
                Some(Packed {
                    good: item.key,
                    weight_g: item.weight_g.try_into().ok()?,
                    space_ml: item.space_ml.try_into().ok()?,
                    supplies: item.units,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let spare_people = if vehicles.is_empty() {
            people
        } else {
            moving.iter().try_fold(people, |left, index| {
                left.checked_sub(kinds[*index].crew_fewest)
            })?
        };
        Some(Self {
            scratch: RefCell::new(Vec::with_capacity(rooms.len())),
            rooms,
            packed,
            driven,
            refused,
            spare_people,
        })
    }

    fn place(&self, cargo: &[u64], animals_per_drover: u64) -> Option<()> {
        let units = |good: usize| cargo.get(good).copied().unwrap_or(0);
        if self.refused.iter().any(|&good| units(good) != 0) {
            return None;
        }
        let animals = self
            .driven
            .iter()
            .try_fold(0_u64, |sum, &good| sum.checked_add(units(good)))?;
        self.spare_people
            .checked_sub(animals.div_ceil(animals_per_drover))?;
        let mut rooms = self.scratch.borrow_mut();
        rooms.clone_from(&self.rooms);
        for item in &self.packed {
            let mut left = units(item.good).checked_add(item.supplies)?;
            for (weight, space) in rooms.iter_mut() {
                if left == 0 {
                    break;
                }
                let by_weight = weight.checked_div(item.weight_g).unwrap_or(u64::MAX);
                let by_space = space.checked_div(item.space_ml).unwrap_or(u64::MAX);
                let fit = by_weight.min(by_space).min(left);
                *weight -= fit * item.weight_g;
                *space -= fit * item.space_ml;
                left -= fit;
            }
            if left != 0 {
                return None;
            }
        }
        Some(())
    }
}
