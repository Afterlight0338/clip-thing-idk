# Reference Test Set

Selected from the real local replay collection (`/mnt/useless/osu!/Replays/`, `~/replay/`, and `~/.local/share/osu/exports/`) and verified against `/mnt/useless/osu!/osu!.db` and `/mnt/useless/osu!/Songs/`.

Reproducible via the unit test `library::tests::scan_benchmark_and_testset_candidates`:

```sh
CARGO_TARGET_DIR=/home/afterlight/clip-thing-idk/target nix-shell --run "cargo test scan_benchmark_and_testset_candidates -- --nocapture"
```

## 1. Stable NoMod with many sliders

- **Replay:** `/home/afterlight/replay/Afterlight_1441 - Reol - +Danshi [neonat's Hard] (2020-06-22 03.51.15) [osu!].osr`
- **Beatmap:** `/mnt/useless/osu!/Songs/165991/Reol - +Danshi (lZenxl) [neonat's Hard].osu`
- **Details:** `NM`, 0 misses, 670x max combo, 359 sliders, 252 hitcircles.
- **Why chosen:** Highest-slider-count NoMod FC in the local collection with a verified `.osu` in `Songs/`, ideal for testing slider paths, ticks, repeats, tails, and judgment count matching without mod multipliers.

## 2. Stable DT / NC and HR plays

- **DT/NC Replay:** `/mnt/useless/osu!/Replays/RyoYamada - ClariS - SHIORI -TV size mix- [Apex] (2025-07-03) Osu.osr`
  - **Beatmap:** `/mnt/useless/osu!/Songs/661919 ClariS - SHIORI -TV size mix-/ClariS - SHIORI -TV size mix- (Monstrata) [Apex].osu`
  - **Details:** `HDNC`, 282x max combo, 13 misses.
  - **Why chosen:** Tests 1.5x playback rate (`NC` bitflag + `DT` bitflag) for audio speed/sync, simulation timing, and mod label formatting (`HDNC` rather than `HDDTNC`).
- **HR Replay:** `/mnt/useless/osu!/Replays/RyoYamada - Avenged Sevenfold - Save Me [Nightmare] (2025-08-10) Osu.osr`
  - **Beatmap:** `/mnt/useless/osu!/Songs/866472 Avenged Sevenfold - Save Me/Avenged Sevenfold - Save Me (Sersh4nt) [Nightmare].osu`
  - **Details:** `HDHR`, 1111x max combo, 26 misses.
  - **Why chosen:** Tests HardRock vertical playfield flip and CS/AR/OD scaling on a longer map without Relax/Auto mods.

## 3. Stable HD play

- **Replay:** `/mnt/useless/osu!/Replays/RyoYamada - Rameses B - Children [Nostalgia] (2026-04-11) Osu.osr`
- **Beatmap:** `/mnt/useless/osu!/Songs/1214145 Rameses B - Children/Rameses B - Children (Zer0-) [Nostalgia].osu`
- **Details:** `HD`, 0 misses, 1508x max combo.
- **Why chosen:** Clean Hidden-only FC from `/mnt/useless/osu!/Replays/`, useful for testing Hidden fade-out rendering and full-play judgment verification.

## 4. Play with misses / chokes

- **Replay:** `/home/afterlight/replay/Afterlight_1441 - toby fox - Undertale Boss Themes [You must be new here, play me!] (2020-02-22 02.38.53) [osu!].osr`
- **Beatmap:** `/mnt/useless/osu!/Songs/389467/toby fox - Undertale Boss Themes (Arphimigon) [You must be new here, play me!].osu`
- **Details:** `HR`, 2656x max combo, 1 miss.
- **Why chosen:** High-combo 1-miss choke, ideal for testing highlight detection around combo breaks, choke title variants, and miss counts.
- **Alternative (in stable Replays/):** `/mnt/useless/osu!/Replays/RyoYamada - Apocalyptica - Reign of Fear [VI] (2025-09-14) Osu.osr` (`HD`, 1509x combo, 2 misses; `.osu` at `/mnt/useless/osu!/Songs/347136 Apocalyptica - Reign of Fear [no video]/Apocalyptica - Reign of Fear (pishifat) [VI].osu`).

## 5. Lazer export

- **Replay:** `/home/afterlight/.local/share/osu/exports/RyoYamada playing rusino - Looping the Rooms feat. Hatsune Miku (Ryuusei Aika) [Endless Xtra] (2026-11-03_22-01).osr`
- **Beatmap:** `/mnt/useless/osu!/Songs/2498335 rusino - Looping the Rooms feat Hatsune Miku [no video]/rusino - Looping the Rooms feat. Hatsune Miku (Ryuusei Aika) [Endless Xtra].osu`
- **Details:** Beatmap MD5 `163feb58aee06ba28aab4053513967aa`, `EZ`, 202x max combo, 14 misses.
- **Why chosen:** Currently the only `.osr` replay export in `~/.local/share/osu/exports/`. Marked `lazer = true` by `library::scan()`, and its map also exists in `osu!.db` and `Songs/`.

## 6. Two replays of the same map (1v1)

- **Beatmap MD5:** `fe9c1bd358396209a9f41cab3e0771f5`
- **Beatmap:** `/mnt/useless/osu!/Songs/765497 Foreground Eclipse - Songs Compilation/Foreground Eclipse - Songs Compilation (Seni) [I Won't Say Farewell; Someday, We'll Meet Again].osu`
- **Replay A:** `/home/afterlight/replay/WhiteCat - Foreground Eclipse - Songs Compilation [I Won't Say -Farewell-; Someday, We'll Meet Again] (2020-02-01 15.30.36) [osu!].osr` (`WhiteCat`, `HD`, 2679x combo, 0 misses, score `183013239`)
- **Replay B:** `/home/afterlight/replay/MeramiCat - Foreground Eclipse - Songs Compilation [I Won't Say -Farewell-; Someday, We'll Meet Again] (2019-07-10 01.40.02) [osu!].osr` (`MeramiCat`, `HR`, 2677x combo, 0 misses, score `182745963`)
- **Why chosen:** Two distinct players on the exact same beatmap MD5, both 0-miss FCs with close final scores (~0.27M apart), ideal for 1v1 overlay/split layout and live score-difference bar verification.
