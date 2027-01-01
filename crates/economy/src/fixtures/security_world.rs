//! The contracts, people and world that the security tests share with those that run whole days.

use std::collections::BTreeMap;

use ck_sim::{Date, GameTime};

use crate::{
    EconomyState, PopState, Rules,
    contracts::{
        Contract, ContractBook, ContractKind, Credit, ForcedEnd, MatchTiming, Period, Protection,
        Schedule,
    },
    population::{Population, Sex, Stage},
    status,
};

pub fn date(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

pub fn clientship_kind(
    id: &str,
    amount_pm: u16,
    range_m: Option<u64>,
    limit: Option<u32>,
) -> ContractKind {
    let mut active_limits = BTreeMap::new();
    if let Some(cap) = limit {
        active_limits.insert("client".to_owned(), cap);
    }
    ContractKind {
        id: id.to_owned(),
        icon: None,
        culture: None,
        sides: ["lord".to_owned(), "client".to_owned()],
        offering_side: 0,
        timing: MatchTiming::Monthly,
        seeking_rule: "never".to_owned(),
        term_rule: "clientship".to_owned(),
        offering_rule: "lord".to_owned(),
        seeker_rule: "client".to_owned(),
        range_m,
        active_limits,
        active_limit_groups: BTreeMap::new(),
        new_limits: BTreeMap::new(),
        minimum_credit_pm: 0,
        breakable_sides: [false, false],
        forced_end: [ForcedEnd::Forfeit, ForcedEnd::CloseOut],
        tradable_sides: [false, false],
        period_days: None,
        duration_periods: None,
        allow_open_ended: true,
        rate_pm: 0,
        effects: Vec::new(),
        protection: Some(Protection {
            protected_side: "client".to_owned(),
            amount_pm,
        }),
        fief_species: None,
        fief_heads_per_person_pm: None,
        fief_returned: None,
        render_shares: Vec::new(),
    }
}

pub fn make_contract(number: u64, kind: &str, lord: u64, client: u64, start: Date) -> Contract {
    let hours = GameTime::from_date(start).unwrap().hours();
    Contract {
        kind: kind.to_owned(),
        parties: [lord, client],
        start: hours,
        number,
        schedule: Schedule::new(start, Period::Monthly, None).unwrap(),
        directions: Vec::new(),
    }
}

pub fn set_pop_people(pop: &mut PopState, workers: u64, dependents: u64) {
    pop.workers = workers;
    pop.dependents = dependents;
    pop.cells = Population::opening(workers, dependents, pop.kind == "clergy");
    let mut disease_cells = std::array::from_fn(|_| crate::disease::DiseaseCell::default());
    let memberships = std::array::from_fn(|cell| {
        let sex = if cell % 2 == 0 { Sex::Man } else { Sex::Woman };
        let stage = match cell / 2 {
            0 => Stage::Infant,
            1 => Stage::Child,
            2 => Stage::Adult,
            3 => Stage::Disabled,
            _ => Stage::Elder,
        };
        let count = pop.cells.cell_count(sex, stage);
        pop.disease_state.plague[cell] = crate::disease::PlagueCell::new(count, 0, 0, 0);
        disease_cells[cell] = crate::disease::DiseaseCell::new(count, 0, 0);
        crate::population::Memberships::new(count, vec![vec![count, 0, 0, 0]]).unwrap()
    });
    pop.disease_state.diseases.insert(
        "smallpox".to_owned(),
        crate::disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    pop.condition_states = Some(
        crate::conditions::ConditionStates::new(vec!["pku_mark".to_owned()], memberships).unwrap(),
    );
}

pub fn status_sample(status_pm: u16, wanted_pm: u16) -> status::Snapshot {
    status::Snapshot {
        status_pm,
        wanted_pm,
        culture: "connachta".to_owned(),
        components: Vec::new(),
        targets: [None, None],
    }
}

pub fn basic_world(rules: &Rules, pops: usize) -> EconomyState {
    let mut place = crate::fixtures::place(rules, pops);
    for (i, pop) in place.pops.iter_mut().enumerate() {
        pop.id = ck_sim::pop_id((i + 1) as u64);
        "connachta".clone_into(&mut pop.culture);
        set_pop_people(pop, 120, 80);
    }
    let mut contracts = ContractBook::default();
    for pop in &place.pops {
        contracts.credit.insert(pop.id, Credit::new(500).unwrap());
    }
    EconomyState {
        places: vec![place],
        next_pop_serial: (pops + 1) as u64,
        contracts,
        ..EconomyState::default()
    }
}
