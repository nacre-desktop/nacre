# Noctalia vs Nacre scoreboard

Living record of the head-to-head. Goal (owner, 2026-11-13): Nacre matches or
beats Noctalia on resource use. One row per measured set, newest last; cells are
**Noctalia / Nacre** medians over the row's runs. Harness and the one-command
runs: [`tools/bench/noctalia/README.md`](../../tools/bench/noctalia/README.md).
History and the original method: [N0300](noctalia-vs-nacre-benchmark-20261112.md).

## Rows

| Row | Runs N/Nc | Nacre | Noctalia | Idle CPU % | Idle niri CPU % | Idle wakeups/s | Interaction CPU % | Interaction stack CPU % | Interaction GPU % | PSS MiB | Unreclaimable MiB | GPU buffers MiB | PSS+GPU MiB | PSS+GPU after use MiB | Growth MiB | Launch s (shell ready, daemon already running) | Launcher first compositor commit ms | Launcher late frames | PPT idle W | PPT interaction W | Interaction energy J |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| N0300 desktop 2026-11-13 (baseline, prior harness) | 3/3 | 382f36de6 | v5.4.1 | 0.12 / 0.42 | n/a | 7.1 / 15.3 | 1.2 / 23.5 | n/a | host busy +9.9 / +2.9 pp | 119 / 127 | 63 / 68 | n/a | n/a | n/a | +3.7 / +31.4 | 0.219 / 0.113 | n/a | n/a | -0.05 / -0.25 | +0.58 / +0.45 | n/a |
| desktop smoke 2026-11-13 (`short`, one run each; indicative) | 1/1 | 5cb5e22a2 | v5.4.1 | 0.127 / 0.079 | 0.022 / 0.025 | 8.0 / 15.2 | 1.3 / 17.4 | 3.1 / 18.6 | 2.8 / 0.0 | 119 / 131 | 62 / 71 | 99 / 0 | 218 / 131 | n/a | +2.1 / +49.8 | 0.131 / 0.018 | 18 / 12 | 0 / 0 | +0.08 / -0.27 | +0.93 / +0.73 | n/a |
| dev-2 2026-11-13 (`short`, software rendering) | 2/2 | 26fd8a62e | v5.4.1 | 0.074 / 0.063 | 0.117 / 0.194 | 9.2 / 10.5 | 13.4 / 9.0 | 124.4 / 110.0 | n/a | 190 / 110 | 122 / 58 | n/a | n/a | n/a | +2.6 / +25.7 | 0.159 / 0.262 | 17 / 13 | 0 / 0 | n/a | n/a | n/a |
| desktop 2026-11-16, 3/3 `chunk` at f3997131c (Bead 285aede6) | 3/3 | f3997131c | v5.4.1 | 0.127 / 0.034 | 0.023 / 0.028 | 6.8 / 4.2 | 1.1 / 5.1 | 2.7 / 6.3 | 2.9 / 0.0 | 133 / 116 | 63 / 57 | 101 / 0 | 234 / 116 | 211 / 158 | +1.7 / +42.8 | 0.133 / 0.028 | 19 / 12 | 0 / 0 | -0.23 / -0.13 | +0.13 / -0.02 | +7.9 / -1.4 |
| desktop 2026-11-25 at 37939e8ae (Bead a797e500), with lease drop | 3/3 | 37939e8ae | v5.4.1 | 0.122 / 0.032 | 0.022 / 0.027 | 6.8 / 4.2 | 1.2 / 3.3 | 3.0 / 4.6 | 2.9 / 0.0 | 129 / 117 | 64 / 58 | 101 / 0 | 230 / 117 | 204 / 163 | +0.8 / +45.7 | 0.132 / 0.017 | 18 / 12 | 0 / 0 | +0.04 / -0.16 | +0.58 / -0.21 | +35 / -13 |
| desktop 2026-11-25 at a4c7a110b (Bead 4e25ba4b), warm parking | 3/3 | a4c7a110b | v5.4.1 | 0.122 / 0.030 | 0.022 / 0.026 | 6.8 / 4.2 | 1.2 / 3.2 | 3.0 / 4.5 | 2.9 / 0.0 | 129 / 113 | 64 / 58 | 101 / 0 | 230 / 113 | 204 / 162 | +0.8 / +50.1 | 0.132 / 0.018 | 18 / 12 | 0 / 0 | +0.04 / -0.27 | +0.58 / -0.19 | +35 / -12 |

Columns: CPU is % of one core. "Idle", "Interaction", PSS, unreclaimable and
GPU buffers are shell + daemon (Noctalia has no daemon). "Stack" adds the nested
niri and its labwc parent, which both shells drive identically. Idle wakeups
are voluntary + involuntary context switches per second. PSS, unreclaimable
(anon + shmem + swap) and GPU buffers (amdgpu fdinfo resident, not in PSS) are
taken at the end of the idle window; growth is PSS at the end of the arm minus
that. Launch is "shell ready (daemon already running)": shell start to its bar layer
listed by niri, with Nacre's daemon already answering (see the 2026-12-03 correction).
First frame is now called "first compositor commit": the IPC open call (client start
included) to the first frame niri composites after it, which is not visible content
(same correction). Late frames are animation gaps over 25 ms. PPT is package power above the arm's own
no-shell baseline. Rows before N0308 used one-tick CPU over the last idle
minute and host-global GPU busy; their columns are not comparable cell for cell.
PSS+GPU is the memory v0.1 row 73 gates (GL buffers are outside PSS): at the end
of idle, and "after use" at the end of the arm. Interaction energy is that PPT
over the interaction window, in joules; it is reported, not gated. The 11-16 row's
new cells come from re-summarizing its runs.

Panel open latency (first compositor commit ms, was "first frame"; late frames in
brackets; Noctalia / Nacre),
five opens per panel, each the one call that shell's key sends. Noctalia's
control center stands in for Nacre's dashboard and control panel; Nacre's session
(power menu) and clipboard are launcher routes:

| Row | Runs N/Nc | Nacre | Launcher | Dashboard | Control | Session | Clipboard |
| --- | --- | --- | --- | --- | --- | --- | --- |
| desktop 2026-11-16 at f3997131c | 3/3 | f3997131c | 19 / 12 (0 / 0) | 19 / 12 (0 / 0) | n/a | n/a | n/a |
| desktop 2026-11-25 at 37939e8ae | 3/3 | 37939e8ae | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) |
| desktop 2026-11-25 at a4c7a110b | 3/3 | a4c7a110b | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) | 18 / 12 (0 / 0) |

`summarize.py` prints both rows and the row 73 gate: Nacre at or under Noctalia on
idle CPU, idle wakeups, shell ready (daemon already running), PSS+GPU before and
after first use and every panel's first compositor commit (see the correction below for
what each one is). Interaction CPU (shell + daemon against Noctalia's whole
shell) is reported beside interaction energy, not gated (owner 2026-11-25: v0.1
takes only the minimal fixes for it). Nacre still uses more of it: 5.1, then 3.3 %
at f3997131c and 37939e8ae, against 1.2 %.

Row notes:

- **26fd8a62e** contains N0306 (lock-content PNG), N0307 (wallpaper pacing),
  N0227, NN0036 and N0236, whose Bead pin `a6fbc10f` predates Bead's B0254/B0255
  hot-path batch (`9f828aaa`); every row here is before that batch. Nacre does
  not set Bead's `warm_source_budget`, so all Nacre runs have warm panels off.
- **Desktop smoke**: the harness validation pair at 5cb5e22a2 (before N0305,
  N0306, N0307, N0227 and NN0036), one `short` run per arm, so read it for
  direction only.
- **dev-2**: llvmpipe for niri and Noctalia, pixman for labwc, CPU raster for
  Nacre; Noctalia pays its GL work in CPU there and maps llvmpipe into its PSS.
  The 60 s rest of `short` makes its growth "memory kept after first use". The
  shared host swapped (2.5 GiB host-wide swap-in during one Nacre arm, none in
  the measured trees); both Nacre runs still agree within 0.1 point on CPU.
  Nacre's launch was 0.016 s and 0.507 s (the slow one under that swap-in), so
  its median launch cell means nothing here. These runs used
  `nacre-ci/arch-nacre` plus in-job packages; the harness now uses
  `nacre-ci/arch-nacre-session`, which carries the same packages.
- **Desktop 2026-11-16** supersedes the pending 26fd8a62e `chunk` row (those
  arms never ran; the desktop gate blocked them). Run on the desktop TEST host
  (AMD iGPU, real power) as `host.sh desktop chunk nacre,noctalia,noctalia,nacre,nacre,noctalia`,
  staged from a dev-2 build of f3997131c with Bead `285aede6`, in a private
  nested session; all six arms ran once with no retry, swap 0 B, no host swap-in,
  and 3/3 arms per shell agree within a few percent. Since 26fd8a62e: Bead's
  B0254/B0255 hot-path batch and B0294, N0306 (lock-content PNG), N0321, N0325
  (recorder topic, off-thread fast ticks) and N0332 (daemon-topic diet). Against
  the desktop smoke (5cb5e22a2): interaction CPU 17.4 to 5.1 %, idle wakeups 15.2
  to 4.2/s, idle PSS 131 to 116 MiB, growth +49.8 to +42.8 MiB. Nacre now wins
  idle CPU, idle wakeups, idle memory and launch; it still loses interaction CPU
  (5.1 against 1.1 %; stack 6.3 against 2.7 %, Noctalia spends 2.9 % GPU, Nacre
  none) and memory growth. Top Nacre thread in the interaction window: shell
  `bead-worker` at 2.6 % of a core (about half of Nacre's total); no Nacre thread
  is above 0.02 % in the idle window. The 90 s after the cycles ("rest") stays
  above idle: shell 0.43 % and daemon 0.35 % against Noctalia's 0.13 %.
- **Desktop 2026-11-25** (v0.1 row 73 baseline): built natively on the desktop
  at 37939e8ae (Bead `a797e500`, Shell's dashboard lease drop be3d40187
  included), Mesa 26.3.1. Noctalia's kept v5.4.1 build loads libjxl 0.12 from
  `stage/noctalia/lib` (the host has 0.13). Noctalia arms 2, 3 and 6 of the
  ABBA set ran 00:28-01:11; its Nacre arms failed at the frame probe (the
  session call lacked the power menu's empty query) and were rerun 01:13-01:45
  as three Nacre arms; swap 0 B, no host swap-in; per shell the three runs'
  interaction CPU spans 7 % (Noctalia) and 2 % (Nacre).
  Against 11-16: interaction CPU 5.1 to 3.3 % (shell 2.5 %: `bead-worker`
  1.1, main 0.9, `nacre-link` 0.5; daemon 0.8 %), and the rest window is back at
  idle (daemon 0.35 to 0.014 %, shell 0.43 to 0.015 %): a closed dashboard no
  longer holds the `dashboard.system` sampler. Growth stays: daemon PSS +26.6
  MiB and shell +19.4 MiB from first use. All five panels open in 12 ms against
  18 ms. Noctalia's interaction draws +0.58 W over its no-shell baseline (35 J);
  Nacre's is within baseline noise.
- **Desktop 2026-11-25 at a4c7a110b**: N0231 warm parking (Bead B0392) and
  Shell's control-centre and sound lease drops on top of the row above; three
  Nacre arms 03:02-03:34 with `BEAD_WORKER_BUSY_MIN_PCT=0` (a few log lines a
  minute), the same three Noctalia arms. Panels stay parked (launcher 23 warm
  opens to 1 cold, dashboard 11 to 1; warm first content 18 ms against 42-55 ms
  cold), but interaction CPU only moves 3.27 to 3.21 %: a warm reopen still
  costs a Resume relayout and model jobs, and the bar's eager Luau animations
  (`bar.thread.fade`, title width) rebuild the whole bar every frame. Parked
  panels add 4.4 MiB of PSS.
- **GPU bar check** (not a row; one Nacre arm on the same stage with
  `BEAD_RENDERER=femtovg-gl`, so the bar draws through Bead's GL presenter on
  the AMD iGPU and panels stay on CPU): interaction CPU 3.30 against 3.21 %,
  shell main unchanged (0.85 against 0.83 %), but PSS+GPU 204 / 237 MiB before
  and after first use against 113 / 162 (Mesa: 37 MiB of GPU buffers and +37
  MiB PSS), so it would fail the memory gate against Noctalia's 204. The bar
  is mostly static; Nacre's CPU drawing is in panels and animations. GPU
  drawing is off the v0.1 table.

Pins: Noctalia v5.4.1 is `815aebe1cfd79c9a18197441eea92f0b275035fc` (built from
source in the row's stage); stock niri is the distribution package of the day
(`pins.json` and each run's `result.json` keep binary hashes).

## Correction 2026-12-03

Platform audited what each side of every row includes. The tables above keep their
old values; the corrected reading is here.

**CPU: ticks are now the value.** The gate summed each thread's `schedstat` as last
seen by a 1 Hz sampler, so a process or thread that exits between two samples is
lost. `utime + stime + cutime + cstime` (`cpu_pct_ticks`, in every `result.json`)
loses nothing; over 270 s its resolution is 0.004 % of a core. Noctalia spawns
nothing while idle, so its two values agree; Nacre's differ. Medians, % of a core,
Noctalia / Nacre, old value then ticks:

| Run | Idle CPU old | Idle CPU ticks | Interaction CPU old | Interaction CPU ticks |
| --- | --- | --- | --- | --- |
| f3997131c (11-16) | 0.127 / 0.034 | 0.126 / 0.044 | 1.1 / 5.1 | 1.15 / 5.73 |
| 37939e8ae (11-25) | 0.122 / 0.032 | 0.122 / 0.037 | 1.2 / 3.3 | 1.25 / 3.88 |
| a4c7a110b (11-25) | 0.122 / 0.030 | 0.122 / 0.041 | 1.2 / 3.2 | 1.25 / 3.53 |
| 66d962347, c036b6598, d8cec2944, 37fbed427, 040be83f8 (11-26 to 11-29) | 0.119 to 0.122 / 0.032 to 0.036 | 0.122 / 0.033 to 0.044 | 1.22 to 1.27 / 2.78 to 2.95 | 1.25 to 1.28 / 3.26 to 3.43 |
| e552a998e (12-02) | 0.120 / 0.140 | 0.122 / **0.259** | 1.27 / 2.64 | 1.26 / **3.02** |
| 02ecca71d (12-02), Nacre only, cold / warm | 0.137 / 0.049 | **0.248 / 0.148** | 2.63 / 2.65 | 3.07 / 3.07 |

The idle gate (Nacre at or under Noctalia, 270 s window) is **not met at e552a998e
and 02ecca71d**, warm or cold. The "0.049 % warm" reading was wrong: the samples
missed the update check's short processes. Runs through 040be83f8 (11-29) stay ahead
of Noctalia by ticks. What changed is 8a4e71921, which delays the daemon's first update
check to 90 s after it starts, so it now always falls inside the 30-300 s window. One
check costs about 0.28 CPU-s warm (checkupdates) and 0.58 CPU-s with the AUR query, and
repeats every 30 min, so a 270 s window weighs it about 6.7 times as much as a full
30 min cycle would (about 0.016 to 0.032 % of a core spread over 30 min;
derived, not measured). The gate's window is not changed. The old smoke, dev-2 and N0300
rows have no result files left to restate.

**Paired run, both shells on one main (2026-12-03, adc974716, 3/3 per cell, Nacre drew no
wallpaper, see below).** Same window as before for the first rows; the second is one
30 min cycle (window 30 to 1830 s, one update check in it), 1 arm per shell, more are
queued. Medians [range], Noctalia / Nacre. Wakeups are context switches from a 20 ms
sampler of every helper, so the old 1 Hz figures were low.

| Row | Idle CPU % (ticks) | Wakeups/s | Verdict |
| --- | --- | --- | --- |
| 270 s window, cold | 0.122 [0.118, 0.126] / 0.259 [0.259, 0.263] | 7.6 / 14.0 [12.5, 16.3] | **not met** |
| 270 s window, warm (AUR answer cached) | 0.122 / 0.155 [0.155, 0.155] | 7.6 / 9.2 [6.9, 10.8] | **not met** |
| 30 min cycle, warm | 0.119 / 0.056 | 6.8 / 5.0 | Nacre ahead (1 arm each) |

Interaction CPU (ticks) 1.26 / 2.92 [2.90, 2.97]. The 270 s row stays the defined gate
and stays not met; which row a claim rests on is the owner's decision. PSS+GPU MiB before
use 231.7 / 139.7 and after 208.4 / 166.3 in the cold arms.

**Idle wakeups.** The 1 Hz values have the same loss and no tick fallback, so Nacre's
5.66/s (warm, 02ecca71d) was a lower bound and never a pass against 6.68/s; the paired
run above measures them with the 20 ms sampler.

**Launch.** "Launch" is the shell only: Nacre's daemon, which answers 0.150 s after it
starts in the same runs (read by a 0.1 s poll plus a client start, so an upper bound), is
not included, while Noctalia's 0.122 s is its whole process. An earlier sum, "daemon +
shell 0.167 s", is withdrawn: it was the time the daemon answers, not a launch, because
nacre-shell does not wait for the daemon (its unit has no dependency on it; the daemon's
socket starts it on the shell's connection). Measured 2026-12-03 at adc974716 with the
clock started before the daemon exists (socket activation as the product does it, warm
page cache, no cache drops): the bar layer is listed by niri after 0.036 and 0.037 s for
Nacre (2 runs) and 0.122, 0.133 and 0.156 s for Noctalia (3 runs); the daemon answers at
0.163 s. This is a mapped layer, not necessarily with its data, so the cold-launch gate
row is **layer met, content open**: a capture arm with content defined in advance is the
next step. The shell-only 0.017 s stays as information.

**Wallpaper.** From e552a998e on, Nacre's arms drew no wallpaper, while Noctalia always
drew the fixture image; through 040be83f8 both drew it. From 30 November (693753863,
6d3247268) to eea6630f4 the daemon refused a wallpaper record without every role of
`reference-style.json`, which had gained four vivid roles: the harness hit that by
replacing the record's colours with `shell/palette.json`, which lacks them, and a real
desktop with a record from before 30 November lost its wallpaper after an upgrade (fixed by
eea6630f4). Fresh installs were not affected. Every Nacre bench row from e552a998e
and 02ecca71d on is "Nacre drew no wallpaper" (memory, CPU and the panels' pixels) until a
drawn pair says otherwise; the probe runs are listed next. The harness now merges the
colours and checks the wallpaper on screen, for both shells, before an arm counts.

Runs since 30 November that drew no wallpaper for Nacre, so do not reuse their figures
unlabelled (from the shell's COMMITTED lines; the rows above that name a build are the
bench arms): every bench arm (row73-e552a998e, idle-aur, idle-argv, warm-login,
updates-defer, the 2026-12-03 paired, cold-launch and open arms), the cadence run, every
first-open run, reveal-ab, b0458-ab, action-cost (b0439), every islands-* run, bar-ws,
pearl, slit-b, slit-hop, slit-plain and slit-trace. Runs that did draw one: smooth-all,
dash-ab, b0467, paint-split, the Strand runs (moves, opens, pss, stages, settle, glide,
video), idle-btop, chat-slit and video-ab. The gap and paint costs run the same code, over
another background; nothing was re-run to size the difference.

**First compositor commit.** The "first frame" columns are the first niri commit after
the open call by any surface. For Nacre it lands at about 11 ms for every panel, while
the panel's held first pose (opacity 0) is presented at about 21 to 26 ms and its first
moving frame at about 28 ms (niri log, 120 Hz). So 10.8 to 11.3 ms against Noctalia's
17.9 to 18.3 ms says nothing about visible latency for either shell. Not compared as
visible latency until a capture probe measures it.

**Memory.** Each side is its shell tree (plus Nacre's daemon); niri and labwc are not
included for either. Nacre's SHM surfaces are shared with niri, so PSS gives it half of
them; Noctalia's GL buffers are counted whole from fdinfo (and again in niri's).
Direction: favours Nacre, size unquantified. "After use" is taken 90 s after the last
input, when Nacre's daemon has dropped again (82 to 61 MiB in e552a998e's run 1). GL
libraries: Nacre maps them at the first Strand open, so they are in "after use" and not
in "before"; Noctalia maps them from launch. With niri included (e552a998e run 1,
end of idle): Noctalia 397.7 MiB, Nacre 275.9 MiB; shared buffers may then count twice.
Raw post-use growth stays the headline; smaps split it in a separate Strand run
(2026-12-03, e92031b87, three Strand opens, 130 s after the last, shell only): +39.1 MiB
PSS is +18.6 file-backed (GL libraries about 19.9, of which 3.3 are relocated dirty pages)
and +20.5 anon/dirty. The gate rows have no such split.

**Other harnesses.** Action-cost (b0439) reads the live tree's ticks with reaped children,
so it is not affected, and neither is the login measurement (699 to 395 ms, a 5 ms poll
plus perf following children). The reveal A/B's niri figure is not affected either (ticks
and schedstat agree within 0.01 of a point in all six runs re-read). The Strand per-move
CPU (LIVE against PREVIEW, B0459) reads the shell process and the video helper, without
reaped helpers or the daemon's palette work, so it is a lower bound and was not re-run.

## Rerun with the wallpaper drawn (2026-12-03 to 12-05)

Desktop rig, the fixture wallpaper checked on screen before an arm counts. Bench rows:
adc974716, 1920×1080 at 60 Hz, 3 arms per shell, medians [range], **Noctalia / Nacre**.
Strand rows: nested 2880×1800 at scale 1.5, 120 Hz, revision per row.

| Row | Noctalia | Nacre | Verdict |
| --- | --- | --- | --- |
| Idle CPU %, 270 s window, cold (ticks) | 0.122 | 0.256 | **not met** (recorded) |
| Idle CPU %, one 30 min cycle (30 to 1830 s, one update check) | 0.118 [0.118, 0.119] | 0.0505 [0.0489, 0.0561] | Nacre ahead |
| Idle wakeups/s, same cycle (20 ms sampler) | 6.8 | 5.83 [5.23, 5.84] | Nacre ahead |
| PSS+GPU MiB before use | 232.1 | 143.5 | Nacre lower |
| PSS+GPU MiB after use | 210.5 | 170.8 | Nacre lower |
| Cold launch: bar layer listed (clock before the daemon) | 0.121 s | 0.039 s | met |
| Cold launch: first pixel on screen | 161 ms | 62 ms | met |
| Cold launch: the bar's predefined content on screen | 182 [177, 193] ms | 237 [230, 250] ms | **not met** (recorded) |
| Cold launch: settled (no further change) | 250 [244, 254] ms | 237 [230, 250] ms | met |

Two of Noctalia's three cycle arms were pixel-checked (the third ran before the check).
Nacre's daemon answers 0.154 s after the clock starts. The rows marked "recorded" are kept
as measurements, not gates: v0.1 does not wait on beating Noctalia (the owner, relayed by the
coordinator 2026-12-05).

**Visible opens**, from a 60 Hz screen capture: the first captured frame with at least 10
changed sampled rows (120 px), in ms from the open call, 15 opens per panel per shell.
Frames are 16.7 ms apart, so a difference under one frame is a tie.

| Panel | Noctalia | Nacre |
| --- | --- | --- |
| control | 117.3 [116.4, 117.9] | 23.1 [22.4, 33.1] |
| dashboard | 117.2 [116.9, 117.9] | 45.8 [45.5, 46.3] |
| session | 165.5 [164.9, 181.2] | 77.6 [61.4, 78.2] |
| wallpaper (Strand) | 117.2 [116.7, 117.6] | 14.9 [14.3, 44.6] |
| launcher | 68.7 [21.2, 69.4] | 61.8 [45.4, 78.2] (tie) |
| clipboard | 69.0 [68.4, 69.1] | 77.5 [45.1, 78.1] (tie) |

**Strand opens** (e5cfc4605, entrance hold; uncaptured, from niri's commits):

| Case | n | first visible ms | held ms | max gap ms | opens with a gap > 12 ms |
| --- | --- | --- | --- | --- | --- |
| first ever, GL set up by an earlier pick | 7 | 36.0 [35.7, 40.7] | 115 [115, 145] | 18.9 [10.9, 44.9] | 6/7 |
| first ever, GL cold | 7 | 49.5 [48.7, 51.4] | 251.4 [251.2, 251.5] | 16.3 [14.8, 19.2] | 7/7 |
| warm, 3 s apart | 56 | 15.2 [14.7, 16.0] | 4.8 | 8.2 [8.1, 8.3] | 0/56 |
| after 130 s idle | 8 | 35.8 [35.4, 36.2] | 119 [35, 123] | 8.2 [8.1, 10.5] | 0/8 |

**Wallpaper changes with every panel closed** (e5cfc4605, the plain fade before Line to light; video decode is VAAPI):
still to still 12 changes, worst presented gap 9.8 [max 85.3] ms, 4/12 over 12 ms (the
shell's own fade 8.2 to 9.5 ms); still to video 8, 27.9 [145.8] ms, 8/8; video to still 8,
53.6 [54.9] ms, 8/8. Picks inside an open Strand (257 items, 10 picks): fade max gap 12.8
to 18.1 ms in 9 of 10, 30.7 ms once (still to video, 25.7 ms of main-thread wall time).

**Strand moves at 257 items**, 140 moves per revision, unprofiled: within 12 ms 2 / 5 / 3
for e5cfc4605 / e086fb5a6 / 441587caf; per-move stage CPU max median 13.2 / 11.9 / 11.8 ms;
worst frame interval 3481 / 57 / 827 ms. At 20 items nothing changed; a held key costs
about 19 ms stage CPU on all three.

**Waits over 100 ms with real photos** (257 items, 240 ordinary 1080p to 4K JPEG/PNG,
5 sessions per revision; cold = first open, warm = reopened after browsing everything):

| Revision | Phase | Moves | Frame gaps > 100 ms | Stage waits > 100 ms | Longest gap / stage |
| --- | --- | --- | --- | --- | --- |
| 2149657a5 (picks apply, moves don't) | cold | 180 | 2 | 0 | 1179 / 27 ms |
| 2149657a5 | warm | 120 (two sessions cut short, see below) | 1 | 1 (a pick) | 104 / 972 ms |
| e5cfc4605 (moves apply) | cold | 150 | 0 | 0 | 56 / 51 ms |
| e5cfc4605 | warm | 150 | 7 | 2 | 4768 / 4755 ms |

The shell's main thread sat in `do_epoll_wait` through these waits (sampled every 20 ms
from /proc); wallpaper-cache and wallpaper-prefetch were the busy threads. No user stack
was taken (it needs ptrace). The cold 1179 ms gap reads like a late wake-up from the
prefetch; not chased.

**Reopening Strand after a pick** (2149657a5): in the warm phase 10 of 12 reopens took
1.0 to 5.0 s (cold: 10 to 16 ms). The daemon's event loop was blocked writing
`current-selection-generation` in `activate_request`: fsync, or btrfs creating the
temporary file (both test hosts and the owner's laptop use btrfs). Fixed by 0682f1a1e (the
write leaves the loop, without fsync) and d981dae99 (catalogue thumbnails without fsync).
Acceptance, same sequence, 5 sessions: 59 of 60 reopens within 300 ms on 0682f1a1e
(warm median 3017 → 11 ms), 60 of 60 on d981dae99 (median 12, max 298 ms); 83 of 84 over
all runs of that code. The one miss (1011 ms) was the shell's main thread blocked writing
its own log line to a file on the same busy disk: a rig artefact, since live the shell's
stdout is a pipe to journald. The rig now pipes it the same way.

**Palette and record after a warm pick.** The new wallpaper is on screen about 0.2 s after
Return (median 185 cold, 228 warm), but the daemon's record and palette landed 9 to 24 s
later in the warm phase (cold: 0.85 s). Each selection helper waits seconds in fsync while
holding `palette-commit.lock`, and the next pick's helper queues on that lock. The fsyncs
are slow because the shell's display-raster disk cache writes about 5 GiB per 80 s warm
window while Strand is open: about 600 entries of 10 to 15 MB, each synced, the directory
swinging between 0 and 1.28 GiB over its 512 MiB cap. Fixed by a60c988b0 (the warm pass
stops at the cache budget) with 60146a0a6 (cache entries without fsync) and f1fbcd4a3 (a
reopen centres on the last pick). Same sequence, 5 sessions on 60146a0a6: the record and
palette land 286 ms after a warm pick (median; p90 363, max 592), the first frame 101 ms
after it (cold 92), the shell writes under 0.1 MiB per warm window (was 4.6 to 5.1 GiB), no
fsync takes over 500 ms, no pick re-picks the shown wallpaper, and 59 of 60 reopens come
back within 300 ms (one 737 ms with both main threads idle, unexplained). The cap alone
(a60c988b0, 2 sessions) gives the same. In the first Strand session (cold phase only, 5
sessions each) the first frame shows after 93 to 94 ms on both (max 104); the record and
palette land after 888 ms (p90 1170, max 1521) with the cap alone and 882 ms (p90 1393, max
3932) without the cache fsync, whose worst pick waited behind a 244 MiB writeback of the
about 300 MiB of cache data it leaves dirty. So 60146a0a6 is reverted and the cap stays
(coordinator, 2026-12-05); Bead pins B0483.

**Wallpaper changes on main** (d981dae99, Line to light 1.5 s; n = 16 per row; the shell's
own transition line):

| Setting | Kind | fps | max gap ms median [max] | fades with a gap > 12 ms | start ms | main thread before it |
| --- | --- | --- | --- | --- | --- | --- |
| every panel closed | still to still | 85.6 | 16.3 [16.4] | 16/16 | 41.9 | 43.9 ms (renderer setup) |
| every panel closed | still to video | 84.6 | 16.3 [17.4] | 16/16 | 41.7 | 44.1 ms |
| every panel closed | video to still | 85.6 | 16.3 [16.4] | 16/16 | 42.5 | 44.5 ms |
| pick in Strand | still to still | 83.1 | 16.2 [21.4] | 16/16 | 0.7 | none |
| pick in Strand | still to video | 82.8 | 24.2 [25.4] | 16/16 | 0.9 | none |
| pick in Strand | video to still | 83.1 | 21.2 [22.3] | 16/16 | 0.8 | none |

Frames render in 0.6 to 1.8 ms on the CPU side, yet the fade runs at about 85 fps on a
120 Hz output. The GPU is the limit: in an A/B on the same rig and build (Bead 780b0dcc,
frame trace on, 6 still-to-still fades each), Line to light's pass reads 8.35 ms per frame
on the GPU timer (the whole 120 Hz budget; about 128 frames per fade), while the plain fade
reads 1.53 ms and runs at the full rate (190 frames, gaps about 8.4 ms). The steady gap at
frame 4 lines up with the bar's first redraw from the palette tween. Bead's B0483 (Bead
c7051b5f, same look) halves the pass to 4.18 ms (p90 4.55, max 4.75): every fade then runs
at the full rate (189 to 190 frames), still to still and video to still keep their worst gap
at 8.4 to 8.6 ms (max 10.4), and still to video keeps a 13.6 to 16.9 ms gap in 4 of 10 fades,
at the video's first frames or the fade's end.

**Confirmation on main da4966bf9** (the 60146a0a6 revert and the B0483 pin; 2 sessions of the
pick sequence, 4 closed changes per kind): 24 of 24 reopens within 300 ms (max 19 ms); the
record and palette land 294 ms after a warm pick (p90 322, max 456) and 842 ms after a cold
one (max 1319); the first frame shows 91 ms (cold) and 100 ms (warm) after the pick; Line to
light runs at 190 frames per fade with a worst gap of 8.4 to 8.6 ms (max 9.4), 0 of 12 fades
over 12 ms.

**A new video starts after the fade** (828e7e9b6; 2 sessions, 12 closed changes per kind,
against 6 on da4966bf9): still to video and video to video have 0 of 12 fades with a gap over
12 ms (before: 1 of 6 and 2 of 6), still to still and video to still are unchanged, and the
video's first frame lands 134 to 137 ms after the fade's end in 24 of 24 (before: about 30 ms
before it, during the fade). Every video starts. The 0.12 s pause in the compositor's commits
before a video to still fade is unchanged (124 against 123 ms) and lies before the fade, not
in it.

**Strand steps** (da4966bf9, 257 real photos, frame trace; 20 single steps and one 2 s held
key). Each step presents about 63 frames that hold the 8.3 ms budget (p95 8.3 to 8.5 ms)
except its first interval (median 15.3 ms, one missed frame); the held key presents 213
frames with one 23.6 ms interval (frame 199). The panel draw costs about 0.4 ms of main
thread per frame, uploads 0.4 ms and prepare 0.3 ms per step, and the GPU 2.3 ms per frame.
The step's main-thread peak is a `model` stage of 7 to 10.5 ms (median 8.8). In the worker,
the build right after the key (15 to 16.6 ms) is mostly the bake (7.3 to 8.6 ms) with markup
2 to 3 ms; the build around frame 6 (8 to 10.6 ms) is markup 5.2 to 5.8 ms, computed 2.6 to
3.0 ms and view_ir about 1 ms, with the bake about 0.2 ms. Bead closed action-VM option A
(the coordinator, 2026-12-05); the step work is queued after v0.1 (SH-1205-7).

## Refresh on main 7d25e34b6 (2026-12-06)

Everything from 12-05 included (the cache cap, the peek wake, Both softer). The wallpaper is
checked on screen in every arm, and the shells' stdout now goes through a pipe as it does live
(journald), so Noctalia was measured again. Bench rows: 1920×1080 at 60 Hz, stock niri, medians
[range], **Noctalia / Nacre**, 3 arms per shell unless noted.

| Row | Noctalia | Nacre | Verdict |
| --- | --- | --- | --- |
| Idle CPU %, 270 s window, cold (ticks) | 0.118 [0.115, 0.122] | 0.259 [0.248, 0.274] | **not met** (recorded) |
| Idle CPU %, 270 s window, warm | (as cold) | 0.148 [0.144, 0.152] | **not met** (recorded) |
| Idle CPU %, one 30 min cycle | 0.120 (1 arm) | 0.0555 [0.0500, 0.0583] | Nacre ahead |
| Idle wakeups/s, same cycle | 6.82 (1 arm) | 4.93 [4.55, 5.79] | Nacre ahead |
| Interaction CPU % (ticks) | 1.30 | 3.07 | Noctalia lower |
| PSS+GPU MiB before use | 231.7 | 142.1 | Nacre lower |
| PSS+GPU MiB after use | 209.5 | 171.1 | Nacre lower |

Visible opens (60 Hz capture, ms from the open call, 15 opens per panel per shell): control
116.9 / 23.2, dashboard 116.9 / 45.6, session 165.5 / 77.5, wallpaper 117.3 / 15.0; launcher
68.6 / 61.5 and clipboard 68.8 / 77.4 are within one frame (ties). Unchanged from 12-03.

Strand (nested 2880×1800 at 1.5, 120 Hz, 257 real photos):

| Case | n | first visible ms | held ms | Strand's worst interval ms | opens with an interval > 12 ms | at frame |
| --- | --- | --- | --- | --- | --- | --- |
| first open of a session | 4 | 35.7 [35.5, 35.8] | 303 [300, 310] (deadline) | 18.7 [16.1, 21.5] | 4/4 | 2 to 6 |
| warm, 3 s apart | 32 | 15.2 [14.0, 16.6] | 6.1 | 12.6 [8.2, 37.1] | 20/32 | mostly 6 to 7 |
| after 130 s idle | 8 | 41.4 [38.3, 44.6] | 43 | 16.4 [14.5, 18.6] | 8/8 | 12 |

The intervals are the Strand surface's own (its STRAND_FRAMES open line). niri's commit gaps
over every surface read lower (warm 8.2 ms median, 4/32 over 12 ms; idle 14.7 ms), because
another surface's commit can fill a frame that Strand repeats; they were the figures in this
row first (corrected 2026-12-06).

Moves (warm library, 1.2 s apart, 70 moves): 8 of 70 within 12 ms; worst interval median 14.4,
p95 17.5, worst 25.4 ms; per-move stage CPU max median 5.9 ms (worst 16.8). The rows above for
e5cfc4605 used 20 items or a noise library, so they compare only in kind.

Line to light (8 per kind): with every panel closed, still to still, still to video, video to
video and video to still all run at 190 frames with a worst gap of 8.4 to 8.5 ms (max 10.5),
0 of 32 over 12 ms, and a new video starts 132 to 134 ms after the fade. Picks inside an open
Strand still miss: still to still 4/8 (max 15.8 ms, mostly frame 17), still to video 4/8 (max
19.3), video to still 8/8 (max 18.8, all at frame 2); about 188 frames per fade.

## Where Nacre still loses

Ranked by size, from the rows above and a `perf` profile of the interaction
window (dev-2, 26fd8a62e, `BENCH_PERF=1`; shares are of all shell + daemon
samples). Where Nacre already wins: shell + daemon memory before first use
(131 MiB PSS with no GPU buffers against Noctalia's 119 MiB PSS plus 99 MiB of
GPU buffers on the desktop), idle CPU, launcher open (first frame 12-13 ms
against 17-18 ms, no late frames) and package power (within noise).

1. **Interaction CPU on real hardware.** Desktop 2026-11-16 (f3997131c): 5.1 %
   of a core against 1.1 %, shell `bead-worker` thread 2.6 % (down from 17.4 %
   at the smoke, before N0306 and Bead's batch; the profile below is the older
   26fd8a62e one). Noctalia renders on the GPU: +2.9 % GPU, niri 1.4 % against
   1.0 %. At 26fd8a62e about a third of it is the daemon re-rendering the
   lock-screen dashboard image while notifications arrive, in `nacre-helper`
   `tokio-rt-worker` threads: `image_paint::composite` 15.9 %,
   `orient_decoder::resample::pass_region` 8.8 %, `image_paint::paste`,
   `rounded_mask` and `polygon` 5.9 %, HarfBuzz text about 3 %,
   `lock_dashboard::render` 1.4 %, `fdeflate` 0.9 % (N0306 already removed most
   of the PNG cost). The shell main thread is about 23 %: Luau
   (`luau_execute` 2.8 %, GC `luaM_freegco_` 1.3 %, `mlua` table iteration
   1.2 %) and view building and layout (`bead_ui::layout::ViewSpec::from_raw::build`
   1.1 %, taffy flexbox 1.1 %, `Props::get` 0.9 %, `TreeCache::prepare` 0.8 %,
   `FrameDamage::update` 0.7 %), which is what Bead's B0254/B0255 batch targets.
   The shell's `nacre-link` thread (daemon link: `serde_json::Value::clone`,
   framing deserialize) is 3.5 % and daemon-side JSON serialization 1.4 %.
2. **CPU does not return to idle after first use** (still true at f3997131c:
   rest 0.43 % shell, 0.35 % daemon against 0.13 %; figures below are 26fd8a62e). In the minute after the
   interaction the shell uses 0.95 % and the daemon 0.31 % (idle before: 0.018
   and 0.046 %): shell main thread 0.54 %, its `nacre-link` thread 0.40 %,
   daemon main thread 0.23 % at 17-18 wakeups/s. N0300 saw the same over 19
   minutes. Noctalia is back at 0.076 % at once.
3. **Memory kept after first use.** Shell PSS 59.6 → 84.5 MiB and
   unreclaimable 36 → 60 MiB after the first panel opens, kept to the end
   (dev-2; desktop smoke +49.8 MiB at 5cb5e22a2). Noctalia grows 2-3 MiB.
4. **Idle wakeups** (no longer a loss on the desktop at f3997131c: 4.2 against
   6.8 per second). Earlier: 10.5 against 9.2 per second (dev-2; 15.2 against 8.0 on
   the desktop smoke, before N0305): daemon main thread 4.1/s,
   `nacre-offload` 2.1/s, a shell `blocking-1` thread on a 500 ms timer 2.0/s.
   Idle CPU is still lower than Noctalia's.
5. **Dashboard open stalls: mostly a harness artifact, with a Bead residue
   (N0331).** The rows above show 2-3 of 5 Nacre dashboard opens with one
   54-97 ms gap between composited frames. Shell's capture
   (`~/.local/share/nacre/ai/lead/shell-allhands/dash-gap-evidence/`) shows the
   slide itself commits every 16.0 ± 0.3 ms. The 54-57 ms gaps are the
   dashboard's 2 s system-gauge re-stage, drawn within 100 ms after the slide's
   last frame, which the probe's 100 ms burst rule merged into the open. The
   3.03 s probe period drifts that phase, hence "2-3 of 5". In Shell's capture
   the 90 ms gap on the first (cold) open is the slide's terminal pose waiting
   for that next redraw. Since N0331 the harness opens the dashboard with one
   call, as Super+O does, and a gap over 25 ms after the 360 ms motion ends the
   burst. The rows above predate that, and the matrix was not re-run. What
   remains is Bead's, sent to the Bead lead: the late cold-open terminal pose
   and a 36 ms wait for the first frame callback on warm opens, which niri's
   frames do not show. The launcher and Noctalia's control center have no
   gaps.

## Method (N0308)

Review of N0300 (the baseline row): careful about isolation and provenance,
but its headline compared different things. "Interaction CPU 1.2 % vs 23.5 %"
set a CPU-raster shell plus a daemon against a GL shell, without the compositor
work each shell causes, and its idle CPU had one-tick resolution (0.017 % of a
core, so 0.117 % was exactly 7 ticks in every run). Package power, the one
renderer-neutral number, had Nacre lower and sat in the small print. What the
harness does now:

| Change | Why |
| --- | --- |
| niri and labwc trees sampled per arm; "stack" CPU = shell + daemon + niri + labwc | A CPU-raster shell's SHM buffers make niri upload textures on the CPU; a dmabuf shell's don't. Same compositors and config in both arms, so their difference is shell-caused. |
| CPU from per-thread `schedstat` (ns) over the whole idle window (570 s); ticks since 2026-12-03 for every claimed value | N0300's ticks over 60 s could not resolve the idle numbers it published; `cpu_pct_ticks` keeps the old method for cross-checks. |
| Per-thread CPU and wakeups, named by tree, process and thread | Turns "daemon 11.8 %" into a thread the owners can act on. Context switches stay a wakeup proxy, not timer wakeups. |
| GPU time and GPU buffer memory per tree from amdgpu `fdinfo` (desktop) | A GL shell's textures and swapchain are outside PSS; Nacre's SHM buffers are inside it. Memory is only comparable with both. |
| Frame probe: niri runs with `WAYLAND_DEBUG=client`, so each composited frame is a timestamped commit to labwc | Open-to-first-frame latency and animation gaps, identical for both shells; replaces the 100 ms-polled "layer listed" proxy. |
| Fixture: the `pactl subscribe` stand-in sleeps in-process | N0300's `tail -F` child woke once a second inside Nacre's measured tree only. |
| Private runtime dir under `/tmp` | Sockets need paths under 108 bytes, as in `/run/user/UID`; the desktop's long task path disabled Noctalia's dmenu socket. |
| Lock chunks release for 2 s every 450 s; a lost boundary or a failed memory gate retries the arm | Queued jobs get the shared desktop lock; no stitched windows. |

Still not measured: a matched-features arm (Nacre with the daemon producers
Noctalia lacks turned off needs a product switch); timer wakeups (`perf sched`);
idle growth over an hour; audible notification sounds (the private PipeWire has
no sink link, so Noctalia's sound streams time out). Noctalia clones its plugin
index from GitHub at startup (before the idle window), a product default kept as
is. Both shells see the same fake machine (two sinks, one source, a battery, one
Bluetooth adapter) and a static 1920x1080 wallpaper.
