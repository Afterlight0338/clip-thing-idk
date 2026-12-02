# clip-thing-idk plan

Status: plan stage, nothing built yet (2026-12-02).

## Goal

A Rust desktop app (egui + wgpu). Open any osu! replay, from stable or lazer, and export a finished, edited video, plus a thumbnail and title/description text.

- Made for one user (the owner), but must work with both stable and lazer.
- First version: a working prototype with the complete feature set. Polish comes later.
- License: MIT.

## Identity (why it is not "danser in Rust")

- The product is the editor/director, not the replay player. It picks highlights, cuts, frames the shot, adds cards and captions, and hands back a finished video.
- Clean room: no danser code is ported. Gameplay behaviour reference = osu! wiki file format specs + lazer (MIT). The owner's own danser fork Studio design (`~/danser-go/docs/studio-architecture.md`) may be reused for ideas.
- Own look. No osu!/lazer textures or branding (not covered by MIT).
- Accuracy is proven by tests: re-simulated judgments must match the hit counts stored in the replay.

## Finding the map

- **Stable:** MD5 lookup in `/mnt/useless/osu!/osu!.db`, then `.osu`, audio and background from `Songs/`.
- **Lazer:** files are stored by hash (`~/.local/share/osu/files`, symlinked to `/mnt/useless/osu-data/files`) and only `client.realm` maps them. No Rust realm reader exists. Plan: a tiny .NET helper opens `client.realm` read-only and dumps an MD5 to {osu, audio, bg} file index as JSON. The Rust app reads and caches it. This is the main technical risk, tested first in M0.
- **Replays:** stable and lazer exports share the `.osr` format, one parser. Lazer mods are read correctly instead of through the older stable mod format.

## Features (all in the prototype)

1. Open a replay, map is found, play shows in the preview.
2. Gameplay rendering: circles, sliders, spinners, cursor and trail, HUD (combo, accuracy, live pp), hitsounds.
3. Judgments re-calculated from the replay, checked against the replay's stored hit counts.
4. Highlights: automatic (difficulty peaks, combo milestones, FC or choke moment) or user-set in/out points on a timeline.
5. Length: user chooses. Presets (15/30/60s, full play) or any custom length.
6. Framing: vertical 9:16 with a camera that follows the cursor, or horizontal 16:9.
7. Templates: intro/outro cards, player and map info, captions, cut transitions.
8. Export through ffmpeg (NVENC on the RTX 3050), plus thumbnail and title/description text file.
9. Skins: load a stable skin folder for gameplay elements.
10. Projects saved as JSON, reopen and re-export.

## Auto + manual for everything

Rule: every feature has an automatic default and a manual override. Auto fills things in, the user can change any of it, and a manual change is never overwritten by auto (it is locked until the user resets it).

| Area | Automatic | Manual |
|---|---|---|
| Replay library | scans stable `Replays/` + `scores.db` and lazer realm scores, newest first | open any `.osr` file, search/filter |
| Map lookup | MD5 match in stable or lazer | pick the `.osu` / folder by hand if not found |
| Highlights | scored candidates: difficulty strain peaks, combo milestones (100/500/1000...), FC finish, chokes (break after a long combo), biggest pp-gain stretches, dense streams/jumps. Picks the best non-overlapping ones that fit the length | drag in/out markers, add/remove/reorder segments, lock a segment |
| Length | suggests 15/30/60s/full from the play and highlights | any preset or exact custom length |
| Cuts | cut points snap to the beat (from map timing) | move cuts, turn snapping off |
| Transitions | chosen per template, timed to beats | pick per cut (cut, fade, zoom, flash, none) |
| Vertical camera | follows the cursor, smoothed, punch-in on peaks | keyframes on the timeline (position, zoom), smoothing slider |
| Template | picked from mode (Solo/1v1) and orientation | pick any template, edit every element (position, size, colours, text, timing) |
| Captions / title / description | text templates with fields auto-filled ("{player} FCs {artist} - {title} [{diff}] +{mods} {pp}pp"), several variants | edit any text directly, save your own text templates |
| Thumbnail | frame from the top highlight + map background + title text | pick any frame, edit text and layout |
| 1v1 opponent | finds other local replays of the same map (stable + lazer) | pick any `.osr` of the same map |
| Skin | the skin currently set in stable/lazer | pick any skin folder, or the built-in plain style |
| HUD elements | shown per template | toggle and move each element |
| Export settings | 1080x1920 or 1920x1080, 60 fps, NVENC h264, sensible bitrate | resolution, fps, codec, bitrate, output folder |
| Audio | map audio + hitsounds, levels normalised | volume per track, hitsounds on/off, fade in/out |

Optional, last if time allows: downloading a 1v1 opponent's replay through the osu! API (needs an osu! login, so it is off by default and local files always work).

## GUI layout

- Left: replay library (stable + lazer, search, filter).
- Centre: preview, shows exactly what export will produce (vertical previews are pillar-boxed, not cropped).
- Right: inspector for whatever is selected (segment, element, template, export settings).
- Bottom: timeline with highlight segments, cuts, camera keyframes, captions, plus play/scrub.
- Top bar: mode (Solo/1v1), orientation, template, Export.
- Default layout is fixed and sensible; panels can be resized/collapsed.

## Video modes (Ranked Play style)

Inspired by lazer's Ranked Play screens (source in `~/osu-archive`, lazer 2026.1117, `osu.Game/.../RankedPlay`). Our own version of the style, not lazer's code or textures.

- **Solo:** intro card (player, division-style badge, map card), stage overlay, gameplay with styled score counter, star rating sequence, results screen.
- **1v1:** two replays of the same map (yours vs a friend's or a top play). VS intro with both players, gameplay with both shown, live score/damage bar, winner results screen.
  - Gameplay view per video: **overlay** (both cursors on one playfield, own colours) or **split** (side by side, or stacked for vertical).
  - Score bar: tournament-style live score difference. Both scores on either side, the difference in the middle, and a bar that grows toward whoever is leading. No made-up HP rule.

## Architecture

| Module | Job |
|---|---|
| `data` | replay and map parsing, pp/star rating (osu-db, rosu-map, rosu-pp) |
| `sim` | re-plays the replay: judgments, combo, live pp per frame |
| `director` | highlights, cut list, camera path |
| `render` | one wgpu renderer for both preview and export |
| `export` | raw frames piped into ffmpeg, audio muxed in |
| `project` | JSON project format |

## Build order

Each step ends with something runnable.

- **M0:** lazer realm-index helper + stable `osu!.db` lookup. Open a replay from either client, see circles and cursor moving in sync with the music.
- **M1:** export to mp4 with audio (preview and export share one renderer).
- **M2:** sliders and spinners, judgments matching the replay, HUD, hitsounds, second replay running in sync (for 1v1).
- **M3:** timeline, manual in/out points, length presets.
- **M4:** automatic highlights, vertical camera.
- **M5:** templates (Solo Ranked-style, 1v1 Ranked-style, plain), captions, transitions, thumbnail and title text.
- **M6:** skins.
- **M7:** project save/load, full test pass on several real replays (stable and lazer).

## Overnight run

The whole build order runs unattended in one night.

- Order M0 to M7. A milestone counts as done only when its checks pass.
- Commit after each milestone, no push.
- Verified without the user: unit tests, judgment counts vs replay, golden-frame image tests of the renderer, a headless test export of real replays checked with ffprobe (length, resolution, audio stream). The GUI is checked by screenshots only. No killing or `timeout` on GUI windows (crashed Hyprland once).
- If something blocks (for example the lazer realm helper fails), write it down, skip to what does not depend on it, and come back at the end.
- At the end: `HANDOFF.md` with what was built, what was verified and how, what is broken or skipped, and a "try this first" list for the morning.

## Reference test set

Picked automatically at the start of the run from real replays, and listed in `HANDOFF.md`:
- a stable NoMod play with lots of sliders
- a stable play with DT or HR, and one with HD
- a play with misses/chokes (for highlight and choke detection)
- a lazer export (`~/.local/share/osu/exports/`)
- two replays of the same map (for 1v1)

## Working rules

- Commit after each milestone, no push unless asked.
- After each milestone, a short "what to try in the app" note before moving on.

## Environment notes

- Build inside `nix-shell` (`shell.nix` copied from `~/hasteclip`, has the egui/wgpu runtime libs).
- Test replays: `~/replay/`, `/mnt/useless/osu!/Replays/`, lazer exports in `~/.local/share/osu/exports/`.

## Build notes (overnight run)

- Renderer decision: gameplay is painted with an `egui::Painter` (`render::draw`). Preview paints it in the UI; export paints the same function into a headless egui context rendered by egui-wgpu to an offscreen texture (`offscreen.rs`). One renderer, text/shapes/images for free.
- Build: `nix-shell --run "cargo build"`. All worktrees share `CARGO_TARGET_DIR=/home/afterlight/clip-thing-idk/target` to save disk.
- File ownership (parallel agents): `data/` lead (`data/lazer.rs` + `tools/realm-index/` lazer agent), `sim.rs` sim agent, `render.rs` `offscreen.rs` `skin.rs` render agent, `audio.rs` `export.rs` audio agent, `library.rs` `text.rs` library agent, `app.rs` `director.rs` `compose.rs` `project.rs` `main.rs` lead.
