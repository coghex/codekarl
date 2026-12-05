# CK-494 ways trimmed and timed in whole numbers: the numbers

Reported, not gated. Measured from the built CK-494 change (copy `ck494-w2`, with CK-493's patches under it) against the same tree without it (copy `ck493b-w2`: CK-493's patches on the accepted state, submission 1796479387442098000), which is the base because CK-493 is not accepted yet and touches the same ways code.

## Not slower (CK-494 Coverage; the condition holds)

`economy-soak --looks --seed 42 --hours 48`, the shipped scenario, release builds, all cores, on a busy machine, run base, change, base in one session:

| run | opening hour | routes prepared | trims | evaluation and the rest | wall | peak memory | a day's looks (mean) | load averages, start and end |
|---|---|---|---|---|---|---|---|---|
| base | 21.0 s | 2.00 s | 3.27 s | 15.7 s | 30.9 s | 1.68 GB | 1.284 s | 24.0 to 19.7 |
| change | **16.9 s** | 1.94 s | **0.50 s** | 14.5 s | 26.3 s | 1.83 GB | 1.067 s | 19.7 to 15.4 |
| base again | 20.5 s | 1.79 s | 3.26 s | 15.5 s | 29.8 s | 1.69 GB | 1.234 s | 15.4 to 11.8 |

The change's opening hour is shorter than the base's in both of the base's runs. The 3,826 ways trimmed (of 47,975 asked) take 0.50 s where they took 3.3 s. Peak memory is 9 % more (the tables' whole-number points are kept alongside). The 48-hour output is the base's apart from the timings and the scenario path: the same looks, destinations evaluated, plans worked and refused, and the same opening.

## What was left to the exact clipper and how it compared

Over 116 usual ways of the shipped scenario (the five homes of the tests, three kinds of party, every place within 40 km): none was left to the exact clipper; 7,635 comparisons of a point with a radius were made in machine words and none exactly (the exact calculation stays for a comparison that does not fit, and is tested directly). The greatest difference in a way's hours at pace 1000 from the exact trim's is 4.04 x 10^-7 hours, 1.5 milliseconds (cart, Armagh to Clogher), against a bound of half a millionth of an hour for each delay and each term.

## The recorded trace

The fixture look trace changes in 23 of its 200 lines: 10 look lines (their `hours`, `out-hours` and `back-hours` are now whole millionths, e.g. a way's hours `117209519480185527717323111783/1422394763852082962448000000` are `3265134375551/39624000000`), 10 lines of the expeditions made (each term's work and each delay as a fraction of a millionth), and 3 digests that hold them. None of the 10 look lines holds a different outcome, destination or shape: this is rule 6's expected result, the rounding of what is made from the cuts. No yearly reference is run or changed by this work.
