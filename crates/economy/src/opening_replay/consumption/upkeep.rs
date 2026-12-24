//! Daily accrual of non-container annual upkeep purposes (design §7.1 item 5).

use super::super::{Holding, add, calendar};
use super::{draw::DayDraw, error};
use crate::{
    BuildingState, DataError, Rules,
    supply::{Input, Purpose, reserve::upkeep_purposes},
};
use ck_sim::exact_ratio::ExactRatio as Q;

#[derive(Default)]
pub(in crate::opening_replay) struct Upkeep {
    year: Option<u16>,
    plans: Vec<Vec<Plan>>,
    pub(in crate::opening_replay) carry: Vec<Vec<Q>>,
}

impl Upkeep {
    fn prepare(&mut self, draw: &DayDraw<'_>, year: u16) -> Result<(), DataError> {
        if self.year == Some(year) {
            return Ok(());
        }
        let days = calendar::year_days(year);
        let plans = draw
            .place
            .buildings
            .iter()
            .map(|building| {
                if building.abandoned
                    || (building.level_records.is_empty()
                        && !(building.levels > 0
                            && matches!(building.kind.as_str(), "storehouse" | "barn" | "granary")))
                {
                    return Ok(Vec::new());
                }
                upkeep_purposes(draw.rules, building, year.max(1), &draw.prices)?
                    .iter()
                    .map(|purpose| Plan::new(draw.rules, purpose, days))
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        if self.year.is_none() {
            self.carry = plans.iter().map(|row| vec![Q::ZERO; row.len()]).collect();
        } else if plans.len() != self.carry.len()
            || plans
                .iter()
                .zip(&self.carry)
                .any(|(plans, balances)| plans.len() != balances.len())
        {
            return Err(error("historical upkeep purposes changed during replay"));
        }
        self.plans = plans;
        self.year = Some(year);
        Ok(())
    }

    pub(in crate::opening_replay) fn day(
        &mut self,
        draw: &mut DayDraw<'_>,
        year: u16,
    ) -> Result<(), DataError> {
        self.prepare(draw, year)?;
        for (b, (plans, balances)) in self.plans.iter().zip(&mut self.carry).enumerate() {
            for (plan, balance) in plans.iter().zip(balances) {
                plan.day(draw, b, balance)?;
            }
            let building = &mut draw.place.buildings[b];
            if let Some(accounts) = &building.storehouse_accounts {
                building.stock = crate::storehouse_physical_stock_checked(draw.rules, accounts)?;
            }
        }
        Ok(())
    }
}

pub(in crate::opening_replay) struct Plan {
    daily: Q,
    members: Vec<(usize, Q)>,
    fallback: Option<Q>,
}

fn contribution(rules: &Rules, input: &Input, g: usize) -> Q {
    let good = &rules.goods[g];
    match input {
        Input::Good(index) => Q::from(u64::from(*index == g)),
        Input::Class { id, quality } => Q::from_unsigned(
            good.category_supplied(id, 1)
                * u128::from(quality.get(&good.id).copied().unwrap_or(1000)),
            1_000_000,
        ),
        Input::BuildingClass(class) => Q::from_unsigned(
            crate::building_condition::building_class_supply(rules, good, class),
            1000,
        ),
    }
}

impl Plan {
    pub(in crate::opening_replay) fn new(
        rules: &Rules,
        purpose: &Purpose,
        days: u64,
    ) -> Result<Self, DataError> {
        if days == 0 || purpose.target.is_negative() {
            return Err(error("invalid historical upkeep target"));
        }
        let mut members = (0..rules.goods.len())
            .filter_map(|g| {
                let supplied = contribution(rules, &purpose.input, g);
                (!supplied.is_zero()).then_some((g, supplied))
            })
            .collect::<Vec<_>>();
        members.sort_by(|(a, sa), (b, sb)| {
            (Q::from(rules.goods[*a].base_price) * sb)
                .cmp(&(Q::from(rules.goods[*b].base_price) * sa))
                .then_with(|| a.cmp(b))
        });
        let fallback = members.iter().map(|(_, supply)| supply).max().cloned();
        Ok(Self {
            daily: &purpose.target / Q::from(days),
            members,
            fallback,
        })
    }

    pub(in crate::opening_replay) fn day(
        &self,
        draw: &mut DayDraw<'_>,
        b: usize,
        balance: &mut Q,
    ) -> Result<(), DataError> {
        let source = if draw.place.buildings[b].storehouse_accounts.is_some() {
            Holding::Communal(b)
        } else {
            Holding::Building(b)
        };
        *balance += &self.daily;
        for (g, supply) in &self.members {
            while *balance >= *supply && held(&draw.place.buildings[b], *g) > 0 {
                let kept = draw.make.kept[b][*g];
                draw.withdraw(source, *g, 1)?;
                draw.make.used(b, *g, kept)?;
                add(&mut draw.ledger.upkeep_opened[*g], 1)?;
                *balance -= supply;
            }
        }
        if !self
            .members
            .iter()
            .any(|(g, _)| held(&draw.place.buildings[b], *g) > 0)
            && let Some(fallback) = &self.fallback
        {
            *balance -= (&*balance / fallback).floor() * fallback;
        }
        Ok(())
    }
}

fn held(building: &BuildingState, g: usize) -> u64 {
    building
        .storehouse_accounts
        .as_ref()
        .map_or(building.stock[g], |accounts| accounts.communal[g])
}
