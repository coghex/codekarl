//! Scenario weather backdrop, daily/hourly temperature and wind data, and weather-list validation.

use std::{collections::BTreeMap, path::Path, sync::Arc};

use ck_sim::Date;

use crate::game::view;

pub(crate) struct WeatherData {
    pub(super) backdrop: Option<ck_map::Backdrop>,
    pub(super) steering_cache: Arc<std::sync::OnceLock<Vec<i64>>>,
    pub(super) rules: ck_sim::weather::WeatherRules,
    pub(super) places: Vec<(String, ck_sim::weather::WeatherPlace, [i64; 12])>,
    pub(super) winds: Vec<Option<[(i64, i64, i64); 12]>>,
    pub(super) cells: Vec<Option<(u32, u32)>>,
}

impl WeatherData {
    pub(crate) fn latitudes(&self) -> BTreeMap<String, i32> {
        self.places
            .iter()
            .map(|(id, place, _)| {
                (
                    id.clone(),
                    i32::try_from(place.latitude_e4).expect("scenario latitude fits i32"),
                )
            })
            .collect()
    }

    pub(crate) fn normal_fuel_climate(
        &self,
        start: Date,
        base: i64,
    ) -> Result<BTreeMap<String, ck_economy::StartFuelClimate>, String> {
        let year = i64::from(start.year);
        let epoch = ck_sim::weather::julian_day(1, 1, 1);
        let last_day = ck_sim::weather::julian_day(year, 12, 31) - epoch;
        let mut result = BTreeMap::new();
        for (id, place, _) in &self.places {
            let mut months = [0_u64; 12];
            let mut month_days = [0_u8; 12];
            let mut month_now = 0_u64;
            let mut year_days = 0_u64;
            for month in 1..=12_u8 {
                let days = ck_sim::days_in_month(start.year, month).map_err(|e| e.to_string())?;
                month_days[usize::from(month - 1)] = days;
                year_days += u64::from(days);
                for day in 1..=days {
                    let offset =
                        ck_sim::weather::julian_day(year, i64::from(month), i64::from(day)) - epoch;
                    let prior = if month == 1 && day == 1 {
                        last_day
                    } else {
                        offset - 1
                    };
                    let mut daily = 0_u64;
                    for (date, hours) in [(prior, 12..24), (offset, 0..12)] {
                        for hour in hours {
                            let temp = place.hour(&self.rules, date, hour)?;
                            let difference =
                                u64::try_from((i128::from(base) - i128::from(temp)).max(0))
                                    .map_err(|_| "fuel degree-hours overflow")?;
                            daily = daily
                                .checked_add(difference)
                                .ok_or("fuel degree-hours overflow")?;
                        }
                    }
                    let slot = usize::from(month - 1);
                    months[slot] = months[slot]
                        .checked_add(daily)
                        .ok_or("fuel degree-hours overflow")?;
                    if month == start.month && day < start.day {
                        month_now = month_now
                            .checked_add(daily)
                            .ok_or("fuel degree-hours overflow")?;
                    }
                }
            }
            months.rotate_left(usize::from(start.month - 1));
            month_days.rotate_left(usize::from(start.month - 1));
            result.insert(
                id.clone(),
                ck_economy::StartFuelClimate {
                    months,
                    month_days,
                    month_now,
                    days_now: start.day - 1,
                    year_days,
                },
            );
        }
        Ok(result)
    }

    pub(crate) fn load(root: &Path, scenario: &ck_map::Scenario) -> Result<Self, String> {
        use ck_sim::weather::{WeatherPlace, WeatherRules};
        let path = root.join("game/weather.toml");
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let rules = WeatherRules::parse(&text)?;
        let backdrop_path = root.join("map/backdrop");
        let backdrop = if backdrop_path.exists() {
            Some(ck_map::load_backdrop(&backdrop_path).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let field = backdrop
            .as_ref()
            .map(|b| crate::game::wind::WindField::new(b, &rules))
            .transpose()?;
        let mut winds = Vec::new();
        let mut cells = Vec::new();
        let data = &scenario.map.data;
        let crop = data.crop;
        let mut places = Vec::new();
        for location in &scenario.locations {
            let x = usize::try_from(location.cell.x - crop.origin.x).map_err(|e| e.to_string())?;
            let y = usize::try_from(location.cell.y - crop.origin.y).map_err(|e| e.to_string())?;
            let index = y * crop.width as usize + x;
            let place = WeatherPlace {
                latitude_e4: i64::from(location.latitude_e4),
                longitude_e4: i64::from(location.longitude_e4),
                mean: i64::from(data.climate_temperature_tenths[index]),
                half_range: i64::from(data.climate_half_range[index]),
                nearness: i64::from(data.climate_sea_nearness[index]),
                phase: i64::from(data.climate_phase),
            };
            let expected = place.expected_year(&rules, i64::from(scenario.start.year))?;
            let monthly = field.as_ref().and_then(|field| {
                let i = u32::try_from(location.cell.x).ok()?;
                let j = u32::try_from(location.cell.y).ok()?;
                let mut values = [(0, 0, 0); 12];
                for (month, value) in values.iter_mut().enumerate() {
                    *value = field.monthly(i, j, month)?;
                }
                Some(values)
            });
            winds.push(monthly);
            cells.push(
                u32::try_from(location.cell.x)
                    .ok()
                    .zip(u32::try_from(location.cell.y).ok()),
            );
            places.push((location.id.clone(), place, expected));
        }
        let steering_cache = field
            .as_ref()
            .map(|f| f.steering_cache.clone())
            .unwrap_or_default();
        Ok(Self {
            backdrop,
            steering_cache,
            rules,
            places,
            winds,
            cells,
        })
    }

    pub(super) fn validate_lows(&self, lows: &crate::game::lows::Lows) -> Result<(), String> {
        match &self.backdrop {
            Some(backdrop) => {
                crate::game::wind::WindField::new(backdrop, &self.rules)?.validate_list(lows)
            }
            None if lows.next >= 1 && lows.is_empty() => Ok(()),
            None => Err("weather list: no backdrop or invalid next number".into()),
        }
    }

    pub(super) fn step_lows(&self, lows: &mut crate::game::lows::Lows, date: Date) {
        if lows.is_empty() {
            return;
        }
        if let Some(backdrop) = &self.backdrop {
            let offset = ck_sim::weather::julian_day(
                i64::from(date.year),
                i64::from(date.month),
                i64::from(date.day),
            ) - ck_sim::weather::julian_day(1, 1, 1);
            let (year, month, day) = ck_sim::weather::gregorian(offset).expect("validated date");
            let mut field = crate::game::wind::WindField::new(backdrop, &self.rules)
                .expect("validated backdrop");
            field.steering_cache = self.steering_cache.clone();
            field.step(
                lows,
                year,
                usize::try_from(month).expect("valid month"),
                day,
            );
        }
    }

    pub(crate) fn daily_degree_hours(
        &self,
        date: Date,
        base: i64,
    ) -> Result<BTreeMap<String, u64>, String> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .map(|(id, place, _)| {
                Ok((id.clone(), place.noon_degree_hours(&self.rules, day, base)?))
            })
            .collect()
    }

    pub(crate) fn temperatures(&self, date: Date) -> BTreeMap<String, i64> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .map(|(id, place, _)| {
                (
                    id.clone(),
                    place
                        .hour(&self.rules, day, i64::from(date.hour))
                        .expect("validated weather hour"),
                )
            })
            .collect()
    }

    pub(crate) fn soak_temperatures(
        &self,
        date: Date,
        places: &std::collections::BTreeSet<String>,
    ) -> Result<BTreeMap<String, i64>, String> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .filter(|(id, _, _)| places.contains(id))
            .map(|(id, place, _)| {
                Ok((
                    id.clone(),
                    place.hour(&self.rules, day, i64::from(date.hour))?,
                ))
            })
            .collect()
    }

    pub(crate) fn soak_degree_hours(
        &self,
        date: Date,
        places: &std::collections::BTreeSet<String>,
        base: i64,
    ) -> Result<BTreeMap<String, u64>, String> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .filter(|(id, _, _)| places.contains(id))
            .map(|(id, place, _)| {
                Ok((id.clone(), place.noon_degree_hours(&self.rules, day, base)?))
            })
            .collect()
    }

    pub(super) fn hourly(
        &self,
        lows: &crate::game::lows::Lows,
        date: Date,
    ) -> crate::game::slot::HourlyWeather {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        let (year, month, day_of_month) =
            ck_sim::weather::gregorian(day).expect("validated weather day");
        let month_index = usize::try_from(month).expect("valid month");
        let needs_field = !lows.is_empty();
        let field = needs_field
            .then(|| {
                self.backdrop.as_ref().map(|backdrop| {
                    crate::game::wind::WindField::new(backdrop, &self.rules)
                        .expect("validated backdrop")
                })
            })
            .flatten();
        self.places
            .iter()
            .enumerate()
            .map(|(index, (id, place, _))| {
                let temperature = place
                    .hour(&self.rules, day, i64::from(date.hour))
                    .expect("validated weather hour");
                let wind = if self.backdrop.is_some() {
                    self.cells
                        .get(index)
                        .copied()
                        .flatten()
                        .zip(self.winds.get(index).and_then(Option::as_ref))
                        .and_then(|((i, j), months)| {
                            if let Some(field) = field.as_ref() {
                                field.at_with_monthly(
                                    lows,
                                    i,
                                    j,
                                    months,
                                    year,
                                    month_index,
                                    day_of_month,
                                )
                            } else {
                                Some(crate::game::wind::day(
                                    months,
                                    year,
                                    month_index,
                                    day_of_month,
                                ))
                            }
                        })
                        .map(|(u, v, _)| {
                            let (knots, direction) = crate::game::wind::display(u, v);
                            (knots, direction.to_owned())
                        })
                } else {
                    None
                };
                (id.clone(), (temperature, wind))
            })
            .collect()
    }

    pub(super) fn add_to_view(&self, view: &mut view::EconomyView, date: Date) {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1)
            - i64::from(date.hour <= 12);
        let month = if date.hour <= 12 && date.day == 1 {
            if date.month == 1 { 12 } else { date.month - 1 }
        } else {
            date.month
        };
        let (year, gregorian_month, gregorian_day) =
            ck_sim::weather::gregorian(day).expect("validated weather day");
        for (index, (view, (_, place, expected))) in
            view.places.iter_mut().zip(&self.places).enumerate()
        {
            if let Some(Some(months)) = self.winds.get(index) {
                let (u, v, _) = crate::game::wind::day(
                    months,
                    year,
                    usize::try_from(gregorian_month).expect("valid month"),
                    gregorian_day,
                );
                let (knots, direction) = crate::game::wind::display(u, v);
                view.wind = Some((knots, direction.to_owned()));
            }
            view.temperature = Some((
                place
                    .daily_mean(&self.rules, day)
                    .expect("validated weather day"),
                month,
                expected[usize::from(month - 1)],
            ));
        }
    }
}

pub(super) fn validate_weather_list(
    weather: Option<&WeatherData>,
    lows: &crate::game::lows::Lows,
) -> Result<(), String> {
    match weather {
        Some(data) => data.validate_lows(lows),
        None if lows.next >= 1 && lows.is_empty() => Ok(()),
        None => Err("weather list: no backdrop or invalid next number".into()),
    }
}
