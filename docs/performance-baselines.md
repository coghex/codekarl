# Performance baselines

How much work the game does to run Ireland, for one version of the game. Later speedups are compared with
numbers like these. This page has no conclusions and proposes no speedups.

## The short version

The first measurement, of 22 December. The numbers after the speedups follow below it.

One new game of Ireland (123 active places), 30 days from 9 October 768, one thread:

- **Work:** 937.93 billion processor instructions.
- **Time:** about 63 seconds, or 2.1 seconds a game day.
- **Per place per day:** 254 million instructions, about 17 milliseconds.
- **Repeatability:** five runs agree within 0.04%.

**For a bigger map, multiply roughly:** the number of active places divided by 123, times these figures. This is an
estimate only. It assumes that every place costs the same, however large the map is.

## What the hunger rules cost (batch 35)

Measured apart on their own bases, and not together:

- The hunger rules without the three lines below: a day costs 8 % more.
- Homes that first buy what their bodies lack (CK-799): 5.5 % more on top.
- The month of inputs kept at payday and the light for services (CK-795, CK-801): 0.3 % more.
- Copies of a place share its buildings' levels until one is written to (CK-796): 4.7 % less, with the same results.

The supper reads its stores anew after every draw, for 38 million instructions a day. Where a farm's other work cannot be reckoned at all, because a
count would overflow, the savings show the farm's milk forecast (CK-805) and no longer nought; every other figure of them is the same. Batch 35 as a whole, with
the soap, costs 7.0 % more a day than batch 34: 11.60 → 12.41 billion instructions (20 days, one thread, 29 December 2026). Noon grew most
(+0.52 billion), then the supper (+0.28) and the traders' looks (+0.23); the view at noon fell (-0.26). Saves and prepared starts from before it do not load.

## After the fourth speedups (batch 33)

The same thirty days, one thread, 28 December 2026. *Before* is batch 32 (1798517651509176000); *after* is batch 32 with
the speedups CK-827 to CK-829, as batch 33 brings them into the game. One run each. The game played out the same at every
one of the 720 hours, with one thread and with four.

- **Work:** 512.14 → 401.85 billion instructions, 21.5% less.
- **Processor time:** 43.7 → 32.3 seconds. With four threads the thirty days take 15.9 seconds by the clock. The computer
  was busy with other work, so trust the instructions more.
- **Per place per day:** 109 million instructions, about 9 milliseconds.

| Phase | Before (billions) | After (billions) | Change |
|---|---|---|---|
| `noon_economy` | 305.53 | 242.93 | −20.5% |
| `trader_looks` | 76.05 | 63.86 | −16.0% |
| `place_hour` | 27.38 | 15.57 | −43.1% |
| `named_hour` | 23.84 | 8.59 | −64.0% |
| `noon_view` | 19.28 | 18.15 | −5.9% |
| `supper_economy` | 17.65 | 14.67 | −16.9% |
| `census` | 6.47 | 2.79 | −56.9% |
| all others | 35.94 | 35.29 | −1.8% |
| **Total** | 512.14 | 401.85 | −21.5% |

## After the third speedups (batch 28)

The same thirty days, one thread, 27 December 2026. *Before* is batch 27 (1798432136117741000); *after* is batch 27 with
the speedups CK-803 to CK-806, as batch 28 brings them into the game. One run each. After the thirty days
people, animals, trips, goods used and prices are the same, with one thread and with four.

- **Work:** 579.97 → 480.30 billion instructions, 17.2% less.
- **Processor time:** 47.6 → 40.8 seconds.
- **Per place per day:** 130 million instructions.

| Phase | Before (billions) | After (billions) | Change |
|---|---|---|---|
| `noon_economy` | 338.26 | 284.11 | −16.0% |
| `trader_looks` | 76.66 | 68.44 | −10.7% |
| `noon_view` | 31.90 | 18.12 | −43.2% |
| `supper_view` | 29.68 | 8.49 | −71.4% |
| all others | 103.47 | 101.14 | −2.3% |
| **Total** | 579.97 | 480.30 | −17.2% |

## After the second speedups (batch 24)

The same thirty days, one thread, 26 December 2026. *Before* is batch 23 (1798341791338312000), which brought the fuel
changes; *after* is batch 23 with the speedups CK-764 to CK-770, as batch 24 brings them into the game. One run each. The game played out the
same at every one of the 720 hours, with one thread and with four.

- **Work:** 725.13 → 574.14 billion instructions, 20.8% less. Against batch 20, before any of the speedups, it is a
  third less (860.18), although batch 23's fuel changes add some work of their own.
- **Processor time:** 50.0 → 41.1 seconds. With four threads the thirty days take 17.8 seconds by the clock.
- **Per place per day:** 156 million instructions, about 11 milliseconds.
- **Ordinary day** (the middle one of 29): 16.25 billion. **1 November:** 37.14 billion. **Most expensive,** 7 November:
  37.89 billion.

| Phase | Before (billions) | After (billions) | Change |
|---|---|---|---|
| `noon_economy` | 371.15 | 332.91 | −10.3% |
| `trader_looks` | 120.06 | 77.19 | −35.7% |
| `noon_view` | 33.40 | 31.60 | −5.4% |
| `supper_view` | 29.76 | 29.41 | −1.2% |
| `place_hour` | 36.70 | 26.07 | −29.0% |
| `named_hour` | 31.64 | 23.84 | −24.7% |
| `hourly_snapshot` | 25.52 | 20.09 | −21.3% |
| `supper_economy` | 56.14 | 17.97 | −68.0% |
| `weather` | 5.81 | 0.13 | −97.7% |
| `trade_hour` | 4.23 | 4.23 | 0.0% |
| all others | 10.72 | 10.70 | −0.2% |
| **Total** | 725.13 | 574.14 | −20.8% |

## After the first speedups (batch 21)

The same thirty days of Ireland, one thread, 26 December 2026, on the same computer. *Before* is batch 20
(1798319808630600000); *after* is batch 20 with the speedups CK-752 to CK-756, which batch 21 (1798328129418606000)
brought into the game. One run each. The game played out the same at every one of the 720 hours.

- **Work:** 860.18 → 702.26 billion instructions, 18.4% less.
- **Processor time:** 63.7 → 53.3 seconds. The computer was busy with other work, so trust the instructions more.
- **Per place per day:** 190 million instructions, about 14 milliseconds.
- **Ordinary day** (the middle one of 29): 20.79 billion. **1 November:** 39.79 billion. **Most expensive,** 7 November:
  40.34 billion.

| Phase | Before (billions) | After (billions) | Change |
|---|---|---|---|
| `noon_economy` | 385.92 | 363.49 | −5.8% |
| `trader_looks` | 118.46 | 108.35 | −8.5% |
| `supper_economy` | 65.93 | 54.34 | −17.6% |
| `place_hour` | 55.91 | 35.65 | −36.2% |
| `noon_view` | 39.06 | 33.16 | −15.1% |
| `named_hour` | 62.34 | 31.68 | −49.2% |
| `supper_view` | 35.45 | 29.68 | −16.3% |
| `hourly_snapshot` | 25.21 | 25.18 | −0.1% |
| `trade_hour` | 55.03 | 4.04 | −92.7% |
| all others | 16.87 | 16.69 | −1.1% |
| **Total** | 860.18 | 702.26 | −18.4% |

Batch 20 itself differs from the version measured below, because rules changed in between.

## What was run

- **Version:** accepted batch 1797932820678581000. The results call it `0.1.0+9169b7e5b4a724f3`.
- **Computer:** Apple M3 Max, 16 cores, 64 GB, macOS 26.7.1. Release build.
- **When:** 22 December 2026, 02:22 to 02:37, one run at a time, with a load average of about 6 to 9.
- **Same in every run:** a new game, seed 42, one thread.

**How to read it.** The measure is *instructions*: how many steps the processor carried out. It hardly changes when
the computer is busy, while time does. *Cycles* also include waiting for memory. *Per place per day* divides by active
places and by days.

## 30 days, five times

| Run | Instructions (billions) | Cycles (billions) | Processor time (s) | Clock time (s) | Load before, after |
|---|---|---|---|---|---|
| 1 | 938.07 | 229.28 | 63.0 | 63.0 | 8.74, 7.30 |
| 2 | 938.07 | 229.40 | 63.1 | 63.1 | 7.30, 6.82 |
| 3 | 937.93 | 233.84 | 64.6 | 64.6 | 6.82, 7.11 |
| 4 | 937.71 | 229.75 | 63.1 | 63.2 | 7.11, 8.01 |
| 5 | 937.75 | 228.90 | 62.8 | 62.8 | 8.01, 8.81 |

- **Middle value (median): 937.93 billion instructions,** which is run 3. The range is 937.71 to 938.07 billion.
- The highest is 0.04% above the lowest. The limit was 1%.
- All five ended with exactly the same population, goods, animals, trips and prices.

### Where the work goes (run 3)

| Phase | Times run | Instructions (billions) | Share | Cycles (billions) | Instructions per place per day |
|---|---|---|---|---|---|
| `weather` | 1,440 | 5.79 | 0.62% | 0.98 | 1,569,983 |
| `midnight_ageing` | 30 | 0.07 | 0.01% | 0.04 | 20,025 |
| `named_hour` | 720 | 72.75 | 7.76% | 17.64 | 19,714,415 |
| `census` | 1,470 | 6.45 | 0.69% | 2.48 | 1,747,769 |
| `place_hour` | 720 | 55.36 | 5.90% | 16.15 | 15,001,398 |
| `noon_economy` | 30 | 368.69 | 39.31% | 84.81 | 99,914,936 |
| `noon_characters` | 30 | 3.23 | 0.34% | 0.97 | 875,361 |
| `supper_economy` | 30 | 65.16 | 6.95% | 16.63 | 17,658,165 |
| `supper_characters` | 30 | 0.14 | 0.02% | 0.08 | 38,747 |
| `trade_hour` | 720 | 71.15 | 7.59% | 28.95 | 19,282,012 |
| `trader_looks` | 720 | 210.26 | 22.42% | 45.19 | 56,980,351 |
| `noon_view` | 30 | 32.72 | 3.49% | 8.27 | 8,868,478 |
| `supper_view` | 30 | 29.33 | 3.13% | 7.41 | 7,947,199 |
| `month_view` | 1 | 0.98 | 0.10% | 0.25 | 265,905 |
| `hourly_snapshot` | 720 | 15.75 | 1.68% | 3.93 | 4,269,388 |
| `other` | 720 | 0.10 | 0.01% | 0.06 | 27,924 |
| **Total** | | 937.93 | 100% | 233.84 | 254,182,056 |

What the names mean:

- `weather`: the weather, and each hour's temperatures.
- `midnight_ageing`: birthdays that change what people can do, at midnight.
- `named_hour`: each hour's births and deaths among named characters.
- `census`: counting the named characters for the other parts.
- `place_hour`: each hour's births, deaths and illness among everyone else.
- `noon_economy`, `noon_characters`: the economy's day at noon, and the characters' part after it.
- `supper_economy`, `supper_characters`: supper, and the characters' part after it.
- `trade_hour`: each hour's vehicles, jobs and expeditions, without the next line.
- `trader_looks`: traders looking for a trip worth making.
- `noon_view`, `supper_view`: preparing what the screen shows, after noon and after supper.
- `month_view`: preparing the screen's figures once more, at 23:00 on the first of each month.
- `hourly_snapshot`: each hour's copy of the state for the screen.
- `other`: whatever is left of each hour.

Work inside another part is counted once, in the inner part only.

### Single days (run 3)

| Day | Date | Instructions (billions) | Cycles (billions) | Processor time (s) |
|---|---|---|---|---|
| Ordinary (the middle one of 29) | 0768-11-02 | 27.62 | 6.96 | 1.91 |
| First of the month | 0768-11-01 | 45.02 | 11.13 | 3.04 |
| Most expensive | 0768-11-07 | 58.37 | 13.62 | 3.79 |

The ordinary days range from 22.03 to 58.37 billion instructions. The most expensive day is itself an ordinary one, not a first of the month.

Where 1 November's work goes:

| Phase | Instructions (billions) |
|---|---|
| `weather` | 0.19 |
| `midnight_ageing` | 0.00 |
| `named_hour` | 2.90 |
| `census` | 0.22 |
| `place_hour` | 1.84 |
| `noon_economy` | 24.48 |
| `noon_characters` | 1.07 |
| `supper_economy` | 2.15 |
| `supper_characters` | 0.00 |
| `trade_hour` | 2.51 |
| `trader_looks` | 6.09 |
| `noon_view` | 1.07 |
| `supper_view` | 0.98 |
| `month_view` | 0.98 |
| `hourly_snapshot` | 0.51 |
| `other` | 0.00 |

## The state after 70 days

For checking later that a faster version still gives sane results. One run, 9 October to 17 December 768, with no errors.

| Figure | Value |
|---|---|
| Population | 45,917: 28,663 workers and 17,254 dependents |
| By kind | clergy 4,332, labourer 4,492, noble 1,359, peasant 35,734 |
| Births and deaths in November | 82 births, 14 deaths |
| Food for the year, averaged over people: stores and expected food against the coming year's needs, where 1 is just enough | 1.116 |
| Living animals | cattle 5,772, horses 320, pigs 16,634, sheep 12,440 |
| Trips begun | 323 |

The ten goods used most in November, whose prices a later version is judged by. The price is the average of the places' prices.

| Good | Used in November | Average price |
|---|---|---|
| eels | 67,705 | 20.77 |
| oats | 64,565 | 62.25 |
| peat | 57,949 | 8.11 |
| brushwood | 52,997 | 2.65 |
| pork | 47,654 | 10.15 |
| hardwood | 45,160 | 10.86 |
| white_fish | 33,936 | 9.06 |
| shellfish | 31,635 | 9.83 |
| freshwater_fish | 30,528 | 10.97 |
| seaweed | 15,180 | 4.43 |

No good has an average price of zero.

## Measuring again

Build a release copy, then run:

```
sim-bench --scenario assets/scenarios/ireland-768 --out FILE
sim-bench --scenario assets/scenarios/ireland-768 --days 70 --out FILE
```

Compare a speedup with a fresh run of the version it was built on, not with this page, because the game keeps changing.

The raw results are on the owner's Mac, in `.pipeline/coordination/runtime-m55/ck649-baselines/`: `default-1.json` to
`default-5.json` and `days-70.json`. The last one also lists the goods that are not shown here.
