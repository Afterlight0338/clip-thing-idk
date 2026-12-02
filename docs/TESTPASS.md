# clip-thing-idk Testpass Report

Date: 2026-12-02 04:12 to 04:27 (+08)
Runner script: `scripts/testpass.sh`
Binary tested: `/home/afterlight/clip-thing-idk/target/release/clip-thing-idk` (built from shared target dir inside `nix-shell`)
Artifacts directory: `/tmp/claude-1000/clip-testpass/` (all `.mp4` files deleted immediately after probing and frame extraction; 68 PNG frames, 17 thumbnails, 17 `.txt` sidecars, `gui_screenshot.png`, logs, and `projects/roundtrip.json` retained, 52 MiB total).

## Summary

- **Matrix automated checks:** 17 / 17 PASS (h264 video, aac audio, expected resolution, non-silent audio `mean_volume > -50 dB`, non-empty `.png` thumbnail, non-empty `.txt` title line, duration within tolerance, project round-trip exact match).
- **GUI screenshot self-check:** PASS (`gui_screenshot.png`, 936x1036, self-closed cleanly).
- **Export speed:** 67.2 to 144.9 fps across all 17 runs (median 101.0 fps, average 101.5 fps; 15s vertical clip exports in 9.8 to 19.2 s wall time).
- **Bugs discovered via log analysis, frame inspection, and edge-case repro:** 10 bugs (3 High, 5 Medium, 2 Low) documented below with exact repro commands and root-cause pointers.

## Matrix Results

Card durations from `src/cards.rs`: `solo_ranked` uses `2.6s` intro + `3.6s` outro (`6.2s` cards); `versus_ranked` uses `3.0s` intro + `4.2s` outro (`7.2s` cards).

| ID | Case | Expected Res / Dur | Got Res / Dur | Codecs / Mean dB | Thumb / Txt | Export FPS (Wall) | Sim Match | Status |
|---|---|---|---|---|---|---|---|---|
| `01_t1_nomod_15v` | TESTSET #1 `+Danshi` (NM sliders) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.20s (gp 15.00s) | h264 + aac / -10.7 dB | yes (1080x1920) / yes | 99.5 fps (13.58s) | `false` | PASS |
| `02_t2a_hdnc_15v` | TESTSET #2a `SHIORI` (HDNC 1.5x) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 18.70s (gp 12.50s, map 18.80s) | h264 + aac / -14.6 dB | yes (1080x1920) / yes | 120.7 fps (9.77s) | `false` | PASS (short gp, see Bug #4) |
| `03_t2b_hdhr_15v` | TESTSET #2b `Save Me` (HDHR) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.36s (gp 15.16s) | h264 + aac / -15.3 dB | yes (1080x1920) / yes | 70.7 fps (19.18s) | `false` | PASS (post-fail seg, see Bug #1) |
| `04_t3_hd_15v` | TESTSET #3 `Children` (HD FC) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.34s (gp 15.14s) | h264 + aac / -14.5 dB | yes (1080x1920) / yes | 108.2 fps (12.49s) | `true` | PASS |
| `05_t4_choke_15v` | TESTSET #4 `Undertale Boss Themes` (HR 1x) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.20s (gp 15.00s) | h264 + aac / -17.8 dB | yes (1080x1920) / yes | 95.6 fps (15.11s) | `false` | PASS |
| `06_t5_lazer_export_15v` | TESTSET #5 `Looping the Rooms` (lazer export EZFR) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.39s (gp 15.19s) | h264 + aac / -14.6 dB | yes (1080x1920) / yes | 136.6 fps (10.00s) | `true` | PASS |
| `07_t6a_1v1solo_15v` | TESTSET #6a `Songs Compilation` (WhiteCat HD) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.15s (gp 14.95s) | h264 + aac / -14.3 dB | yes (1080x1920) / yes | 90.2 fps (14.96s) | `true` | PASS |
| `08_t1_nomod_30h` | TESTSET #1 `+Danshi` (NM) `--length 30 --horizontal` | 1920x1080 / 32.0..41.0s | 1920x1080 / 36.20s (gp 30.00s) | h264 + aac / -10.7 dB | yes (1280x720) / yes | 132.7 fps (17.03s) | `false` | PASS |
| `09_t2b_hdhr_30h` | TESTSET #2b `Save Me` (HDHR) `--length 30 --horizontal` | 1920x1080 / 32.0..41.0s | 1920x1080 / 36.20s (gp 30.00s) | h264 + aac / -15.1 dB | yes (1280x720) / yes | 67.2 fps (33.38s) | `false` | PASS (post-fail seg, see Bug #1) |
| `10_t3_hd_60v` | TESTSET #3 `Children` (HD FC) `--length 60` | 1080x1920 / 61.0..72.0s | 1080x1920 / 63.75s (gp 57.55s) | h264 + aac / -12.9 dB | yes (1080x1920) / yes | 122.9 fps (31.87s) | `true` | PASS |
| `11_t2a_hdnc_fullv` | TESTSET #2a `SHIORI` (HDNC, shortest map) `--length full` | 1080x1920 / 58.0..72.0s | 1080x1920 / 66.46s (gp 60.26s, map 90.40s) | h264 + aac / -15.2 dB | yes (1080x1920) / yes | 144.9 fps (28.00s) | `false` | PASS (post-fail tail, see Bug #1) |
| `12_1v1_overlay_15v` | TESTSET #6 1v1 `WhiteCat` vs `MeramiCat` overlay vertical `--length 15` | 1080x1920 / 18.5..26.5s | 1080x1920 / 22.15s (gp 14.95s) | h264 + aac / -15.2 dB | yes (1080x1920) / yes | 76.9 fps (18.46s) | `true` | PASS |
| `13_1v1_split_15h` | TESTSET #6 1v1 `WhiteCat` vs `MeramiCat` `--split --horizontal --length 15` | 1920x1080 / 18.5..26.5s | 1920x1080 / 22.15s (gp 14.95s) | h264 + aac / -15.2 dB | yes (1280x720) / yes | 81.7 fps (17.31s) | `true` | PASS (visual defects, see Bug #3) |
| `14_lazer_realm_15v` | Lazer realm hash replay `Crimsonic dimension` (HD FC) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.01s (gp 14.81s) | h264 + aac / -15.5 dB | yes (1080x1920) / yes | 74.3 fps (18.05s) | `true` | PASS |
| `15_dt_hddt_15v` | Pure DT `bbydoll` (HDDT 1.5x, non-NC) `--length 15` | 1080x1920 / 18.0..25.0s | 1080x1920 / 18.90s (gp 12.70s, map 19.00s) | h264 + aac / -14.2 dB | yes (1080x1920) / yes | 105.4 fps (11.18s) | `true` | PASS (short gp, see Bug #4) |
| `16_proj_save_15v` | Project round-trip save (`+Danshi` `--length 15 --save roundtrip.json`) | 1080x1920 / 18.0..25.0s | 1080x1920 / 21.20s (gp 15.00s) | h264 + aac / -10.7 dB | yes (1080x1920) / yes | 117.0 fps (11.52s) | `false` | PASS |
| `17_proj_load_15v` | Project round-trip load (`--project roundtrip.json`) | 1080x1920 / match `21.20s` | 1080x1920 / 21.20s (diff `0.00s`) | h264 + aac / -10.7 dB | yes (1080x1920) / yes | 101.0 fps (13.26s) | `false` | PASS |

### Exact Commands Used

All commands were executed via `scripts/testpass.sh` inside `nix-shell` with `BIN=/home/afterlight/clip-thing-idk/target/release/clip-thing-idk`:

- `01_t1_nomod_15v`: `$BIN --export "/home/afterlight/replay/Afterlight_1441 - Reol - +Danshi [neonat's Hard] (2020-06-22 03.51.15) [osu!].osr" --length 15 --out <dir>`
- `02_t2a_hdnc_15v`: `$BIN --export "/mnt/useless/osu!/Replays/RyoYamada - ClariS - SHIORI -TV size mix- [Apex] (2025-07-03) Osu.osr" --length 15 --out <dir>`
- `03_t2b_hdhr_15v`: `$BIN --export "/mnt/useless/osu!/Replays/RyoYamada - Avenged Sevenfold - Save Me [Nightmare] (2025-08-10) Osu.osr" --length 15 --out <dir>`
- `04_t3_hd_15v`: `$BIN --export "/mnt/useless/osu!/Replays/RyoYamada - Rameses B - Children [Nostalgia] (2026-04-11) Osu.osr" --length 15 --out <dir>`
- `05_t4_choke_15v`: `$BIN --export "/home/afterlight/replay/Afterlight_1441 - toby fox - Undertale Boss Themes [You must be new here, play me!] (2020-02-22 02.38.53) [osu!].osr" --length 15 --out <dir>`
- `06_t5_lazer_export_15v`: `$BIN --export "/home/afterlight/.local/share/osu/exports/RyoYamada playing rusino - Looping the Rooms feat. Hatsune Miku (Ryuusei Aika) [Endless Xtra] (2026-11-03_22-01).osr" --length 15 --out <dir>`
- `07_t6a_1v1solo_15v`: `$BIN --export "/home/afterlight/replay/WhiteCat - Foreground Eclipse - Songs Compilation [I Won't Say -Farewell-; Someday, We'll Meet Again] (2020-02-01 15.30.36) [osu!].osr" --length 15 --out <dir>`
- `08_t1_nomod_30h`: `$BIN --export "<T1 +Danshi>" --length 30 --horizontal --out <dir>`
- `09_t2b_hdhr_30h`: `$BIN --export "<T2b Save Me>" --length 30 --horizontal --out <dir>`
- `10_t3_hd_60v`: `$BIN --export "<T3 Children>" --length 60 --out <dir>`
- `11_t2a_hdnc_fullv`: `$BIN --export "<T2a SHIORI>" --length full --out <dir>`
- `12_1v1_overlay_15v`: `$BIN --export "<T6a WhiteCat>" --versus "<T6b MeramiCat>" --length 15 --out <dir>`
- `13_1v1_split_15h`: `$BIN --export "<T6a WhiteCat>" --versus "<T6b MeramiCat>" --split --horizontal --length 15 --out <dir>`
- `14_lazer_realm_15v`: `$BIN --export "/home/afterlight/.local/share/osu/files/3/3b/3b184b09af6abf3be8e76180df1d3bfaefe669b1d9a330da2c2b03612c05f758" --length 15 --out <dir>`
- `15_dt_hddt_15v`: `$BIN --export "/mnt/useless/osu!/Replays/RyoYamada - Aziya - bbydoll (nightcore & cut ver.) [extra] (2025-10-25) Osu.osr" --length 15 --out <dir>`
- `16_proj_save_15v`: `$BIN --export "<T1 +Danshi>" --length 15 --save /tmp/claude-1000/clip-testpass/projects/roundtrip.json --out <dir>`
- `17_proj_load_15v`: `$BIN --project /tmp/claude-1000/clip-testpass/projects/roundtrip.json --out <dir>`
- GUI self-check: `CLIP_SCREENSHOT=/tmp/claude-1000/clip-testpass/gui_screenshot.png CLIP_OPEN="<T1 +Danshi>" CLIP_SEEK=6000 $BIN`

## DT / NC Speed and Pitch Verification

- **Playback speed (1.5x):**
  - `02_t2a_hdnc_15v` (HDNC): 2 segments spanning `18.80s` of map time rendered into `12.50s` of gameplay video (`18.80 / 1.5 = 12.53s`), plus `6.20s` cards = `18.70s` total.
  - `11_t2a_hdnc_fullv` (HDNC full): 1 segment spanning `90.40s` of map time (`0.0s..90.4s`) rendered into `60.26s` of gameplay video (`90.40 / 1.5 = 60.27s`), plus `6.20s` cards = `66.46s` total.
  - `15_dt_hddt_15v` (HDDT): 2 segments spanning `19.00s` of map time rendered into `12.70s` of gameplay video (`19.00 / 1.5 = 12.67s`), plus `6.20s` cards = `18.90s` total.
- **Pitch sanity (listen-free spectral centroid check + filter inspection):**
  - `02_t2a_hdnc_15v` (NC): exported gameplay centroid `2760.3 Hz` vs original mp3 `2169.4 Hz` (**ratio 1.27**, pitch raised via `asetrate` in `src/audio.rs:238`).
  - `11_t2a_hdnc_fullv` (NC): exported gameplay centroid `2777.6 Hz` vs original mp3 `2390.3 Hz` (**ratio 1.16**, pitch raised).
  - `15_dt_hddt_15v` (DT): exported gameplay centroid `1927.2 Hz` vs original mp3 `1825.2 Hz` (**ratio 1.06**, pitch preserved via `atempo` in `src/audio.rs:241`; slight positive shift expected from mixed hitsounds).

## Project Round-Trip Verification

- `16_proj_save_15v` produced `21.20s` (1272 frames, `-10.7 dB`).
- `17_proj_load_15v` loading `/tmp/claude-1000/clip-testpass/projects/roundtrip.json` produced `21.20s` (exact `0.00s` difference, `-10.7 dB`).
- Extracted gameplay frames `16_proj_save_15v_02_gameplay1.png` and `17_proj_load_15v_02_gameplay1.png` were visually inspected and are identical.

## Visual Inspection Notes

Inspected 21 PNGs (intro, gameplay, outro frames, thumbnails, and the GUI screenshot):

- **What looked good:**
  - Intro and outro cards (both 1080x1920 vertical and 1920x1080 horizontal, solo and 1v1) have clean typography, proper aspect framing, crisp backgrounds, and no clipping or blank frames.
  - HardRock vertical flip (`03_t2b_hdhr_15v`, `05_t4_choke_15v`, `09_t2b_hdhr_30h`) aligns cursor and hit objects accurately during active replay windows.
  - Hidden fade-out (`04_t3_hd_15v`, `10_t3_hd_60v`, `14_lazer_realm_15v`) suppresses approach circles and fades circles smoothly with accurate cursor tracking.
  - Lazer export (`06_t5_lazer_export_15v`) correctly parses lazer-only mods (`+EZFR`) and tracks cursor onto circles.
  - 1v1 overlay vertical (`12_1v1_overlay_15v`) renders both cursors in sync on the playfield with a readable top tournament score-difference bar.
  - GUI screenshot (`gui_screenshot.png`, 936x1036) renders the replay library (including `[lazer]` entries), pillar-boxed vertical preview, inspector with judgment mismatch warning, and timeline with highlight segments cleanly.
  - Note on missing `%` after gameplay accuracy (`97.19`): checked `src/render.rs:519` (`skin_text`), which intentionally skips missing or 1x1-blanked skin punctuation (`score-percent.png`) just like osu! does for the active stable skin.

---

## Numbered Bug List

### 1. [HIGH] Director picks highlight segments past the end of failed/partial replays (frozen cursor, dead footage)
- **Observed:** On failed/partial replays whose frames stop before the end of the beatmap, `director` still builds segments up to `map.end_time()`.
  - `Save Me [Nightmare]` (`last_t = 162.6s`, map ends `652.0s`): `03_t2b_hdhr_15v` picked `segment 629.9s..638.1s peak` (467 s after replay end), and `09_t2b_hdhr_30h` picked `segment 628.0s..639.3s peak`. Visual check of `03_t2b_hdhr_15v_03_gameplay2.png` confirms a frozen cursor, `0x` combo, and unclicked notes flying past under the `"hardest part"` caption.
  - `SHIORI -TV size mix- [Apex]` (`last_t = 75.4s`, map ends `87.7s`): `11_t2a_hdnc_fullv` picked `segment 0.0s..90.4s full` (~10 s of video past replay end), and `02_t2a_hdnc_15v` picked `segment 67.6s..77.8s choke` (2.4 s past replay end).
- **Repro:**
  ```sh
  nix-shell --run '/home/afterlight/clip-thing-idk/target/release/clip-thing-idk --export "/mnt/useless/osu!/Replays/RyoYamada - Avenged Sevenfold - Save Me [Nightmare] (2025-08-10) Osu.osr" --length 15 --out /tmp/repro_bug1'
  ```
  Stderr prints `segment 629.9s..638.1s peak` despite the replay ending at `162.6s`.
- **Likely cause / file:** `src/director.rs:40-46` (`play_bounds(map)`) uses `map.end_time()` without clamping to the replay's actual end time (`sim.stats.last()` / `replay.frames.last()`).

### 2. [HIGH] CLI flag order bug: passing `--out <dir>` before `--horizontal` exports at 1080x1920 instead of 1920x1080
- **Observed:** Running `--export ... --length 5 --out <dir> --horizontal` outputs a `1080x1920` vertical video instead of `1920x1080`.
- **Repro:**
  ```sh
  nix-shell --run '/home/afterlight/clip-thing-idk/target/release/clip-thing-idk --export "/home/afterlight/replay/Afterlight_1441 - Reol - +Danshi [neonat'\''s Hard] (2020-06-22 03.51.15) [osu!].osr" --length 5 --out /tmp/repro_bug2 --horizontal'
  ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0:s=x /tmp/repro_bug2/*.mp4
  # prints: 1080x1920
  ```
- **Likely cause / file:** `src/main.rs:36,39`. `--out` immediately materializes `p.export = Some(p.export_settings())` using the current `p.orientation` (`Vertical`, 1080x1920), and a subsequent `--horizontal` only sets `p.orientation = Orientation::Horizontal` without updating `p.export`'s width/height.

### 3. [HIGH] 1v1 `--split --horizontal` has overlapping text, missing divider line, missing score-difference bar, and shared Player 1 map/camera quirks
- **Observed (in `13_1v1_split_15h_02_gameplay1.png`):**
  1. The bottom-center stage pill `"WhiteCat vs MeramiCat"` directly overlaps Player 2's combo counter `"2452x"`.
  2. No center vertical divider line is drawn between the two halves.
  3. The 1v1 tournament score-difference bar disappears in split view (each half renders solo HUD with no player name labels, making it unclear which half belongs to which player).
  4. Both halves render Player 1's map (so when Player 1 is `HD` and Player 2 is `HR`, Player 2's half uses Player 1's unflipped playfield and non-HR CS/AR with Player 2's cursor flipped to match).
  5. Code inspection also shows `cam_opp = cam_me` in vertical split mode, so Player 2's half follows Player 1's cursor instead of its own.
- **Repro:**
  ```sh
  nix-shell --run '/home/afterlight/clip-thing-idk/target/release/clip-thing-idk --export "/home/afterlight/replay/WhiteCat - Foreground Eclipse - Songs Compilation [I Won'\''t Say -Farewell-; Someday, We'\''ll Meet Again] (2020-02-01 15.30.36) [osu!].osr" --versus "/home/afterlight/replay/MeramiCat - Foreground Eclipse - Songs Compilation [I Won'\''t Say -Farewell-; Someday, We'\''ll Meet Again] (2019-07-10 01.40.02) [osu!].osr" --split --horizontal --length 15 --out /tmp/repro_bug3'
  ```
- **Likely cause / file:**
  - Missing vertical divider: `src/compose.rs:271` maps both `a.left_bottom()` and `a.right_bottom()` to `egui::pos2(a.right(), p.y.min(rect.top()))`, collapsing the horizontal-split divider to a zero-length point at `(rect.center().x, rect.top())`.
  - Missing score bar + wrong opponent map/camera: `src/compose.rs:36-40,260-270` calls `render::draw` separately with single-player `vec![me]` and `vec![opp]` on `&s.map` and copies `cam_opp = cam_me`.
  - Stage pill overlap: `src/cards.rs` (`draw_stage_overlay` places `stage_player` at bottom-center in horizontal mode, colliding with right half's bottom-left combo from `src/render.rs:558`).

### 4. [MEDIUM] DT / NC `--length 15` exports fall ~2.3 to 2.5 s short of the 15 s gameplay target
- **Observed:** Both 1.5x replays at `--length 15` produced noticeably short gameplay:
  - `02_t2a_hdnc_15v` (`SHIORI` HDNC): `18.80s` map time = `12.50s` gameplay (`18.70s` total vs `21.20s` expected).
  - `15_dt_hddt_15v` (`bbydoll` HDDT): `19.00s` map time = `12.70s` gameplay (`18.90s` total vs `21.20s` expected).
- **Repro:**
  ```sh
  nix-shell --run '/home/afterlight/clip-thing-idk/target/release/clip-thing-idk --export "/mnt/useless/osu!/Replays/RyoYamada - Aziya - bbydoll (nightcore & cut ver.) [extra] (2025-10-25) Osu.osr" --length 15 --out /tmp/repro_bug4'
  ```
- **Likely cause / file:** `src/director.rs:613,673,707`. At `rate = 1.5`, `target_ms = 22500` and `min_piece_ms = 4500`. After 2 segments take ~18.8 to 19.0 s of map time, `used_ms >= target_ms * 0.80` (18000 ms) skips `fill_uncovered_gaps`, while the leftover budget `rem` (~3500 to 3700 ms) is smaller than `min_piece_ms` (4500 ms), so no third segment is added and existing segments are never expanded to fill the gap.

### 5. [MEDIUM] Lazer replays show ScoreV1 in gameplay HUD but standardized 1M score on outro card
- **Observed:**
  - `14_lazer_realm_15v` (`Crimsonic dimension` HD FC): gameplay HUD displays `264,141,435`, then jumps down to `998,077` on the outro card.
  - `06_t5_lazer_export_15v` (`Looping the Rooms` EZFR): gameplay HUD displays `566,646` mid-play, then drops to `407,610` on the outro card.
- **Repro:**
  ```sh
  nix-shell --run '/home/afterlight/clip-thing-idk/target/release/clip-thing-idk --export "/home/afterlight/.local/share/osu/files/3/3b/3b184b09af6abf3be8e76180df1d3bfaefe669b1d9a330da2c2b03612c05f758" --length 15 --out /tmp/repro_bug5'
  ```
- **Likely cause / file:** `src/sim/` (`src/sim/engine.rs`) computes ScoreV1 for live `Stat::score` even when `replay.lazer == true`, whereas `src/compose.rs:191` (`final_stat`) uses `replay.score` directly (lazer standardized score).

### 6. [MEDIUM] Thumbnail displays a green `FC` pill on 0-miss sliderbreak plays that are not FCs
- **Observed:** `01_t1_nomod_15v.png` (`+Danshi`, `670x / 1029x` combo, 0 misses, Grade `A`) renders a green `FC` badge at top-left, contradicting both the `A` grade on the same thumbnail and the `.txt` sidecar (`670x/1029x | 0x | Rank A`, no `FC`).
- **Repro:**
  ```sh
  nix-shell --run '/home/afterlight/clip-thing-idk/target/release/clip-thing-idk --export "/home/afterlight/replay/Afterlight_1441 - Reol - +Danshi [neonat'\''s Hard] (2020-06-22 03.51.15) [osu!].osr" --length 15 --out /tmp/repro_bug6'
  ```
  Inspect `/tmp/repro_bug6/*.png`.
- **Likely cause / file:** `src/cards.rs:1993` checks only `info.stat.counts.miss == 0` instead of checking `max_combo` against `map.max_combo` (compare `src/compose.rs:210`: `c.miss == 0 && s.replay.max_combo + 10 >= s.map.max_combo`).

### 7. [MEDIUM] Simulation hit-count mismatches (`match=false`) on 4 of 9 unique primary replays
- **Observed:** Re-simulated judgments did not match replay stored counts on 4 of the 9 unique primary replays tested:
  - `+Danshi` (NM sliders): sim `554/55/6/0` vs replay `553/55/7/0` (1 object 300 vs 50)
  - `SHIORI` (HDNC partial fail): sim `197/42/6/11` vs replay `197/42/6/13` (2 misses off)
  - `Save Me` (HDHR partial fail): sim `911/49/2/22` vs replay `911/49/2/26` (4 misses off)
  - `Undertale Boss Themes` (HR 22-min map): sim `1488/120/10/2` vs replay `1489/119/11/1` (off by 1 across 300/100/50/miss)
  - (The other 5 matched exactly: `Children` HD, `Looping the Rooms` EZFR lazer, `Songs Compilation` HD, `Crimsonic dimension` HD lazer, and `bbydoll` HDDT.)
- **Repro:** Run any of `01_t1_nomod_15v`, `02_t2a_hdnc_15v`, `03_t2b_hdhr_15v`, or `05_t4_choke_15v` and observe `match=false` on the `loaded in ...` stderr line.
- **Likely cause / file:** `src/sim/engine.rs` (likely slider tail/head judgement edge cases on `+Danshi`/`Undertale`, and end-of-replay fail cutoff handling on `SHIORI`/`Save Me`).

### 8. [MEDIUM] Failed/partial replay outro PP diverges wildly from live PP (`Save Me`: 292pp outro vs 133pp live)
- **Observed:** On `Save Me` (`988` of `3260` objects played before failing), the live HUD shows `133pp` at the end of the play (`03_t2b_hdhr_15v_03_gameplay2.png`), while the outro card (`09_t2b_hdhr_30h_04_outro.png`) and `.txt` report `292pp`.
- **Repro:** Run `03_t2b_hdhr_15v` and compare the outro card PP (`292pp`) with the final live HUD PP (`133pp`).
- **Likely cause / file:** `src/compose.rs:194-198` (`replay_pp`) passes `n300/n100/n50/misses/combo` to `rosu_pp::Performance` without `.passed_objects(n300 + n100 + n50 + miss)`, so partial/failed replays are evaluated against full-map difficulty instead of passed objects.

### 9. [LOW] Slider tail endcap draws an overlapping inner circle ring across the slider body
- **Observed:** Across all maps with sliders (`+Danshi`, `Save Me`, `Children`, `Undertale`, `SHIORI`, `bbydoll`), a dark circular border outline cuts visibly across the interior of every slider body near the tail endcap.
- **Repro:** Run `01_t1_nomod_15v` or `09_t2b_hdhr_30h` and inspect any gameplay frame containing a slider (e.g., `/tmp/claude-1000/clip-testpass/frames/09_t2b_hdhr_30h_02_gameplay1.png`).
- **Likely cause / file:** `src/render.rs:339` draws `self.p.circle_stroke(end, self.r * 0.94, ...)` as a full 360-degree ring on top of the filled slider body.

### 10. [LOW] 1v1 intro/outro cards, thumbnails, and `.txt` omit Player 2's mods (and `.txt` contains literal `<beatmap link>`)
- **Observed:**
  - In `12_1v1_overlay_15v` and `13_1v1_split_15h` (`WhiteCat +HD` vs `MeramiCat +HR`), the intro card, outro card, thumbnail, and `.txt` only show `+HD` (Player 1's mods). On the outro card, MeramiCat displays `959pp` vs WhiteCat's `812pp` despite lower accuracy and combo, with no `+HR` badge explaining why.
  - On horizontal 1v1 thumbnail `13_1v1_split_15h.png`, the 3-line title right-edge nearly collides with the bottom-right `S` grade, and the top-left hero pills (`812 PP`, `99.41%`, `FC`) only show Player 1's stats.
  - Every generated `.txt` file outputs the literal placeholder `Beatmap: <beatmap link>` instead of constructing `https://osu.ppy.sh/b/<beatmap_id>` when `map.beatmap_id > 0`.
- **Repro:** Run `12_1v1_overlay_15v` or `13_1v1_split_15h` and inspect the intro/outro frames, `.png` thumbnail, and `.txt` file.
- **Likely cause / file:** `src/compose.rs:176-185,201-213` (`CardInfo` and `text::Fields` only store a single `mods` string for Player 1, and `Fields` does not carry `beatmap_id`); `src/text.rs:168` hardcodes `"Beatmap: <beatmap link>"`.
