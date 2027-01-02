//! Per-place market pools, participants, bids, sales, and `PlaceDay` state.

use super::{
    BuildingParts, DataError, HerdWants, PlaceEstateLocks, PlaceState, Rules, TasteSnapshot, Visit,
    missing_data, mul_div_floor,
};

/// A place's remaining market pool for the day, in millilitres and grams (CK-473 rules 1–3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacePool {
    /// The volume that is left.
    pub volume_ml: u128,
    /// The weight that is left.
    pub weight_g: u128,
}

impl PlacePool {
    /// Computes a place's opening pool from its buildings' units and per-unit allowances.
    pub fn for_place(rules: &Rules, place: &PlaceState) -> Self {
        let mut volume_ml = 0_u128;
        let mut weight_g = 0_u128;
        for building in &place.buildings {
            if building.units == 0 {
                continue;
            }
            if let Some(def) = rules.buildings.iter().find(|d| d.id == building.kind) {
                let units = u128::from(building.units);
                volume_ml = volume_ml.saturating_add(
                    units.saturating_mul(u128::from(def.market_capacity_ml_per_unit)),
                );
                weight_g = weight_g.saturating_add(
                    units.saturating_mul(u128::from(def.market_capacity_g_per_unit)),
                );
            }
        }
        Self {
            volume_ml,
            weight_g,
        }
    }

    pub(super) fn fits(&self, volume_ml: u128, weight_g: u128) -> bool {
        volume_ml <= self.volume_ml && weight_g <= self.weight_g
    }

    pub(super) fn spend(&mut self, volume_ml: u128, weight_g: u128) {
        self.volume_ml -= volume_ml;
        self.weight_g -= weight_g;
    }
}

/// Asking price in thousandths (CK-473 rule 8):
/// `D * (1000 - 500 * min(1, S / T)) / 1000`, and `D * 500 / 1000` when `T == 0`.
#[must_use]
pub fn asking_price(day_price: u128, target: u128, spare: u128) -> u128 {
    if target == 0 || spare >= target {
        day_price / 2
    } else if let Some(den) = target.checked_mul(2) {
        mul_div_floor(day_price, den - spare, den).unwrap_or(day_price / 2)
    } else {
        mul_div_floor(day_price, target - spare / 2, target).unwrap_or(day_price / 2)
    }
}

/// Willing price in thousandths (CK-473 rule 9):
/// `D * (1000 + 500 * W / max(T, W)) / 1000` when `W > 0`, and `0` when `W == 0`.
#[must_use]
pub fn willing_price(day_price: u128, target: u128, want: u128) -> u128 {
    if want == 0 {
        return 0;
    }
    let m = target.max(want);
    if let Some((num, den)) = m
        .checked_mul(2)
        .and_then(|two_m| two_m.checked_add(want).map(|num| (num, two_m)))
    {
        mul_div_floor(day_price, num, den).unwrap_or(day_price)
    } else {
        mul_div_floor(day_price, m + want / 2, m).unwrap_or(day_price)
    }
}

/// One settled trade recorded by a group's market, in deterministic group/settlement order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketFill {
    pub(crate) group_first_place: usize,
    pub(crate) round: usize,
    pub(crate) sale_id: usize,
    pub(crate) seller_place: usize,
    /// Who sold.
    pub seller: ParticipantKind,
    /// The place of the buyer.
    pub buyer_place: usize,
    /// Who bought.
    pub buyer: ParticipantKind,
    /// The good sold.
    pub good: usize,
    /// What one unit fetched, in thousandths of the good's price at full condition (CK-881).
    pub(crate) pm: u16,
    /// The units sold.
    pub quantity: u64,
    pub(crate) price_milli: u128,
    /// What the whole deal is worth: the price of its units, or what was paid where only the bid makes the payment fair (CK-720).
    pub(crate) value_milli: u128,
    pub(crate) payment: Vec<(usize, u64)>,
}

/// Identifies a participant inside a place for trace and market logic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticipantKind {
    /// A pop of the place, by its index.
    Pop(usize),
    /// An expedition that visits the place.
    Caravan {
        /// Its index among the visits of the day.
        visit_index: usize,
        /// The number of the expedition.
        expedition_number: u64,
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Participant {
    pub(super) local_place: usize,
    pub(super) kind: ParticipantKind,
    pub(super) status_pm: u16,
    pub(super) turn_idx: usize,
}

impl Participant {
    pub(super) fn is_caravan(self) -> bool {
        matches!(self.kind, ParticipantKind::Caravan { .. })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Bid {
    pub(super) buyer: usize,
    pub(super) quote: u128,
    pub(super) want: u128,
    /// The order it is for, in the repair step.
    pub(super) repair: Option<usize>,
    /// Whether it is for the seller's surplus alone, since no deal with fuel from under the seller's year can be made any more.
    pub(super) surplus_only: bool,
}

impl Bid {
    /// A bid in the ordinary market.
    pub(super) const fn new(buyer: usize, quote: u128, want: u128) -> Self {
        Self {
            buyer,
            quote,
            want,
            repair: None,
            surplus_only: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Sale {
    pub(super) id: usize,
    pub(super) seller: usize,
    pub(super) local_place: usize,
    pub(super) good: usize,
    /// What one unit fetches, in thousandths of the good's price (CK-881).
    pub(super) pm: u16,
    /// The animals on offer that are not sold yet, in the order in which they leave. Empty for another good.
    pub(super) animals: Vec<crate::animal_lots::AnimalLot>,
    pub(super) ask: u128,
    pub(super) amount: u128,
    pub(super) bids: Vec<Bid>,
}

impl Sale {
    pub(super) const fn ware(&self) -> super::fair_payment::Ware {
        super::fair_payment::Ware {
            good: self.good,
            pm: self.pm,
        }
    }
}

/// Per-place live state inside one market group.
pub(crate) struct PlaceDay {
    pub(super) estate_locks: PlaceEstateLocks,
    pub(crate) book: crate::swap::Book,
    pub(super) parts: BuildingParts,
    pub(super) herds: HerdWants,
    pub(super) status_rows: Vec<crate::StatusOrder>,
    pub(super) status_room: Vec<[bool; 2]>,
    pub(super) status_unmet: Vec<[bool; 2]>,
    pub(super) visitors: Vec<Visit>,
    pub(super) pool: PlacePool,
    pub(super) collected_orders: Option<(crate::DailyMarketOrders, Vec<crate::PopMarketOrders>)>,
}

impl PlaceDay {
    pub(super) fn record_status_read(&self, rules: &Rules, place: &mut PlaceState) {
        if place.last_market_orders.is_none()
            && !place
                .pops
                .iter()
                .any(|pop| pop.consumption.status.is_some())
        {
            return;
        }
        let cache = place
            .last_market_orders
            .get_or_insert_with(|| crate::DailyMarketOrders {
                buy_units: vec![0; rules.goods.len()],
                sell_units: vec![0; rules.goods.len()],
                status_rows: Vec::new(),
                status_room: Vec::new(),
                status_unmet: Vec::new(),
            });
        cache.status_rows.clone_from(&self.status_rows);
        cache.status_room.clone_from(&self.status_room);
        cache.status_unmet.clone_from(&self.status_unmet);
    }

    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) fn new_with(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: Vec<Visit>,
    ) -> Result<Self, DataError> {
        Self::new_with_locks(
            rules,
            place,
            opening,
            visitors,
            None,
            PlaceEstateLocks::default(),
            None,
        )
    }

    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) fn new_with_locks(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: Vec<Visit>,
        taste: Option<&TasteSnapshot<'_>>,
        estate_locks: PlaceEstateLocks,
        parts: Option<BuildingParts>,
    ) -> Result<Self, DataError> {
        Self::new_with_locks_and_orders(
            rules,
            place,
            opening,
            visitors,
            taste,
            estate_locks,
            parts,
            false,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Builds one place's noon market snapshot with optional daily order collection."
    )]
    pub(crate) fn new_with_locks_and_orders(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: Vec<Visit>,
        taste: Option<&TasteSnapshot<'_>>,
        estate_locks: PlaceEstateLocks,
        parts: Option<BuildingParts>,
        collect_orders: bool,
    ) -> Result<Self, DataError> {
        if place.prices_milli.len() != rules.goods.len() || opening.len() != rules.goods.len() {
            return Err(missing_data(
                format!("places.{}.prices", place.id),
                "saved price dimensions do not match goods",
            ));
        }
        for job in &place.trade.jobs {
            if job.pop as usize >= place.pops.len() {
                return Err(missing_data(
                    format!("places.{}.trade.jobs", place.id),
                    "trade job names a pop outside the place",
                ));
            }
        }
        let pool = PlacePool::for_place(rules, place);
        let view = if estate_locks.is_empty() {
            None
        } else {
            Some(
                estate_locks
                    .supply_view(place, rules)
                    .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?,
            )
        };
        let supply = view.as_ref().unwrap_or(place);
        let (book, parts, collected_orders) =
            crate::swap::Book::new_with_views_and_parts_and_orders(
                rules,
                place,
                supply,
                opening,
                &visitors,
                taste,
                Some(&estate_locks),
                parts,
                collect_orders,
            )?;
        let (status_rows, status_room, status_unmet) = crate::status::funded_status_rows(
            rules,
            place,
            &estate_locks,
            book.funded.as_deref().unwrap_or(&[]),
        )?;
        let herds = crate::herd_wants_with_status(rules, place, &estate_locks)?;
        Ok(Self {
            estate_locks,
            book,
            parts,
            herds,
            status_rows,
            status_room,
            status_unmet,
            visitors,
            pool,
            collected_orders,
        })
    }
}
