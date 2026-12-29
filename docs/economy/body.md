# The body in pops (CK-459, §3.29; one body a pop by CK-538)

Spec: CK-459 r11 (nobles-food part 5), reduced to one body a pop by CK-538 r3 (the food system in whole numbers). This note records what the code holds; the specs have the rationale.

## State

A pop saves one body, `CellWeights { grams, strength_units, carry_kcal, childhood }`:

- `grams`: the adult man's weight in whole grams.
- `strength_units`: his strength in 365ths of a thousandth of a point, so one point a year is exactly 1000 units a day and nothing carries.
- `carry_kcal`: the kcal too few to move a gram, carried to the next day (it may be below nothing).
- `childhood`: the childhood record (`ChildhoodRecord`, in millionths of a per-mille).

The women's values, every group's weight and every height are worked from these and the authored offsets; nothing else of a body is saved. A pop also saves one set of six nutrient stores (`NutrientStatus`, whole millionths of full).

## Weight, height and the normal weight

- **Height:** the inherited height of the sex plus the record's offset of the day (held between the authored limits), to the nearest millimetre. No height is saved, so a pop that is well fed drifts taller as a whole, up to the limit, and a badly fed one shorter, at the record's pace.
- **Normal weight** (`body::normal_g`): an infant's and a child's the authored kilograms; an adult, disabled or elder person's the inherited mass of their sex times the square of their height over the inherited height, in grams, rounded once. **The share** is the man's weight over his normal weight; a person of any group weighs that group's normal weight times the share (`group_grams`).
- **The floor** (`floor_g`): the man's least weight at the authored minimum body mass index for his height, rounded up. It stops a loss and never raises a lighter weight.
- **When the normal weight moves** (a taller pop, another inheritance) the grams become `grams × new normal / old normal`, so a pop does not read as thinner for being taller (`rescale`, `record_day`).

## The day

Each noon `balance = carried + eaten − burn`. The man's grams change by `balance × 1000 × normal weight / (kcal per kilogram × normal mass)`, rounded towards nothing, where the normal mass is that of the people fed and the kcal per kilogram is the authored value for a gain or a loss. The kcal those grams are worth leave the balance and the rest is carried; when the floor stops a loss the carry is emptied (`food_energy::apply_weight`). What a person burns is the basal formula and the activity's `(MET − 1) × kg × hours` rounded once to a whole kcal, the activity kept as its whole sum over its whole count of places. A nursing mother's milk is not worked: inside one pop what the mothers give is what the infants receive.

## Height of work

The offset is 0.03 cm per per-mille of food above 900 plus 0.02 cm per per-mille of protein above 120, clamped to −8…+2 cm, and the record moves at noon only when the pop feeds children. Characters read the same protein record (`Populations::protein_record_upm`).

## Strength and work

The pop has one target: the man's baseline +2, −3 or 0 by the heavy-work share of its staff pool (the men and women of the feeding cohort at home or on builds), protein above 120 and its share of normal weight; strength drifts toward it by 1000 units a day, and on a day with nobody in the pool it does not step. A heavy job's production day each morning is `floor(nominal × factor)` with factor `1 + 0.05 × gap` points, the gap being the man's strength less his baseline for the men and women of the pop alike, clamped 0.85–1.10 and reduced by 10% times the obese share of the crew; the cap is places × 1000 × the ceiling. Wages, offers, absence, upkeep and the manager factor keep nominal days. Forecasts value a transferred worker at their pop's factor and a hire at 1. A character with no job shows b−3 under 850‰ weight, b+2 only in a labouring role on protein above 120 at weight 900‰ or more, else b.

## Joining and leaving

A birth, an ageing and a disability change neither the body nor the stores. People who join from another pop are averaged in by head count, each value rounded: the weight (as a share, set on the receiving pop's normal weight), each store and the record over all the people at home of both sides, and the strength (as a gap from the pop's own baseline) over the adults, disabled and elders. People away with a party are not counted on the receiving side; they are counted when their party returns. A party holds, for each pop it draws from, its men and women, the man's weight, the normal weights and floor it left with and its own kcal carried (nothing at leaving); on return only its weight is averaged in and its carry added. The kcal carried stay with the pop that people leave.

## Obesity

At 1250‰ of the normal weight a pop is obese: a mother's delivery risk ×1.3, heavy output ×0.9 by the obese share of the crew, and the old high-weight multiplier on characters is gone (the low-weight one stays).

## Diet diseases

`heart_disease`, `gout` and `bladder_stones` are `[[environmental]]` rows in `diseases.toml` with causes in `causes.toml`. Onset follows the weight curves read from the pop's share, idle work, salt above 15 g, the meat-and-alcohol share and calcium and protein (`diet_rows`). Deaths use the existing condition expectation; disability uses the saved flow carry in `ConditionStates`, moving adults with `place_disability::move_adult` and marking children with `mark_child`.

## Units of the food system (CK-538)

Every value of the food system that is saved, returned, passed on or compared is a whole number in one of these units; none is an exact fraction, in the game or in a trader's look. A quantity is the exact value of its formula worked on whole inputs in checked 128-bit integers and rounded once to its unit (up or down where the old function ended by rounding up or down, else half away from zero); a value that does not fit is refused, never wrapped. A whole total shared in proportions is shared by the largest remainder (`diet_classes::share_out`), so the parts add up to it.

| Quantity | Unit |
| --- | --- |
| Energy | kcal |
| Body weight | grams |
| Height; strength | millimetres; 365ths of a thousandth of a point |
| A nutrient in a meal, and the need for it | thousandths of the unit the good's value is authored in |
| How well a need is met; a nutrient store; a multiplier read from the stores; the food figure (the leanest point's, CK-786) | millionths |
| A diet share; a good wanted | millionths; thousandths of a unit |

## Display

The health tab's weight bar marks 100% and turns yellow above 125%; its tooltip gives kilograms and height by sex and strength against baseline with the reason, all worked from the one body. Conditions list obese (yellow), gout among the men (red), tall and strong (green) and stunted (yellow); a heavy figure appears on the pop card while the pop is obese. Thresholds are the `[body]` display keys in `economy.toml`.

## Saves and references

A pop's saved body is smaller (four numbers and the record instead of ten bodies) and its stores are one set; `milk_weight_pm` is no longer authored. A save of an earlier build is refused as any save of another build is. Recorded daily traces, the CK-480 references and the app's looks fixture trace were re-recorded for this change; the yearly references (the owner's alone) were not run.
