# TUI v2 — screen design

Decisions are in [ADR 0002](../adr/0002-tui-v2.md). This file is the visual spec the
render code is checked against.

## Tokens

Only the terminal's ANSI palette is used, so the app follows the user's theme (gruvbox,
tokyonight, solarized…). Every hue has one role, as in the TUIs people keep open all day:

| Token | Colour | Use |
|---|---|---|
| `fg` | `Reset` | text |
| `muted` | `DarkGray` | unfocused borders, secondary text, guides |
| `dim` | `DarkGray` + `DIM` | idle statuses, faded rows, empty states |
| `accent` | `[tui].accent` slot (`default` = `Blue`, `mono` = `Reset`) | focus border, cursor band, active tab, selection `●`, running row |
| `key` | `Yellow` bold | a key's name in the footer, help and dialogs |
| `info` | `Cyan` | counts, durations, ages, the environment, file locations |
| `special` | `Magenta` bold | the logo, run ids, suite titles, headings |
| `pass` / `fail` / `skip` | `Green` / `Red` / `Yellow` | test status (rows, pills, counts, gauge segments) |
| `cursor` | the accent reversed when focused, `muted` bar when not | cursor row (full width) |

Tree: directories `Blue` bold with a blue folder glyph, suites bold with an aqua glyph, a
failing group bold `Red`. The footer's mode pill has one hue per mode (EXPLORER accent,
SOURCE/HELP cyan, OUTPUT green, HISTORY magenta, dialogs yellow, CANCEL/DELETE red).
A glyph never touches the text after it (`✓ 2`, `# smoke`): Nerd Font glyphs draw wider
than their cell and would cover the next character.

Chrome: `BorderType::Rounded` everywhere; no dashed rules; 1 column inner padding; titles
set into the top border; the focused pane has an `accent` border and a bold title, others
`muted`. Overflowing content gets a `Scrollbar` on the right border. Empty states are one
centred `dim` line with a key hint.

Glyphs (unicode / nerd): idle `·`, queued `◌`, running spinner `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`, pass `✓`,
fail `✗`, skip `↷`, not in viewed run `·` dim, selection `●`, chevrons `▸ ▾`, guides
`│ ├ └`, merge `⋈`, pin `⚑`, viewed `»`, environment `⬢`.

## Frame

```
row 0      header: ◆ robotrun project · N tests · M suites     ⬢ env chip     run state
rows 1..   body: layout mode (split | stacked | explorer | detail)
last row   footer: MODE pill · context keys …                     toast
```

## 1. Idle, no runs yet (split, 120×35)

```
 ◆ robotrun  demo · 11 tests · 3 suites          ⬢ .venv · RF 7.1.1 · project                    no runs yet
╭─ Explorer ─────────────────────────── 2 selected ─╮╭─ 1 Source ─ 2 Output ─ 3 History ──────────────────────────╮
│   · ▾ T01 Authentication                          ││ Demo › T01 Authentication · T01_Authentication.robot:7     │
│ ● · ├ T01-TC01 Valid Login                        ││ inherited tags  #demo  #authentication                     │
│   · ├ T01-TC02 Invalid Password                   ││                                                            │
│ ● · ├ T01-TC03 Account Locks After Three Attempts ││   7  T01-TC01 Valid Login                                  │
│   · └ T01-TC04 Session Expired                    ││   8      [Documentation]    A passing smoke test with …    │
│   · ▾ T02 Data Validation                         ││   9      [Tags]    smoke    regression                     │
│   · ├ T02-TC01 Required Fields Are Enforced       ││  10      Should Be Equal    welcome    welcome             │
│   …                                               ││                                                            │
╰─ run selected matching ───────────────────────────╯╰────────────────────────────────────────────────────────────╯
 EXPLORER  Space select  t run  r review  f filter  / search  e env  ? help
```

- Header right owns the run state; with no run it is a dim "no runs yet".
- Explorer title right: selection count (only when something is selected). Bottom
  border left: scope, then active filters (`tags: smoke AND NOT slow · search: login`).
- The cursor row is a full-width highlight; `●` only on selected rows; status column
  fixed at column 3, aligned for every depth.
- Source: meta line (suite path · file:line), then **only what the source does not show**:
  inherited tags, inherited setup/teardown. Documentation and explicit `[Tags]` are
  highlighted in the source itself (never repeated in the meta block).

## 2. Running (split)

```
 ◆ robotrun  demo · 11 tests · 3 suites        ⬢ .venv · RF 7.1.1     ⠹ ━━━━━━━━━╸──────── 6/11  ✓4 ✗1 ↷1  3.2s
╭─ Explorer ───────────────────── 11 selected ─╮╭─ 1 Source ─ 2 Output ─ 3 History ──────────── following ─╮
│ ● ✗ ▾ T01 Authentication               4/4    ││ ==============================================================│
│ ● ✓ ├ T01-TC01 Valid Login            0.01s   ││ Demo.T01 Authentication                                      │
│ ● ✗ ├ T01-TC02 Invalid Password       0.02s   ││ T01-TC01 Valid Login                                  | PASS | │
│ ● ✓ ├ T01-TC03 Account Locks …        0.01s   ││ T01-TC02 Invalid Password                             | FAIL | │
│ ● ↷ └ T01-TC04 Session Expired        0.00s   ││ …                                                            │
│ ● ⠹ ▾ T02 Data Validation              1/4    ││                                                              │
│ ● ✓ ├ T02-TC01 Required Fields …      0.30s   ││                                                              │
│ ●▐⠹ ├ T02-TC02 Email Addresses …              ││                                                              │
│ ● ◌ ├ T02-TC03 Literal * Question ?           ││                                                              │
╰─ run selected matching ──────────────────────╯╰──────────────────────────────────────────────────────────────╯
 OUTPUT  c cancel  j/k scroll  G follow  Tab explorer  ? help                               Running 11 tests…
```

- Header right: spinner, a gauge whose filled part is split pass/fail/skip by hue, done/
  planned, aggregate counts, elapsed. Nowhere else.
- Running row: accent `▐` marker at the status column's left, spinner glyph. Suites with
  a running child spin; suites aggregate the worst child status and a dim `done/total`.
- Planned but not yet run: `◌`. Tests outside the plan: dim `·` and faded name.
- Output: no counts in the title; only a small `following`/`paused` badge.

## 3. Finished with failures

```
 ◆ robotrun  demo · 11 tests · 3 suites        ⬢ .venv · RF 7.1.1               ✓8 ✗2 ↷1 · 4.1s   FAILED 
 …tree with ✓ ✗ ↷ and durations, failed suites red…
 EXPLORER  F rerun failed  H history  t run  r review  ? help         2 failed · F reruns failures · H history
```

- Verdict pill (`FAILED` red reverse, `PASSED` green reverse, `CANCELLED`/`ERROR` yellow/red)
  at the far right of the header. Toast names the next action.

## 4. Source with a result banner

```
╭─ 1 Source ─ 2 Output ─ 3 History ─────────────────────────────╮
│ Demo › T01 Authentication · T01_Authentication.robot:12       │
│ ✗ FAIL  0.02s  Expected 'denied' but got 'welcome'            │
│               (wrapped, at most 3 lines)                      │
│                                                               │
│  12  T01-TC02 Invalid Password                                │
│  13      [Tags]    smoke                                      │
│  14      Should Be Equal    ${result}    denied               │
╰───────────────────────────────────────────────────────────────╯
```

Highlight kinds, as an editor colorscheme draws Robot files: section headers bold
`Magenta`; test names bold `Blue`; settings (`[Tags]`, `[Setup]`) `Magenta`; keyword
calls `Cyan`; arguments `fg`; variables `Yellow`; comments `dim` italic; control words
(`FOR`, `IF`, `END` …) bold `Red`; continuation `...` `muted`; tags `Green` italic.
`tui.syntax_highlighting = false` renders plain `fg` text. The banner carries no key hint;
`Enter` (open the viewed run in History) is in the footer.

A suite row shows the whole suite: its title, path and counts, then every test's source
with line numbers, the viewed run's status glyph on each test's first line and its failure
or skip message under it. A directory row shows its counts and the failed tests.

## 5. History

```
╭─ 1 Source ─ 2 Output ─ 3 History ─────────────────────────── 5 runs ─╮
│ » ● ✗ FAILED   2m ago   ✓8 ✗2 ↷1   4.1s   selected matching · .venv  │
│   ● ✓ PASSED   1m ago   ✓2         0.9s   2 failed tests · .venv     │
│     ⋈ PASSED  just now  ✓10 ↷1     0.3s   merge of 2 · .venv       ⚑ │
│     ✗ FAILED   1h ago   ✓3 ✗1      1.2s   T01 Authentication · PATH  │
│     ! broken   3d ago   output.xml missing                           │
│──────────────────────────────────────────────────────────────────────│  (solid rule)
│ run-20261206-184803-0001 · merge of 2 (oldest first):                │
│   run-20261206-184540-0001, run-20261206-184720-0001                 │
│ T01 Authentication                                                   │
│   ✓ T01-TC01 Valid Login                                     0.01s   │
│   ✓ T01-TC02 Invalid Password                                0.02s   │
│     Re-executed test has been merged. …                              │
│ report  .robotrun/results/run-…/report.html   (o)                    │
│ log     .robotrun/results/run-…/log.html      (O)                    │
╰──────────────────────────────────────────────────────────────────────╯
 HISTORY  Enter view  Space mark  m merge  p pin  d delete  x failures  ? help
```

- Row: viewed `»` · merge mark `●` · glyph (`⋈` merged, status glyph otherwise) · verdict
  pill · time ago · mini counts · duration · scope label · environment · pin `⚑`.
- Detail: grouped by suite; `x` filters to failures; artifact paths at the bottom.
- Merge dialog (the review dialog for a merge plan):

```
            ╭─ Merge 2 runs with rebot ─────────────────────────────╮
            │ rebot merges in this order (later replaces earlier):  │
            │   1  run-20261206-184540-0001   ✓8 ✗2 ↷1   2m ago     │
            │   2  run-20261206-184720-0001   ✓2         1m ago     │
            │ python -m robot.rebot --merge --outputdir …           │
            │                                                       │
            │            Enter merge      Esc cancel                │
            ╰───────────────────────────────────────────────────────╯
```

- Delete confirm lists the directories that will be removed and names merged entries
  whose sources disappear; `y` deletes (never `Enter`, and not in the first 150 ms after the dialog opens), `n`/`Esc` keep; the list scrolls and the summary counts every run and pinned run.
- A run in progress is a `RUNNING` row without counts: it cannot be opened, merged or
  deleted until it ends.
- Other runs of the project in progress (another TUI's, or one left running) put a line
  on top of the pane: `2 other runs in progress  a attach`; while a reconnected run is
  live it says so first (`● Reconnected run: recorded here when it ends · …`, or
  *Watching a run another RobotRun records* when another RobotRun owns it). `a` opens *Runs in progress*,
  a modal listing each run's label and start time; `Enter` watches the chosen one here
  (`Command::AttachRun`), `Esc`/`q` close.

## 6. Environment picker

```
              ╭─ Environment ───────────────────────────────────────────╮
              │ › ven▏                                                  │
              │ Project                                                 │
              │ » .venv        ~/w/demo/.venv          3.12.3  RF 7.1.1 │
              │   venv         ~/w/demo/venv           3.11.9  no robot │
              │ pyenv                                                   │
              │   3.12.3       ~/.pyenv/versions/3.12.3  ⠹              │
              │ PATH                                                    │
              │   robot        robot                            RF 7.0.1│
              ╰─ Enter use · Ctrl+R rescan · Esc cancel ────────────────╯
```

- Fuzzy filter (subsequence, case-insensitive, matches name and path); groups keep the
  source order; current marked `»`; `no robot` dim but selectable (warning toast).
- Rows spin until their probe finishes; the modal never blocks.
- Empty state: "No virtual environments found in the project, $VIRTUAL_ENV, ~/.virtualenvs,
  pyenv, Poetry, Pipenv, conda or Hatch. Add directories to environments.search_paths."

## 6b. Run environment (`E`)

`E` from the explorer replaces the body with the run environment editor
(`ui/overrides.rs`): the two override layers of ADR 0003 D2, the one being edited in the
title (`Tab` switches *next run* / *every run*). Below 80 columns the title shows only
the layer; below 16 rows the two intro lines go.

```
╭─ Run environment ─────────────────────── changing  next run   every run  Tab ─╮
│ Next run: used by the next run you start (and its automatic reruns), then     │
│ cleared; never saved.                                                         │
│ ROBOT SETTINGS                                                                │
│   Which tests run                                                             │
│    Include tags            smoke                                   every run  │
│   Log and report                                                              │
│    Log level               default                                            │
│ ▌● Log title               Nightly                                 next run   │
│ ROBOT VARIABLES                                                               │
│  ● PASSWORD                ••••••                                  next run   │
│ ENVIRONMENT VARIABLES                                                         │
│    HOME                    /Users/me                               inherited  │
│ --logtitle The title of log.html.                                             │
│ next run: Nightly                                                             │
╰───────────────────────────────────────────────────────────────────────────────╯
 RUN ENV  Enter edit  Tab next run / every run  a add variable  Esc close  ? help
```

- Row: cursor `▌` · `●` when the layer being edited changes it · name · the value the
  run gets (sensitive names masked) · where it comes from (inherited, config, every run,
  next run, managed). The bottom line lists both layers' values for the cursor row.
- `Enter` opens a text field at the bottom (prefilled, lists as shell words, a secret
  empty and masked while typing); a refused value keeps it open with the reason in red.
- The settings are every option of `robot`, in groups (core's `robot_options`). Under the
  list: the option's name and what it does. An option RobotRun manages reads *set by
  RobotRun*, and `Enter` says why. A flag cycles on, off, not set.
- *Results folder* is the project's own (`Command::SetResultsDir`), whichever layer is edited.
- `/` filters the options and the variables, `o` only overridden rows, `x` resets the row in the
  layer, `u` unsets an environment variable, `C` clears the layer, `X` both.

## 7. Layout modes

- `split` (default ≥ 100 columns): explorer left `split`% wide.
- `stacked` (automatic below 100 columns unless the user picked a mode): explorer on top
  `split`% high, detail below.
- `explorer` / `detail`: one pane maximised; `z` zooms the focused pane and restores.
- Narrow 80×24 uses `stacked`; the header drops the suite count, then the chip reason,
  then shortens the chip to the env name; the footer drops lowest-priority keys first.

## 8. Footer and toasts

`MODE` pill (EXPLORER, SOURCE, OUTPUT, HISTORY, FILTERS, HELP, ENVIRONMENT, RUN ENV, ATTACH, REVIEW…), then
keys by priority until the width runs out, then the toast right-aligned. Info toasts
fade after 4 s; error toasts (start failures, plan errors, refresh/history/state failures)
stay until the next key and are red.

## 9. Help (`?`)

A centred card over the dimmed screen: a cheat sheet of what you do, grouped by task
(Run, Select and filter, Move, Output, Panes, History, Anywhere), in two columns from 100
columns up and one scrolling column below. Dialogs, the picker and text fields are left
out: their keys are always in the footer. Each row names the bindings it documents
(`ui/help.rs`), and a test checks every key against `ui/keymap.rs`.

## 10. Output

The console streams as Robot writes it, including the unfinished last line: Robot prints a
test's name when it starts and `| PASS |` only when it ends, so the running test's name
shows at the bottom with a spinner. Scrolling stops at the oldest line, as a terminal's
scrollback does; scrolled back, the view stays put while new lines arrive (`G` follows
again). Robot's closing `Output:/Log:/Report:` paths are drawn as links.

## 11. Monitor (`M`) and automatic reruns (`A`)

`M` opens monitor mode: the viewed run as a full-screen dashboard (`ui/monitor.rs`), as
the desktop app's monitor. The header and footer stay. Below the header:

```
 Running · 1 failure                                                        █▀▀▀ █  █
 6 of 11 tests · Whole project                                              ▀▀▀█ ▀▀▀█
 ⠹ T02-TC03 Literal * Question ?  1s  T02 Data Validation                   ▄▄▄█    █ %
 Passed 4    Failed 1    Skipped 1    Remaining 5    Elapsed 12s
 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━╸─────────────────────────────────────────

╭─ Tests 11 ────────────────────────────────╮╭─ Failures 1 ────────────────────────────╮
│ T01 Authentication     ■ ✗ ■ ▨   4/4 ✗ 1  ││ ✗ T01-TC02 Invalid Password       ~1.2s │
│ T02 Data Validation    ■ ■ ▣ □   2/4      ││                                         │
│ T03 System Integration □ □ □     0/3      ││                                         │
╰─ ■ pass  ✗ fail  ▨ skip  □ queued  … ─────╯╰─────────────────────────────────────────╯
╭─ Pace 30/min ─────────────────────────────╮╭─ Latest results ────────────────────────╮
```

- **Nothing moves during a run.** Cards are placed by the terminal's size and the planned
  tests, never by the results (`ui/monitor/layout.rs`); every number has a column as wide
  as the largest value it can take; the percentage is on the right, flush with the gauge's
  end, so 9 → 10 → 100 % pushes nothing. A test checks this from 38 × 12 to 220 × 60.
- The summary: the verdict, the scope or which automatic rerun it is, the test running now,
  the counts, elapsed time, tests per minute. Below 60 × 20 it is four rows with a plain
  percentage; narrow rows swap the names of the counts for their glyphs, then drop the
  least important. The gauge is full only when every test is done,
  and a failure is red at the point of the run where it happened.
- The map has one cell per planned test (every test before a run), a line per suite file
  with its numbers when that fits, one block otherwise. Each status has its own glyph, so
  it reads without color. What does not fit scrolls and follows the running test, whose
  cell blinks with the spinner clock.
- From 100 columns the cards sit in two columns (map, pace, slowest | failures, latest
  results); *Suites* replaces *Slowest* when the map had to drop the suites. Narrower, the
  map is on top and the cards below it, as many as are worth reading.
- In a list a long name is cut before the duration in the right column is. `~` marks a
  duration taken from when results arrived, until output.xml has the exact one.
- The pace stacks the tests finished per slice of time by status. A slice is a round length
  counted from the start, so bars already drawn stay; the times are when the TUI saw each
  status arrive (`app/monitor.rs`), so it exists for the session's own run only.

`Tab` / `Shift+Tab` go through the cards, `z` zooms one (then `Tab` reaches every card, also
those a small terminal leaves out). `j`/`k`, `PgUp`/`PgDn`, `g`/`G`, and `h`/`l` in the map
select a test; without a focused card the failures take the keys. One test is selected
whatever the card: a failure picked in the list is marked in the map, and stays selected
when newer results push it down. `Enter` opens it in the workspace with its source and
result. `r` reviews a run, `F` reruns failures, `c` cancels, `Esc` goes one step back. With
`tui.mouse` a click selects and the wheel moves.

`A` (anywhere, in the review and in the monitor) cycles the automatic reruns of failures:
off, 1, 2, 3 times (`Command::SetRerunFailed`, saved in the project state and shared with
the desktop app). The review dialog states the setting when it is on; while a rerun runs
the header shows `rerun 1/2` before the progress. A rerun starts in the batch that ends the
run before it, so only the end of the chain (after the merge of the reruns) rings or
notifies (`tui.notify`).
