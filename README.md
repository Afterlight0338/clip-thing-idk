# clip-thing-idk

Turns an osu! replay into a short video clip: vertical (9:16) for phones or horizontal (16:9), solo or 1v1.

It reads replays from osu!stable and osu!lazer, replays them against the map to get every hit, and renders the gameplay with your skin. You pick the part you want and it adds an intro card, a results card and the music with hitsounds. Exports are an MP4 plus a thumbnail and a text file with a title and description.

Only osu!standard is supported. This is a prototype; [HANDOFF.md](HANDOFF.md) lists what works and what doesn't.

## Requirements

- Linux with Nix. `shell.nix` provides Rust, the graphics/audio libraries and `ffmpeg`.
- An osu!stable install, an osu!lazer data folder, or both.
- `dotnet`, only for lazer: `tools/realm-index` reads a copy of `client.realm` to find lazer maps and scores. The original file isn't touched.
- An NVIDIA GPU is optional. Exports use `h264_nvenc` and fall back to `libx264`.

## Build and run

```sh
nix-shell --run "cargo build --release"
./target/release/clip-thing-idk
```

The binary has its library paths baked in, so it also runs outside `nix-shell`.

## Using it

1. Pick a replay in the library on the left. Use the search box or the Stable/Lazer filter.
2. It opens as one segment covering the whole play. Set the in and out points with **I** / **O** at the playhead, or press **Auto highlight** to get the best 15/30/60 s window. You can add more segments; they're joined with a fade.
3. For a 1v1, switch the mode to **1v1** and pick an opponent. The list has your other replays of the same map and every leaderboard replay you've watched in osu!stable (it keeps them in `osu!/Data/r`). **Split** gives each player half of the frame, with their own mods and skin. **Overlay** puts both cursors on one playfield.
4. **Export** (Ctrl+E).

Keys: Space plays and pauses, ←/→ seek, Shift+←/→ step one frame, Home/End jump, Delete removes the selected segment, Ctrl+S saves the project (a JSON file), Ctrl+Shift+S saves as. Hover "⌨ keys" under the preview for the full list.

### Headless

```sh
clip-thing-idk --export <replay.osr> [--length 15|30|60|full|<secs>] [--horizontal] \
               [--versus <other.osr> [--overlay] [--opp-skin <skin dir>]] [--out <dir>] [--save <project.json>]
clip-thing-idk --project <project.json>
```

## What goes into the video

- **Gameplay:** hit objects, cursor, judgements and the HUD (combo, score, accuracy, live pp, key overlay). Rendered with the skin your osu!stable currently uses, any skin folder, or a plain built-in style. HD and FL are rendered.
- **Score:** each play is shown in its own client's scoring: stable ScoreV1, ScoreV2 for V2 plays, lazer standardised for lazer plays. The counter ends exactly on the score saved in the replay. A stable play against a lazer play is compared on lazer's scale.
- **Intro card:** map background, title, star rating, difficulty and map stats (length, BPM, object counts, CS/HP/OD/AR). The player, or both players, are shown with their picture and rank. If the map has a long wait before the first circle, the intro plays over it.
- **Results card:** rank, accuracy, combo, pp and hit counts. In a 1v1 the winner is revealed last.
- **Effects:** hit lighting, small hit sparks, ripples on key presses, a gentle background lift in kiai, and a flash every 100 combo. Each can be turned off.

## Settings and files

Settings (⚙ in the top bar) has folders, appearance, video, audio, HUD, skin, cursor, objects, effects, playfield, cards and editor defaults. They're saved in `~/.config/clip-thing-idk/settings.json`. Other files:

| Path | What |
|---|---|
| `~/.config/clip-thing-idk/avatars/<player>.png` | A player picture you set from the inspector |
| `~/.config/clip-thing-idk/title-templates.json` | Your saved title templates |
| `~/.cache/clip-thing-idk/` | Map and score indexes, cached osu! profiles, `crash.log` |
| `~/Videos/clip-thing/` | Default export folder |

The UI and the text in videos use egui's font unless you choose a `.ttf`/`.otf` in Settings › Appearance.

Game folders are detected automatically: osu!stable at `/mnt/useless/osu!`, then `/mnt/useful/osu! 2015`, and lazer at `~/.local/share/osu`. Override them in Settings › General or with `CLIP_STABLE_DIR`.

### osu! API (optional)

With an osu! API v2 client (create one under osu! account settings → OAuth), the cards show each player's global and country rank, and their profile picture if you haven't set one. Provide `OSU_CLIENT_ID` and `OSU_CLIENT_SECRET` as environment variables, or in a file of `KEY=value` lines at `~/.config/osu-api.env` (or another path set in Settings › General). Profiles are cached for a day. Without credentials, the cards just leave the rank out.

## Notes

- No osu! textures, sounds or fonts are included; skins and fonts are read from your own files.
- Judgements are re-simulated, not read from the replay, so a few plays come out a hit or two off. The results card uses the counts saved in the replay.
- `cargo test --release` runs the unit tests. Tests that need your osu! files or the network are ignored by default; run them with `-- --ignored`.

MIT licence, see [LICENSE](LICENSE).
