# CK-535 Rust application test timings

## Fourth paired check

Both planned checks passed once on accepted CK-459 with docs receipt `D1796969847064117000`. The checks used fresh Cargo targets, the same group order and the same default Cargo, libtest and Rayon concurrency on 16 logical CPUs. The candidate ran the required test catalog after the UI witness.

| Group | Before wall (s) | After wall (s) | Before Cargo build (s) | After Cargo build (s) | Before harnesses (s) | After harnesses (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| rust.app | 335.3 | 283.8 | 120.18 | 89.05 | 209.53 | 188.77 |
| app.long | 103.7 | 87.8 | 0.04 | 0.04 | 103.41 | 87.61 |
| rust.app-default | 86.1 | 57.9 | 82.22 | 54.17 | 2.14 | 2.25 |
| app.ui-witness | 29.4 | 33.3 | 8.57 | 7.48 | 20.69 | 25.67 |

The patched `rust.app` step saved 51.5 seconds and finished **13.8 seconds above the 270-second goal**. Builds used 31.13 seconds less and the harnesses used 20.76 seconds less. The main library harness took 199.57 and 178.68 seconds. The separately measured native UI witness passed in both recipes at 29.4 and 33.3 seconds.

The Codekarl package uses `opt-level = 1` in its test profile to keep basic optimization while reducing code-generation work. It uses `debug = "line-tables-only"` to retain file and line information for backtraces while emitting less debug metadata. Test targets retain the profile’s inherited debug assertions and overflow checks. The paired build times measure the full candidate, and the matching case outcomes verify the tests under the new profile.

| Recipe | Start load averages | End load averages | Highest sampled one-minute load during rust.app |
| --- | --- | --- | ---: |
| Clean | 10.83 / 21.80 / 24.06 | 16.32 / 23.42 / 24.79 | 42.70 |
| Candidate | 15.41 / 23.11 / 24.68 | 13.60 / 23.81 / 25.40 | 45.48 |

The fourth candidate registers the October wood supply and prepared-parts witnesses in the earlier `game::campaign_witnesses` module so the standard libtest runner dispatches them earlier by full name. Both original test bodies were verified byte-for-byte. In the stamped output, prepared-parts moved from the final result to 46.85 seconds before it. October wood finished 10.77 seconds before the candidate’s final result. These intervals describe completion order and include scheduling. The final candidate result was the weather-trial PNG witness.

After mapping just the two registration names, all case outcomes matched for `rust.app` (2,164), `app.long` (18), `rust.app-default` (63) and `app.ui-witness` (six, including two fixture checks). All suite summaries matched. During the clean run a UI subprocess appended `ui: startup` to one libtest success line before its newline. The comparison strips that exact suffix and retains both raw logs.

## Third paired check

Both planned checks passed once on accepted CK-459, batch `1796965212209647000`. They used fresh Cargo targets and the same default Cargo, libtest and Rayon concurrency on 16 logical CPUs. The floor and measured groups ran in the same order. The candidate also ran the test catalog after the UI witness. All named results matched across `rust.app` (2,164), `app.long` (18), `rust.app-default` (63) and `app.ui-witness` (six, including the two fixture checks). The suite summaries also matched.

| Group | Before wall (s) | After wall (s) | Before Cargo build (s) | After Cargo build (s) | Before harnesses (s) | After harnesses (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| rust.app | 312.8 | 303.1 | 109.20 | 89.04 | 197.77 | 208.68 |
| app.long | 101.6 | 87.7 | 0.04 | 0.04 | 101.35 | 87.40 |
| rust.app-default | 82.4 | 57.4 | 78.09 | 53.84 | 2.16 | 2.12 |
| app.ui-witness | 29.3 | 34.7 | 8.67 | 7.35 | 20.57 | 27.28 |

The patched `rust.app` step saved 9.7 seconds and finished 33.1 seconds above the 270-second bound. Cargo builds used 20.16 seconds less and the harnesses used 10.91 seconds more. The main library harness took 187.78 and 198.74 seconds. `app.long` saved 13.9 seconds and `rust.app-default` saved 25.0 seconds. The separately reported native UI witness added 5.4 seconds. Its harness time measures from the stamped runner invocation to its final summary and includes the two fixture checks.

| Recipe | Start load averages | End load averages | Highest sampled one-minute load during rust.app |
| --- | --- | --- | ---: |
| Clean | 30.64 / 18.08 / 14.29 | 27.45 / 26.67 / 21.49 | 43.29 |
| Candidate | 27.45 / 26.67 / 21.49 | 14.63 / 23.85 / 23.17 | 41.29 |

A reduced-priority focused CK-518 test overlapped approximately the first 41 seconds of the clean floor checks. It finished before the first `rust.app` Cargo command. The load samples describe the whole machine and cannot isolate the source of a timing difference.

The candidate added two fixture changes to the second pair. The real pointer test releases its mutex guard before its gate wait, preserving the held callback, input sequence and assertions. The focused test ran in 0.16 seconds. The neighborhood test runs the same three radius searches and checks every route and settled-state assertion against one invariant full-network reference per home. Both changes preserve the case list and assertions. The uninstrumented completion output places the tooltip case 12.0 seconds before the last clean result and 35.4 seconds before the last candidate result. Those intervals include scheduling and are distinct from individual test durations. The prepared-start fallback and invalidation case still finished last both times. The next-to-last result preceded it by 12.0 seconds clean and 20.7 seconds with the candidate.

## Second paired check

Both planned checks passed on accepted CK-476. Each used a fresh Cargo target and the same default Cargo, libtest and Rayon concurrency on 16 logical CPUs. The candidate added the test catalog after the three app groups. The 2,163 `rust.app`, 18 `app.long` and 63 `rust.app-default` named outcomes, including skipped and ignored cases, matched. The libtest suite summaries also matched.

| Group | Before wall (s) | After wall (s) | Before Cargo build (s) | After Cargo build (s) | Before harnesses (s) | After harnesses (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| rust.app | 352.4 | 325.7 | 131.06 | 98.98 | 215.94 | 220.99 |
| app.long | 104.3 | 89.8 | 0.04 | 0.04 | 104.06 | 89.57 |
| rust.app-default | 91.5 | 63.7 | 87.28 | 59.36 | 2.56 | 2.84 |

The second candidate cut 26.7 seconds from the `rust.app` step. Cargo builds took 32.08 seconds less, and the harnesses took 5.05 seconds more. The main library harness took 205.86 and 210.44 seconds. The step remained 55.7 seconds above the 270-second bound. With the measured 98.98 seconds of builds and 5.73 seconds of other work, the harnesses would have to finish in less than 165.29 seconds to meet the bound.

| Recipe | Start load averages | End load averages | Highest sampled one-minute load during rust.app |
| --- | --- | --- | ---: |
| Clean | 19.17 / 22.78 / 27.57 | 24.82 / 29.35 / 29.88 | 48.86 |
| Candidate | 23.63 / 29.03 / 29.76 | 21.31 / 33.26 / 32.75 | 79.44 |

A reduced-priority CK-477 focused test overlapped the first 22 seconds at most and finished before the clean run entered `rust.app`. A reduced-priority clone of the documentation worker finished during the clean build. The different sampled loads limit conclusions about the application harness's underlying speed.

The candidate kept the shared opening fixtures, fresh route-threshold reference, and real quickload assertions from the first pair. It restored the original serial execution of the prepared-parts witness. Both shipped September payday tests now clone the state after the same August 30 and 31 daily passes and run September 1 and 2 separately. The recorder and CK-490 each fork an identical opening through the real save loader, check starting digest equality and distinct storage, then run their original trajectories and checks. Codekarl test targets used `opt-level=1` with line tables and retained debug assertions. The other packages' profile settings were preserved.

The plan ran rustfmt, Ruff, ShellCheck, doctor, Clippy, rustdoc, mypy, the three app groups and the candidate's test catalog. The path-based plan skipped the GPU and window groups. The year and travel scale groups were skipped by their owner-only policy. The candidate changes six paths, all test code or the application test profile.

## First paired check

The paired checks used the same accepted CK-476 source, with CK-535 applied on the second side.
Each command started with a fresh Cargo target. The floor and three app groups kept the same order. The patched plan also ran the test catalog after the app groups.
Both checks passed. The named outcomes matched for 2,163 `rust.app` results, 18 `app.long` results, and 63 `rust.app-default` results, including ignored and skipped cases. The libtest suite summaries also matched.

| Group | Before wall (s) | After wall (s) | Before Cargo build (s) | After Cargo build (s) | Before harnesses (s) | After harnesses (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| rust.app | 328.0 | 382.6 | 117.17 | 131.81 | 204.89 | 244.36 |
| app.long | 103.3 | 76.2 | 0.04 | 0.04 | 103.06 | 75.89 |
| rust.app-default | 125.8 | 92.6 | 121.29 | 87.46 | 2.22 | 2.66 |

Wall times come from the check recipe’s step lines. Cargo’s compilation and linker time comes from its completion lines. Harness times include the standard CLI runner.
The `rust.app` library harness took 194.95 seconds before and 234.38 seconds after. This pair missed the 270-second bound by 112.6 seconds.

The clean run’s load averages were 35.99/36.08/33.64 at start and 38.33/36.21/34.66 at finish.
The patched run’s averages were 27.72/33.87/33.86 at start and 29.27/39.29/38.46 at finish. A reading near the end of the patched `rust.app` step was 52.32/51.61/41.90.
This one pair cannot determine how much of the active step’s difference came from load, build settings or source changes.

## Profiling

The [per-test table](ck535-per-test-times.md) covers 2,226 timed cases on the accepted CK-476 checkpoint.
The all-features library harness passed 2,004 cases in 211.81 seconds.
Its final case was the prepared-start fallback and invalidation witness, which finished 12.64 seconds after the next-to-last case.
The widget tooltip, funded trade look, and first-payday wood-supply witnesses also ran past the final dispatch.
The first-payday witness had the longest individual time in `rust.app` at 158.86 seconds.
Its trajectory from the shipped opening through first payday remains part of the test.

The CLI timing runner first compiled to a path ending in `.app` and was killed before reaching any case.
Fresh byte-identical copies reproduced the launch difference. Copies with suffix-free names reached argument validation.
The continuation timed the outstanding CLI and doctest cases, `app.long`, and `rust.app-default`.
The first segment’s load averages were 11.89/16.59/26.91 at start and 29.44/30.49/30.38 at finish.
The continuation’s averages were 17.28/29.12/29.83 at start and 28.47/35.42/33.32 at finish.
The groups used default Cargo, libtest and Rayon concurrency on 16 logical CPUs.

## Test changes in the first pair

- Fourteen witnesses read one seed-zero authored economy and its original construction report. Cases with an edited scenario still run the real builder for those edited inputs.
- Eight population witnesses clone the live seed-42 opening for their own operations. The clone preserves the transient character indexes as well as the saved state. Four more witnesses share a complete opening snapshot for read-side checks of the network, crop work, final headcounts, and quiet-hour I/O.
- The cold, warm and blocked-cache starts still use the shipped scenario and separate storage. The warm and blocked-cache builds share time in the existing Rayon pool. Each of the three games still steps 24 hours and checks every hour for errors before comparing the digests. The sequential invalidation checks still change the same inputs and exercise every rebuild.
- The funded look still scans every integer hour in the same window through the first feasible result. The geography and stretch states are fixed. A cached journey is keyed by its endpoints, party, paces, direction and geometry, so the hour limit can vary while the route data is reused. Each probe receives a fresh economy. The cached result must equal the result from a fresh reference store. The original screened and reference checks at the threshold and one hour below, the independently frozen legs, and the usual-versus-quickest time inequality all remain.
- The level-record and switch-stamp witnesses still read each save from a new startup and through live quickload. The quickloads share one running game and still check the installed state or the exact refusal. The eight accepted level-record cases still check the result of each load, including the fixed-tick boundary.
- The Codekarl package’s test profile keeps line-table debug information for file and line backtraces. This reduces debug metadata generated for application test artifacts. Rust 1.91.1 retained the inherited optimization level and debug assertions in the compile probe. [Cargo profile documentation](https://doc.rust-lang.org/cargo/reference/profiles.html#debug)

## Owner choices for duplicated coverage

- `prepared_people_and_opening_preserve_initialized_demography` overlaps the cold/warm comparison, initialized worker and dependent cells, disease state and condition state that the larger prepared-parts fallback and invalidation witness also checks.
- `ck522_shipped_payday_keeps_building_input_out_of_personal_offer` exercises August 30 and 31, the September closing payday, and September 2. CK-517 runs the same sequence with additional journal assertions.

The linked [case table](ck535-per-test-times.md) records their measured durations on accepted CK-476. The paired checks reported the same case outcomes.

The existing build-ID checksum includes application game test sources. In this trial the simulation-source checksum changed from `e9a5564e8af7b5b8` to `4810042cd8663f5e`. The year and travel scale groups were skipped by the plan, and the six changed paths include zero reference fixtures.
