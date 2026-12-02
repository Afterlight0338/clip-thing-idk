# Handoff (2026-12-02, last updated evening)

## Honest status

Owner's verdict: the idea is there, the execution isn't. Every feature exists end to end, but none is at a quality you'd post. Where it falls short, as far as I know:

- **Built wide, not deep.** Seven agents built features in parallel against shared types. Nobody owned the final result, and each was checked by exporting a few frames, never by using the app.
- **GUI never hand-tested.** It was checked by self-screenshots only. The last GUI pass was salvaged from an agent cut off mid-work.
- **Judgements are approximate.** 94/170 stable replays match exactly (morning count; not re-measured). Scores are now official per play type, see below.
- **Output quality unknown.** Highlight picks, camera feel, card design and audio mix were only checked as still frames. Nobody watched a finished video with sound.
- **Bloat.** `director.rs` (~1.7k lines) and `cards.rs` (~2.3k lines) are far bigger than the job needs and hard to change.
- **Late fixes.** The rate-limit pause meant the test-pass fixes landed after the deadline.

## Evening pass (owner iterating with annotated screenshots; owner is satisfied for now)

- **1v1 (vertical, split is the default):** P1 top half, P2 bottom half, each on its own map/mods/skin. HUD is centred on the divider: P1 score just above, P2 just below (leader big, plain digits, no commas), score-gap pill in the middle of a thin bar growing toward the leader. P2's combo is top-right of its half. One background across both halves (Settings › Playfield › Split 1v1 background: Extend / Duplicate). Horizontal split still uses the old top score bar.
- **Opponents:** the 1v1 panel also lists osu!stable's cached leaderboard replays (`osu!/Data/r/<map md5>-*.osr`, ~9.6k of them), best score first.
- **Scores are official:** `src/sim/scoring.rs`. Stable = ScoreV1 (engine), V2 mod = ScoreV2 shape, lazer = standardised (lazer `ScoreProcessor` formula, from `~/lazer-mapping`). The live curve is scaled to end exactly on the score stored in the replay. Mixed 1v1 (stable vs lazer) is compared on lazer standardised with rough mod multipliers. Unscaled accuracy: stable within 0.1–0.3%, lazer within 1.4%. No ScoreV2 replay was available to check.
- **Rolling numbers:** score/acc/pp ease toward each new value over 400 ms (`SimResult::rolling`) instead of jumping per hit.
- **Replay parsing fix:** frames are parsed by us (`data/replay.rs`); osu-db stopped silently at lazer floats like `3.0517578E-05`, cutting replays short (koseki1 "failed" at 60 s).
- **Cards:** 1v1 intro shows P1, VS, P2 in turn with map stats mid-screen; lazer song-select details panel (length/BPM/circles/sliders + CS/HP/OD/AR/stars bars, rate-adjusted). Results: both players together, WINNER revealed after. Map info line hidden during gameplay (Settings › HUD).
- **Intro over long lead-ins:** if the first circle appears >1 s after the segment start, the intro plays over the wait and gameplay starts as it fades in (`LEAD_IN_SKIP_MS`).
- **osu! API v2** (`src/osu_api.rs`, `ureq`): rank/country/picture per player on the cards, client credentials from env or `~/.config/osu-api.env` (never in the repo), cached a day in `~/.cache/clip-thing-idk/users/`. A picture set by hand wins.
- **Per-player skins:** `Project.opp_skin` (inspector › Skin › Opponent, `--opp-skin`), used for the opponent's split half.
- **VFX calmed:** no kiai strobe, border or HUD accent bars (kiai = gentle background lift only), at most 3 hit lights, softer ripples/sparks, master "Effects on" + per-effect + Flashlight toggles.
- Owner's own settings point at `/mnt/useless/osu!` and Torus; their default orientation is now Horizontal.

Known gaps: Flashlight not in 1v1 overlay and no break expansion; overlay 1v1 shares P1's skin; EZ circles can cover the divider HUD; the RX replay from the owner's client stores score 490 (shown as is); GUI still mostly checked by screenshots; nobody watched a full export with sound this pass either.

## Third pass (2026-12-02 evening)

- **Settings window** (⚙ in the top bar, `~/.config/clip-thing-idk/settings.json`): General, Appearance, Video, Audio, HUD, Skin, Cursor, Objects, Effects, Playfield, Cards, Editor. danser-style categories, only what a clip tool needs; every knob is wired. Defaults for new projects + renderer behaviour.
- **osu!lazer look:** `src/theme.rs` (dark purple-grey + #ff66ab). Fonts: Settings › Appearance loads any .ttf/.otf for the UI *and* exports; default is egui's font. Owner's Torus lives in `~/.config/clip-thing-idk/fonts/`.
- **Cards:** lazer song-select style intro, lazer results screen outro (accuracy ring, rank colours, judgement row).
- **Lazer replays:** presses count as K1/K2 (lazer's encoder only writes M bits). Toggle in Settings › HUD.
- **VFX** (Settings › Effects): hit lighting, hit sparks, cursor ripples, kiai pulse, combo milestone flash, miss vignette. All stateless per frame.
- **Flashlight** mod is rendered (solo only, no break expansion).
- Panics go to `~/.cache/clip-thing-idk/crash.log`. The earlier "crash" was most likely the GUI being killed with the Claude session's process group (no log, no core dump).

## Second pass (2026-12-02, 10:50–11:30)

Owner feedback addressed:
- **Framing:** the 512x384 playfield is fitted to the frame (fills the width in 9:16) and doesn't move. Follow-cam and keyframes are opt-in.
- **Clips:** manual by default. A replay loads as one full-play segment. Set in/out with I/O at the playhead, use "Auto highlight" (one window of 15/30/60/custom s) or "Full play". Extra segments only on purpose, with Fade between them. No auto captions. `director.rs` went from 1765 to 775 lines.
- **Objects:** closer to stable/danser with a skin (tinted hitcircle + overlay, stable scaling, fade/hit/miss timings, union slider body with border + gradient track, skin ticks/reverse arrows/sliderb/follow circle/spinners/cursor trail/judgements). Only checked on stills.
- **Cards:** redesigned, plain and typographic, `cards.rs` 2370 → ~1170 lines. The crest is replaced by the player's picture: set it in the inspector ("<player> picture…"), stored in `~/.config/clip-thing-idk/avatars/<player>.png`. Without one, the initials are shown in a circle.
- **Stable install fallback:** `CLIP_STABLE_DIR`, else the first of `/mnt/useless/osu!`, `/mnt/useful/osu! 2015` that exists. The osu!.db parser now also reads 2014–2019 dbs.

Not checked this pass: the GUI (not launched; build only), and a video watched with sound.

## Suggested next session

1. Watch 3–4 real exports with sound and write down what's wrong with the *video* (pacing, cuts, camera, cards, audio). That list is the real backlog.
2. Click through the GUI by hand on one replay: open → edit segments → 1v1 → export. Fix what breaks.
3. Then decide which parts to keep or rewrite (likely shrink director + cards) before adding anything new.
4. Work serially or with 1–2 agents on one area at a time, each with its own target dir. The shared target dir caused verification mix-ups this run.

## Try this first

1. `nix-shell --run "cargo build --release" && ./target/release/clip-thing-idk` — pick a replay on the left (filter Stable/Lazer, search), wait for the preview, press Space.
2. Change Length (top bar) and watch the auto highlights on the timeline; drag a segment edge (it locks), right-click a segment for transition/lock/delete, "Re-pick highlights" keeps locked ones.
3. Right-click another replay of the same map → "Use as 1v1 opponent" (or Inspector → 1v1). Try Overlay vs Split.
4. Export (top bar). Output: `~/Videos/clip-thing/<player> - <title> [<diff>] <mods>.{mp4,png,txt}`.
5. Headless: `./target/release/clip-thing-idk --export <osr> --length 15 [--horizontal] [--versus <osr> [--overlay] [--opp-skin <dir>]] [--out dir] [--save p.json]`, `--project p.json`. `CLIP_SCORE_DEBUG=1` prints each play's score kind and scaling factor.

GUI self-check without touching the window: `CLIP_SCREENSHOT=/tmp/x.png CLIP_OPEN=<osr> CLIP_SEEK=<video ms> ./target/release/clip-thing-idk` saves a screenshot once loaded and closes itself.

## What was built (all of PLAN.md's feature list, prototype quality)

| Area | Status |
|---|---|
| Replay library | stable Replays/ + ~/replay + lazer exports + **lazer realm scores** (21.6k entries), newest first, search, Stable/Lazer filter |
| Map lookup | stable osu!.db (own parser — `osu-db` 0.3 can't read the 2025+ db, cached TSV in `~/.cache/clip-thing-idk/`), lazer via `tools/realm-index` (.NET, reads a *copy* of client.realm, cached JSON), manual .osu pick when not found |
| Replay | stable + lazer .osr, lazer mods/rate from the appended score info |
| Map | rosu-map → own types: HR/EZ, stacking (format ≥ 6), slider paths/ticks, combo colours, hitsounds, rosu-pp stars |
| Sim | stable rules (hit windows, notelock, sliders, spinners, ScoreV1), live pp via rosu-pp |
| Render | egui-painter renderer, same code for preview and export: circles, snaking sliders, spinners, HD, cursor trails, HUD, key overlay with counts, 1v1 score bar, user stable skins (incl. skin fonts/judgements) |
| Director | highlight candidates (strain peaks, combo milestones, FC, chokes, pp gain, streams/jumps), fit to length on beats, suggested length, deterministic vertical cursor-follow camera with punch-in, keyframes |
| Cards | templates solo_ranked / versus_ranked / plain: intro, stage overlay, captions, transitions (cut/fade/zoom/flash), results screen, thumbnail; per-element overrides |
| Audio | ffmpeg decode, DT atempo / NC pitch, hitsounds (map/skin samples or synthesized fallback), soft limit, cpal preview |
| Export | ffmpeg NVENC (libx264 fallback), 100–190 fps at 1080x1920, thumbnail PNG, title/description TXT |
| Project | JSON save/load (GUI + `--save`/`--project`), auto vs manual (None/locked = auto) |
| Text | title variants, description, captions; manual text may use `{fields}`; "Save as my template" → `~/.config/clip-thing-idk/title-templates.json` |

## Verified, and how

- `cargo test --release`: 46 pass (8 ignored real-data/network tests, run with `-- --ignored`).
- Sim vs replay hit counts (`cargo test --release sim_check -- --ignored --nocapture`): **stable 94/170 exact, lazer 1/1**. Most misses are off by 1–4 judgements.
- `scripts/testpass.sh` (report in `docs/TESTPASS.md`): 17/17 export runs pass ffprobe checks (resolution, h264+aac, duration, non-silent audio, thumbnail + txt), including DT/NC timing and pitch, 1v1 overlay/split, lazer export + realm replay, project round-trip.
- Real exports looked at frame by frame (vertical solo, horizontal 1v1, split, failed replay, NC).
- GUI checked by self-screenshots only.

Bugs from `docs/TESTPASS.md` fixed after the test pass: highlights past a failed replay's end, DT/NC 15 s coming out ~2.5 s short, `--out` before `--horizontal` ignored the orientation, split view (opponent on its own map/camera, divider, score bar), FC badge on slider-break plays, partial-replay pp, lazer score jump on the results card, `<beatmap link>` placeholder, opponent mods missing. I re-exported and looked at the failed-replay case, `--out` before `--horizontal`, horizontal 1v1 and split view.

## Broken / skipped

- Sim mismatches on ~45% of stable replays (small). Lazer-specific scoring (non-classic slider rules, standardised score) is not simulated; the live HUD shows ScoreV1 for lazer plays too.
- Stacking for map format < 6 not implemented (old maps don't stack).
- Split 1v1 view: halves don't show player names (cursor colour only); in horizontal split the map strip (top-left) covers player 1's name on the score bar.
- Template element *timing* overrides and moving HUD elements are not editable (show/hide, position, scale, colour, text are).
- Optional osu! API opponent download: not done.
- The GUI QoL agent and the sim agent were cut off by the API rate limit. The GUI work was salvaged from its uncommitted worktree (builds and works in a screenshot check, not hand-tested). The sim's last commit is merged.
- All worktrees share `target/`; while several agents build at once, `target/release/clip-thing-idk` can be another branch's build. Irrelevant now that the run is over.

## Layout

`src/data/` (replay, map, stable + lazer lookup), `sim.rs` + `sim/engine.rs`, `render.rs` `offscreen.rs` `skin.rs`, `director.rs`, `cards.rs`, `compose.rs` (video timeline + export loop), `audio.rs` `export.rs`, `library.rs` `text.rs`, `project.rs`, `app.rs` (GUI), `main.rs` (CLI). `docs/TESTSET.md` reference replays, `docs/TESTPASS.md` test report.
