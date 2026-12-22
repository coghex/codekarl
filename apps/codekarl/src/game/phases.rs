//! The named parts of a game hour, for a benchmark that watches what each costs (CK-647).
//!
//! The ordinary game passes no observer: [`within`] then does nothing, and nothing here reads or changes the game.

use std::sync::Arc;

/// A named part of a game hour. One may run inside another; what each costs by itself is the observer's to work out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// The weather's own system, and the temperatures worked at the start of the demography hour.
    Weather,
    /// The named characters' and populations' age crossings at midnight.
    MidnightAgeing,
    /// The named deaths and deliveries of the hour.
    NamedHour,
    /// The named census the economy's systems and the named hour read.
    Census,
    /// The anonymous demography of the hour.
    PlaceHour,
    /// The economy's daily step.
    NoonEconomy,
    /// The characters' passes after the economy's daily step.
    NoonCharacters,
    /// Supper, with its copies of the economy and the characters.
    SupperEconomy,
    /// The named weights after supper.
    SupperCharacters,
    /// The hour's vehicles, jobs and expeditions.
    TradeHour,
    /// The traders' looks, inside the trade hour.
    TraderLooks,
    /// The view built after noon.
    NoonView,
    /// The view built after supper.
    SupperView,
    /// The view built once more at the end of a month's first day.
    MonthView,
    /// The hour's snapshot.
    HourlySnapshot,
}

impl Phase {
    /// Every phase, in the order of the declaration: a phase's place here is `phase as usize`.
    pub(crate) const ALL: [Self; 15] = [
        Self::Weather,
        Self::MidnightAgeing,
        Self::NamedHour,
        Self::Census,
        Self::PlaceHour,
        Self::NoonEconomy,
        Self::NoonCharacters,
        Self::SupperEconomy,
        Self::SupperCharacters,
        Self::TradeHour,
        Self::TraderLooks,
        Self::NoonView,
        Self::SupperView,
        Self::MonthView,
        Self::HourlySnapshot,
    ];

    /// The name a result gives it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Weather => "weather",
            Self::MidnightAgeing => "midnight_ageing",
            Self::NamedHour => "named_hour",
            Self::Census => "census",
            Self::PlaceHour => "place_hour",
            Self::NoonEconomy => "noon_economy",
            Self::NoonCharacters => "noon_characters",
            Self::SupperEconomy => "supper_economy",
            Self::SupperCharacters => "supper_characters",
            Self::TradeHour => "trade_hour",
            Self::TraderLooks => "trader_looks",
            Self::NoonView => "noon_view",
            Self::SupperView => "supper_view",
            Self::MonthView => "month_view",
            Self::HourlySnapshot => "hourly_snapshot",
        }
    }
}

/// Whoever watches the phases. Each `enter` is followed by its own `leave`, and those between them are the phases inside it.
pub(crate) trait PhaseObserver: Send + Sync {
    /// `phase` begins.
    fn enter(&self, phase: Phase);
    /// The phase begun last, and not yet left, ends.
    fn leave(&self);
}

/// The observer, if there is one.
pub(crate) type Phases = Option<Arc<dyn PhaseObserver>>;

/// A phase that lasts until this is dropped, so that a step which fails half-way ends its phase too.
#[must_use = "the phase ends when this is dropped"]
pub(crate) struct Within(Phases);

impl Drop for Within {
    fn drop(&mut self) {
        if let Some(observer) = &self.0 {
            observer.leave();
        }
    }
}

/// Begins `phase` for the observer, if there is one.
pub(crate) fn within(phases: &Phases, phase: Phase) -> Within {
    if let Some(observer) = phases {
        observer.enter(phase);
    }
    Within(phases.clone())
}

/// Tells the phases' observer of the traders' looks, which the economy crate runs inside its trade hour.
pub(crate) struct Looks<'a>(pub(crate) &'a Phases);

impl ck_economy::LookObserver for Looks<'_> {
    fn observe(&mut self, _event: ck_economy::LookEvent) {}

    fn looks_begin(&mut self) {
        if let Some(observer) = self.0 {
            observer.enter(Phase::TraderLooks);
        }
    }

    fn looks_end(&mut self) {
        if let Some(observer) = self.0 {
            observer.leave();
        }
    }
}
