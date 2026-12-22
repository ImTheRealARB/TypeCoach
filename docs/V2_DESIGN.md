# TypeCoach v2: Implementation Design (working spec)

Approved 2026-12-08 (all 4 decisions in `PHASE0_AUDIT.md` section 4 accepted). The owner uses the **web GUI only**; the TUI must build and work but stays minimal.
Backup of the pre-overhaul repo: kept locally, not part of this repository.
Test data copy: a copy of a profile in a temp folder (never test on a live profile).
Toolchain: rustc 1.100 (`File::try_lock` is available), node 26.

## Crate layout (one package: lib + bin)
- `src/lib.rs`: all modules are public.
- `src/main.rs`: CLI only.
- `model.rs`: the v1 structs, kept so old files always deserialize, plus the new v2 fields.
  - `UserProfile.version` = 2.
  - New `#[serde(default)]` fields: `skill: SkillModel`, `goal: GoalMix`, `layout: LayoutId`, `sound: bool`, `custom_packs`.
  - The v1 fields `keys`, `bigrams` and `tracks` are kept as a frozen snapshot (read, never updated).
  - `SessionRecord.adjustment` and `SessionRecord.track` become `Option` (old rows still parse).
  - New optional fields on `SessionRecord`: `v`, `focus`, `projected_wpm`, `scope`.
- `layout.rs`: key metadata replacing `keyboard.rs`.
  - Per character: finger, row (number/top/home/bottom/space), whether Shift is needed, and the base key.
  - Physical layout presets for the GUI: `ansi`, `laptop`, `tuf_f15`.
  - One shortcut registry, so help text, tooltips and the command palette can't disagree.
- `session.rs`: `TypingSession`, the single typing engine. It consumes a raw input log and the GUI's log is replayed through it on the server.
  - Inputs: `Char(c)`, `Backspace`, `WordBackspace`, each with a time `t_ms`.
  - Word alignment works like Monkeytype:
    - Space on an empty word does nothing.
    - Space after typing moves to the next word; missing characters count as omissions.
    - Characters past the end of a word are "extras" (insertions), capped at 12 per word.
    - Backspace on an empty word goes back into the previous word only if that word had an error.
    - Ctrl+Backspace clears the current word.
    - Strict mode: a wrong character or an early space is recorded as an error and not accepted.
  - Output: the canonical `KeystrokeEvent`s plus a per-word error classification (substitution / omission / insertion / transposition, from a Levenshtein alignment computed when the word is committed).
  - Clean timing samples: a correct key, with the previous key also correct, no correction in between, and an interval of 2000 ms or less. Space is a real key.
- `metrics.rs`: Net, Raw and Burst WPM, accuracy, consistency, pace, and the chart series, all computed from the session output.
- `engine/` (skill model v2):
  - `stats.rs`: the running statistics, decayed by sample (λ = 0.98) and by time (half-life 21 days):
    - weighted log-normal timing (n, mean, M2) on the *difficulty-adjusted* log interval: `ln(iki) - effect(prev, cur)`;
    - accuracy as a Beta distribution (hits, misses).
  - `biomech.rs`: fixed prior effects on the log scale (documented as priors, not fitted).

    | Group | Effects |
    |---|---|
    | Finger | index 0, middle +0.03, ring +0.10, pinky +0.18, thumb −0.05 |
    | Row | home 0, top +0.06, bottom +0.10, number +0.25 |
    | Shift | +0.25 |
    | Relation to previous key | repeat +0.05, same finger +0.35, same hand +0.05, alternating hands −0.10, word-initial (after space) +0.20 |

    Your measured costs per feature class (Shift, same finger, word start, number row) are computed from your data as group-mean residuals and shown in analytics.
  - `skill.rs`: `SkillModel` holds keys (`char → ItemStat`), bigrams (`"ab" → ItemStat`, space included), confusions (decaying), `user_base` (the global mean of adjusted log intervals), `correction_cost_ms`, and the unlocked set.
    - Posterior shrinkage: residual mean = `(n·(mean − base)) / (n + k0)` with k0 = 4. Accuracy prior Beta(9.6, 0.4) (mean 0.96, strength 10).
  - `priority.rs`: return on practice.
    - Expected milliseconds per item = `exp(base + effect + residual)`; "par" = `exp(base + effect)`.
    - Gain = `max(0, ms − par) + max(0, p_err − 0.02) × correction_cost`.
    - Priority = goal frequency × gain + exploration bonus (posterior sd) + review-due boost.
    - "Costs you X WPM": WPM = `12000 / avg ms per char` over the goal character distribution; the gain is the WPM after removing that item's excess.
  - `retention.rs` (FSRS-lite): at most one review per item per calendar day, only if the item was practised 3 or more times in the session.
    - Retrievability R = `exp(−days / S)`.
    - Good (accuracy ≥ 0.9 and residual ≤ 0.30): `S × (1.2 + 2(1 − R))`. Fail: `max(0.5, S × 0.5)`. First review: S = 1. Cap 365 days.
    - Due when R < 0.85.
  - `curriculum.rs`: one unlock order, by goal-mix character frequency.
    - Letters are force-first until 10 letters are unlocked; capitals are allowed once 18 keys are unlocked.
    - The newest key is ready when: attempts ≥ 30, accuracy ≥ 0.93, residual ≤ 0.35, and the weakest unlocked key's accuracy is ≥ 0.85.
    - Unlocks only ever increase. Opening a scope (letters / punctuation / numbers / symbols) with nothing unlocked in it unlocks that scope's first key.
  - `controller.rs`: lesson "focus density" in 0.15..0.6, adjusted from the mean accuracy of the last 3 lessons, aiming for 0.94-0.97 with a dead band (hysteresis). Lessons are sized by time (default 45 s at your current speed).
  - `migrate.rs`: v1 → v2.
    - Each v1 key/bigram with timing samples: mean = `ln(ema) − effect`, n = `min(samples, 20)/2`.
    - Accuracy pseudo-counts = `min(attempts, 30)`.
    - Stability is reset (S = 1) and `last_review` set to the last time the key was practised.
    - Confusions involving space are dropped; the rest are halved.
    - Unlocked set = all v1 unlocked keys.
    - A backup `profile.v1.backup.json` is written before the first v2 save.
- `text/`:
  - Rewritten on 2026-12-23. See "Text engine v3" at the end.
    - Custom text: typographic punctuation is mapped to ASCII and reported; anything still untypeable fails loudly; long texts are split into passages and saved as packs.
- `coach.rs`: the single service used by both the TUI and the GUI.
  - `next_lesson(profile, request) → LessonPlan` (with a plain-English intent sentence and focus items).
  - `complete_lesson(profile, plan, input_log, now) → LessonOutcome`: replays the log, computes metrics, updates the skill model, retention and controller, and builds the session record, autopsy, hesitation strip and ROI.
- `storage.rs`:
  - Atomic save: write the temp file, `sync_all`, then `rename` (it replaces the old file on Windows; no delete).
  - A missing `profile.json` while `profile.json.tmp` exists is an error, never a silent new profile.
  - Profile lock (`profile.lock` held with `File::try_lock` for the life of the process).
  - `keylog.jsonl`: one line per session with the raw input log.
  - Backup before migration.
- `web.rs`: thin HTTP layer.
  - Assets: `web/index.html`, `web/styles.css`, `web/js/*.js` (ES modules), embedded with `include_str!`. `--dev-assets <dir>` serves them from disk instead.
- `tui.rs`: a minimal TUI (typing, summary, help, stats line) built on `TypingSession` and `coach`. Its event loop drains every queued event before redrawing.

## Modes
`DrillMode` keeps its variants for serde compatibility.
- The GUI offers: adaptive, code, finance (goal override), test 15/30/60 (untargeted natural text used as the transfer benchmark), and custom.
- Sniper is treated as Adaptive with high focus. Drill is the micro-drill launched from the results screen.

## Simulation (`tests/sim.rs`)
- Synthetic typists, each with true per-key and per-bigram slowness and error rates, learning on a power-law curve, and forgetting.
- Profiles: beginner, fast-sloppy, symbol-weak, rusty.
- Compared against a uniform (non-adaptive) practice baseline on the same seeds.
- Asserts: the adaptive run's practice share on weak items is at least 2x the baseline's; true WPM loss falls faster; unlocks never go down; no focus-density oscillation; due reviews appear for the rusty typist.

## As built (2026-12-08): deviations from this spec
- **Simulation thresholds**: the "2x practice share" goal holds for rarer weak keys (measured 6.75x more practice reps, 2.9% faster) but not for very common letters, whose natural share is already high (r and h: 1.30x share, 0.7% faster). `tests/sim.rs` asserts 2x reps for rare keys and 1.2x share for common ones.
- **Targeted text is split by WPM cost**, not by list position (a new key gets at least a quarter). Targeted words are scored by naturalness x (1 + 10 x target density).
- **Code and Finance modes use every typeable key** (real text); unlock gating applies to Adaptive and Drill.
- **Sound** is a profile (`Off`, `Soft`, `Click`), not a boolean.
- **Retry**: `POST /api/retry {id}` re-issues the same text under a new id (the server keeps the last completed plan), so the browser never supplies scoring text.
- **Warm start trusts v1 par as 500 samples** (about two lessons) and weights it by real sample counts; equal weighting let rare slow symbols inflate par.
- **GUI files**: `web/js/{main,api,typing,results,insights,keyboard,sound,palette}.js`.

## Text engine v3 (2026-12-23)
v2 mixed sentences with injected target words. On real logs, 55% of what was typed was not part of a sentence. v3 never injects: it **selects** real passages.

- **Corpus** (`src/text/corpus/{prose,code,finance}.txt`): original text, one passage per line (code: a blank line separates snippets, `//!` starts a comment). `#` is a digit slot in prose and finance, filled with new digits each time.
- **Candidates** are runs of consecutive whole sentences from one passage. Each is scored by how dense it is in the focus items, as a z-score against all candidates, and drawn with probability proportional to `exp(3 * strength * score)`. Sentences seen in the last 500 are held back, and an item already covered in the lesson counts for less.
- **One kind of text per lesson.** Adaptive lessons rotate prose, code and finance in proportion to the goal mix (`domain_credit`). Weak spots are ranked by the text of that lesson.
- **Focus** is at most four items. An item loses weight (x0.65) for each of the last four lessons that used it, so no key is targeted every time. Only items the text really contains more often than usual (1.1x) are reported.
- **Beginners** without the full alphabet get phrases and word runs made of their unlocked keys. Once all 26 letters are unlocked, text may contain every key.
- **Row breaks**: `LessonPlan.breaks` lists the words after which the screen starts a new row. It is still one typed space; Enter is accepted too.
- **Time factor**: actual / predicted lesson time, learned slowly, corrects the projected WPM (it used to read far too high). The GUI shows the median of your last ten lessons instead of a projection.
- **Simulation**: rare weak keys keep the 2x practice assertion. For very common letters real sentences leave less room than word lists did, so the threshold is 1.1x (measured 1.14x over four seeds).
- **`src/analytics.rs`**: recent speed, practice days and trouble words. A word is compared with the median pace of its own lesson, and a kind of movement with your average movement, so older and slower lessons do not make everything look slow.
- **Local only**: requests with a foreign `Host` or `Origin` get 403, so other websites cannot reach the server.
