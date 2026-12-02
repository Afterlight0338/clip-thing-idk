#!/usr/bin/env bash
set -uo pipefail

# Full headless testpass matrix for clip-thing-idk.
# Runs the TESTSET + lazer + DT/NC + 1v1 + project round-trip matrix,
# probes every output with ffprobe and ffmpeg volumedetect, extracts 3+ PNG
# frames per video, deletes each mp4 immediately after checks, and writes a
# machine-readable TSV summary to $OUT_ROOT/results.tsv.
#
# Usage:
#   nix-shell --run "bash scripts/testpass.sh"
#   nix-shell --run "bash scripts/testpass.sh --with-gui"

BIN="${CLIP_BIN:-/home/afterlight/clip-thing-idk/target/release/clip-thing-idk}"
OUT_ROOT="${CLIP_OUT_ROOT:-/tmp/claude-1000/clip-testpass}"
WITH_GUI=0
for arg in "$@"; do
  case "$arg" in
    --with-gui) WITH_GUI=1 ;;
    *) echo "unknown flag: $arg" >&2; exit 2 ;;
  esac
done

for cmd in ffmpeg ffprobe jq python3; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "error: required command '$cmd' not found (run inside nix-shell)" >&2
    exit 1
  fi
done

if [[ ! -x "$BIN" ]]; then
  echo "error: binary not found or not executable: $BIN" >&2
  echo "build with: CARGO_TARGET_DIR=/home/afterlight/clip-thing-idk/target nix-shell --run \"cargo build --release\"" >&2
  exit 1
fi

mkdir -p "$OUT_ROOT"/{frames,thumbs,texts,projects,logs}
RESULTS_TSV="$OUT_ROOT/results.tsv"
printf "id\tstatus\texpected_res\tgot_res\texpected_dur\tgot_dur\tvcodec\tacodec\tmean_db\tthumb_ok\ttxt_ok\texport_fps\twall_s\tsim_match\tnotes\tcmd\n" > "$RESULTS_TSV"

# Reference test set replays (docs/TESTSET.md)
R_T1_NOMOD="/home/afterlight/replay/Afterlight_1441 - Reol - +Danshi [neonat's Hard] (2020-06-22 03.51.15) [osu!].osr"
R_T2A_HDNC="/mnt/useless/osu!/Replays/RyoYamada - ClariS - SHIORI -TV size mix- [Apex] (2025-07-03) Osu.osr"
R_T2B_HDHR="/mnt/useless/osu!/Replays/RyoYamada - Avenged Sevenfold - Save Me [Nightmare] (2025-08-10) Osu.osr"
R_T3_HD="/mnt/useless/osu!/Replays/RyoYamada - Rameses B - Children [Nostalgia] (2026-04-11) Osu.osr"
R_T4_CHOKE="/home/afterlight/replay/Afterlight_1441 - toby fox - Undertale Boss Themes [You must be new here, play me!] (2020-02-22 02.38.53) [osu!].osr"
R_T5_LAZER_EXPORT="/home/afterlight/.local/share/osu/exports/RyoYamada playing rusino - Looping the Rooms feat. Hatsune Miku (Ryuusei Aika) [Endless Xtra] (2026-11-03_22-01).osr"
R_T6A_1V1="/home/afterlight/replay/WhiteCat - Foreground Eclipse - Songs Compilation [I Won't Say -Farewell-; Someday, We'll Meet Again] (2020-02-01 15.30.36) [osu!].osr"
R_T6B_1V1="/home/afterlight/replay/MeramiCat - Foreground Eclipse - Songs Compilation [I Won't Say -Farewell-; Someday, We'll Meet Again] (2019-07-10 01.40.02) [osu!].osr"

# Additional matrix replays: lazer realm hash replay & pure HDDT replay
R_LAZER_REALM="/home/afterlight/.local/share/osu/files/3/3b/3b184b09af6abf3be8e76180df1d3bfaefe669b1d9a330da2c2b03612c05f758"
R_HDDT="/mnt/useless/osu!/Replays/RyoYamada - Aziya - bbydoll (nightcore & cut ver.) [extra] (2025-10-25) Osu.osr"

# Map audio paths for DT/NC pitch sanity checks
AUDIO_SHIORI="/mnt/useless/osu!/Songs/661919 ClariS - SHIORI -TV size mix-/audio.mp3"
AUDIO_BBYDOLL="/mnt/useless/osu!/Songs/2374386 Aziya - bbydoll (nightcore & cut ver)/audio.mp3"

PASS_COUNT=0
FAIL_COUNT=0
declare -A CASE_DUR

# Estimate dominant spectral centroid (Hz) over a short audio window for pitch sanity.
# Uses ffmpeg -> f32le PCM + numpy-free pure-Python Goertzel/DFT energy bands or zero-crossing/FFT.
spectral_centroid_hz() {
  local infile="$1"
  local ss="$2"
  local dur="$3"
  python3 - "$infile" "$ss" "$dur" <<'PY'
import subprocess, sys, struct, math, cmath

path, ss, dur = sys.argv[1], sys.argv[2], sys.argv[3]
cmd = [
    "ffmpeg", "-hide_banner", "-loglevel", "error",
    "-ss", ss, "-t", dur, "-i", path,
    "-ac", "1", "-ar", "16000", "-f", "f32le", "pipe:1"
]
raw = subprocess.check_output(cmd)
n = len(raw) // 4
if n < 1024:
    print("nan")
    sys.exit(0)
samples = struct.unpack(f"<{n}f", raw[:n*4])

def fft(x):
    N = len(x)
    if N <= 1:
        return x
    even = fft(x[0::2])
    odd = fft(x[1::2])
    T = [cmath.exp(-2j * math.pi * k / N) * odd[k] for k in range(N // 2)]
    return [even[k] + T[k] for k in range(N // 2)] + [even[k] - T[k] for k in range(N // 2)]

win = 1024
hop = 1024
sr = 16000.0
hann = [0.5 - 0.5 * math.cos(2.0 * math.pi * i / (win - 1)) for i in range(win)]
num = 0.0
den = 0.0
for start in range(0, n - win, hop):
    frame = [samples[start + i] * hann[i] for i in range(win)]
    spec = fft(frame)
    for k in range(1, win // 2):
        mag = abs(spec[k])
        freq = k * sr / win
        num += freq * mag
        den += mag
print(f"{(num / den) if den > 0 else float('nan'):.1f}")
PY
}

# run_case <id> <orient:v|h> <dur_min> <dur_max> <rate> <card_total_s> <extra_check> -- <cli args...>
run_case() {
  local id="$1"; shift
  local orient="$1"; shift
  local dur_min="$1"; shift
  local dur_max="$1"; shift
  local rate="$1"; shift
  local card_s="$1"; shift
  local extra_check="$1"; shift
  [[ "$1" == "--" ]] && shift

  local exp_w=1080 exp_h=1920 exp_tw=1080 exp_th=1920
  if [[ "$orient" == "h" ]]; then
    exp_w=1920; exp_h=1080; exp_tw=1280; exp_th=720
  fi
  local exp_res="${exp_w}x${exp_h}"
  local exp_dur_label="${dur_min}..${dur_max}s"

  local run_dir="$OUT_ROOT/run_${id}"
  rm -rf "${run_dir:?}"
  mkdir -p "$run_dir"
  local log_file="$OUT_ROOT/logs/${id}.log"
  local stdout_file="$OUT_ROOT/logs/${id}.out"

  local cmd_display="$BIN"
  local a
  for a in "$@" --out "$run_dir"; do
    cmd_display+=" $(printf '%q' "$a")"
  done

  echo "=== [$id] running ==="
  local t0 t1 wall_s rc=0
  t0=$(date +%s.%N)
  "$BIN" "$@" --out "$run_dir" >"$stdout_file" 2>"$log_file" || rc=$?
  t1=$(date +%s.%N)
  wall_s=$(python3 -c "print(f'{float($t1)-float($t0):.2f}')")

  local notes=()
  local status="PASS"
  local got_res="-" got_dur="-" vcodec="-" acodec="-" mean_db="-" thumb_ok="no" txt_ok="no" export_fps="-" sim_match="-"

  if grep -q "match=true" "$log_file"; then
    sim_match="true"
  elif grep -q "match=false" "$log_file"; then
    sim_match="false"
  fi
  if grep -qE "exported [0-9]+ frames in .*\([0-9.]+ fps\)" "$log_file"; then
    export_fps=$(grep -oE "\([0-9.]+ fps\)" "$log_file" | tail -n1 | tr -d '() fps')
  fi

  if [[ "$rc" -ne 0 ]]; then
    status="FAIL"
    notes+=("exit=$rc")
    local err_line
    err_line=$(tail -n 3 "$log_file" | tr '\n' ' ' | tr '\t' ' ')
    notes+=("$err_line")
  else
    local mp4
    mp4=$(tail -n 1 "$stdout_file")
    if [[ -z "$mp4" || ! -f "$mp4" ]]; then
      status="FAIL"
      notes+=("missing_mp4")
    else
      local stem="${mp4%.mp4}"
      local png="${stem}.png"
      local txt="${stem}.txt"

      # ffprobe video & audio streams + format duration
      local probe_json
      probe_json=$(ffprobe -v error -show_entries format=duration -show_entries stream=codec_type,codec_name,width,height,r_frame_rate,duration -of json "$mp4" 2>>"$log_file" || echo "{}")
      vcodec=$(printf '%s' "$probe_json" | jq -r '[.streams[]? | select(.codec_type=="video")][0].codec_name // "-"')
      acodec=$(printf '%s' "$probe_json" | jq -r '[.streams[]? | select(.codec_type=="audio")][0].codec_name // "-"')
      local vw vh
      vw=$(printf '%s' "$probe_json" | jq -r '[.streams[]? | select(.codec_type=="video")][0].width // 0')
      vh=$(printf '%s' "$probe_json" | jq -r '[.streams[]? | select(.codec_type=="video")][0].height // 0')
      got_res="${vw}x${vh}"
      got_dur=$(printf '%s' "$probe_json" | jq -r '.format.duration // "0"')
      got_dur=$(python3 -c "print(f'{float(\"$got_dur\"):.2f}')")
      CASE_DUR["$id"]="$got_dur"

      if [[ "$vcodec" != "h264" ]]; then status="FAIL"; notes+=("vcodec=$vcodec"); fi
      if [[ "$acodec" != "aac" ]]; then status="FAIL"; notes+=("acodec=$acodec"); fi
      if [[ "$got_res" != "$exp_res" ]]; then status="FAIL"; notes+=("res=${got_res}!=${exp_res}"); fi

      local dur_ok
      dur_ok=$(python3 -c "d=float('$got_dur'); print('ok' if float('$dur_min') <= d <= float('$dur_max') else 'bad')")
      if [[ "$dur_ok" != "ok" ]]; then
        status="FAIL"
        notes+=("dur=${got_dur}s_outside_${dur_min}..${dur_max}s")
      fi

      # Audio volumedetect
      local vol_out
      vol_out=$(ffmpeg -hide_banner -i "$mp4" -af volumedetect -f null - 2>&1 || true)
      mean_db=$(printf '%s\n' "$vol_out" | grep -oE "mean_volume: -?[0-9.]+ dB" | head -n1 | awk '{print $2}')
      if [[ -z "$mean_db" ]]; then
        mean_db="none"
        status="FAIL"
        notes+=("no_mean_volume")
      else
        local vol_ok
        vol_ok=$(python3 -c "print('ok' if float('$mean_db') > -50.0 else 'bad')")
        if [[ "$vol_ok" != "ok" ]]; then
          status="FAIL"
          notes+=("silent_audio=${mean_db}dB")
        fi
      fi

      # Check thumbnail .png
      if [[ -s "$png" ]]; then
        local tdim
        tdim=$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0:s=x "$png" 2>/dev/null || echo "err")
        thumb_ok="yes(${tdim})"
        cp "$png" "$OUT_ROOT/thumbs/${id}.png"
        if [[ "$tdim" != "${exp_tw}x${exp_th}" ]]; then
          notes+=("thumb_dim=${tdim}_exp=${exp_tw}x${exp_th}")
        fi
      else
        thumb_ok="no"
        status="FAIL"
        notes+=("missing_thumb")
      fi

      # Check sidecar .txt
      if [[ -s "$txt" ]]; then
        local title_line
        title_line=$(head -n 1 "$txt" | tr -d '\r')
        if [[ -n "${title_line// /}" ]]; then
          txt_ok="yes"
          cp "$txt" "$OUT_ROOT/texts/${id}.txt"
        else
          txt_ok="empty_title"
          status="FAIL"
          notes+=("empty_txt_title")
        fi
      else
        txt_ok="no"
        status="FAIL"
        notes+=("missing_txt")
      fi

      # Check segment map-time span vs gameplay video duration (especially DT/NC rate)
      local seg_check
      seg_check=$(python3 - "$log_file" "$got_dur" "$rate" "$card_s" <<'PY'
import re, sys
log_path, got_dur, rate, card_s = sys.argv[1], float(sys.argv[2]), float(sys.argv[3]), float(sys.argv[4])
txt = open(log_path).read()
segs = re.findall(r"segment ([0-9.]+)s\.\.([0-9.]+)s", txt)
map_span = sum(float(b) - float(a) for a, b in segs)
expected_gp = map_span / rate
actual_gp = got_dur - card_s
diff = abs(actual_gp - expected_gp)
print(f"{len(segs)}|{map_span:.2f}|{expected_gp:.2f}|{actual_gp:.2f}|{diff:.2f}")
PY
)
      IFS='|' read -r n_segs map_span exp_gp act_gp gp_diff <<< "$seg_check"
      notes+=("segs=${n_segs},map=${map_span}s,gp=${act_gp}s(exp=${exp_gp}s)")
      if [[ "$extra_check" == "rate15_nc" || "$extra_check" == "rate15_dt" ]]; then
        local rate_ok
        rate_ok=$(python3 -c "print('ok' if float('$gp_diff') <= 0.6 and float('$map_span') > float('$act_gp') * 1.35 else 'bad')")
        if [[ "$rate_ok" != "ok" ]]; then
          status="FAIL"
          notes+=("rate_mismatch_diff=${gp_diff}s")
        fi
        # Pitch sanity: compare spectral centroid of exported gameplay audio vs original beatmap mp3
        local orig_audio=""
        if [[ "$extra_check" == "rate15_nc" ]]; then orig_audio="$AUDIO_SHIORI"; fi
        if [[ "$extra_check" == "rate15_dt" ]]; then orig_audio="$AUDIO_BBYDOLL"; fi
        if [[ -n "$orig_audio" && -f "$orig_audio" ]]; then
          local first_seg_s
          first_seg_s=$(grep -oE "segment [0-9.]+s\.\." "$log_file" | head -n1 | sed -E 's/segment ([0-9.]+)s\.\./\1/')
          local c_exp c_orig ratio
          c_exp=$(spectral_centroid_hz "$mp4" "3.5" "4.0")
          c_orig=$(spectral_centroid_hz "$orig_audio" "${first_seg_s:-10}" "6.0")
          ratio=$(python3 -c "a=float('$c_exp'); b=float('$c_orig'); print(f'{a/b:.2f}' if b>0 else 'nan')")
          notes+=("centroid_exp=${c_exp}Hz,orig=${c_orig}Hz,ratio=${ratio}")
        fi
      fi

      # Extract 3-4 PNG frames: intro, early gameplay, mid gameplay, outro
      local t_intro="1.30"
      local t_gp1 t_gp2 t_outro
      t_gp1=$(python3 -c "d=float('$got_dur'); print(f'{min(d-0.5, 5.5):.2f}')")
      t_gp2=$(python3 -c "d=float('$got_dur'); print(f'{d*0.5:.2f}')")
      t_outro=$(python3 -c "d=float('$got_dur'); print(f'{max(0.1, d-1.5):.2f}')")

      ffmpeg -hide_banner -loglevel error -y -ss "$t_intro" -i "$mp4" -frames:v 1 "$OUT_ROOT/frames/${id}_01_intro.png" || notes+=("frame_intro_err")
      ffmpeg -hide_banner -loglevel error -y -ss "$t_gp1"   -i "$mp4" -frames:v 1 "$OUT_ROOT/frames/${id}_02_gameplay1.png" || notes+=("frame_gp1_err")
      ffmpeg -hide_banner -loglevel error -y -ss "$t_gp2"   -i "$mp4" -frames:v 1 "$OUT_ROOT/frames/${id}_03_gameplay2.png" || notes+=("frame_gp2_err")
      ffmpeg -hide_banner -loglevel error -y -ss "$t_outro" -i "$mp4" -frames:v 1 "$OUT_ROOT/frames/${id}_04_outro.png" || notes+=("frame_outro_err")

      # Delete mp4 immediately to preserve disk space
      rm -f "${mp4:?}"
    fi
  fi

  # Clean per-run staging dir (copies already kept in thumbs/texts)
  rm -rf "${run_dir:?}"

  if [[ "$status" == "PASS" ]]; then
    PASS_COUNT=$((PASS_COUNT + 1))
  else
    FAIL_COUNT=$((FAIL_COUNT + 1))
  fi

  local notes_joined
  notes_joined=$(IFS='; '; echo "${notes[*]}")
  printf "%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n" \
    "$id" "$status" "$exp_res" "$got_res" "$exp_dur_label" "${got_dur}s" \
    "$vcodec" "$acodec" "${mean_db}dB" "$thumb_ok" "$txt_ok" "$export_fps" \
    "${wall_s}s" "$sim_match" "$notes_joined" "$cmd_display" >> "$RESULTS_TSV"
  echo "  -> $status | res=$got_res dur=${got_dur}s v=$vcodec a=$acodec vol=${mean_db}dB fps=$export_fps wall=${wall_s}s sim_match=$sim_match | $notes_joined"
}

# 1. All TESTSET replays at --length 15 vertical (solo_ranked: intro=2.6s, outro=3.6s -> cards=6.2s)
run_case "01_t1_nomod_15v"        v 18.0 25.0 1.0 6.2 none      -- --export "$R_T1_NOMOD"        --length 15
run_case "02_t2a_hdnc_15v"        v 18.0 25.0 1.5 6.2 rate15_nc -- --export "$R_T2A_HDNC"        --length 15
run_case "03_t2b_hdhr_15v"        v 18.0 25.0 1.0 6.2 none      -- --export "$R_T2B_HDHR"        --length 15
run_case "04_t3_hd_15v"           v 18.0 25.0 1.0 6.2 none      -- --export "$R_T3_HD"           --length 15
run_case "05_t4_choke_15v"        v 18.0 25.0 1.0 6.2 none      -- --export "$R_T4_CHOKE"        --length 15
run_case "06_t5_lazer_export_15v" v 18.0 25.0 1.0 6.2 none      -- --export "$R_T5_LAZER_EXPORT" --length 15
run_case "07_t6a_1v1solo_15v"     v 18.0 25.0 1.0 6.2 none      -- --export "$R_T6A_1V1"         --length 15

# 2. Two at --length 30 --horizontal and one at --length 60 vertical
run_case "08_t1_nomod_30h"        h 32.0 41.0 1.0 6.2 none      -- --export "$R_T1_NOMOD"        --length 30 --horizontal
run_case "09_t2b_hdhr_30h"        h 32.0 41.0 1.0 6.2 none      -- --export "$R_T2B_HDHR"        --length 30 --horizontal
run_case "10_t3_hd_60v"           v 61.0 72.0 1.0 6.2 none      -- --export "$R_T3_HD"           --length 60

# 3. --length full on the shortest TESTSET map (SHIORI HDNC: 87.4s drain / 1.5 = ~58.3s + 6.2s cards = ~64.5s)
run_case "11_t2a_hdnc_fullv"      v 58.0 72.0 1.5 6.2 rate15_nc -- --export "$R_T2A_HDNC"        --length full

# 4. 1v1 pair: overlay vertical and split horizontal (versus_ranked: intro=3.0s, outro=4.2s -> cards=7.2s)
run_case "12_1v1_overlay_15v"     v 18.5 26.5 1.0 7.2 none      -- --export "$R_T6A_1V1" --versus "$R_T6B_1V1" --length 15
run_case "13_1v1_split_15h"       h 18.5 26.5 1.0 7.2 none      -- --export "$R_T6A_1V1" --versus "$R_T6B_1V1" --split --horizontal --length 15

# 5. Lazer realm replay (hashed file in ~/.local/share/osu/files)
run_case "14_lazer_realm_15v"     v 18.0 25.0 1.0 6.2 none      -- --export "$R_LAZER_REALM"     --length 15

# 6. Pure DT (non-NC) replay: pitch kept, 1.5x speed
run_case "15_dt_hddt_15v"         v 18.0 25.0 1.5 6.2 rate15_dt -- --export "$R_HDDT"            --length 15

# 7. Project round-trip: --export --length 15 --save p.json, then --project p.json
PROJ_JSON="$OUT_ROOT/projects/roundtrip.json"
run_case "16_proj_save_15v"       v 18.0 25.0 1.0 6.2 none      -- --export "$R_T1_NOMOD" --length 15 --save "$PROJ_JSON"
run_case "17_proj_load_15v"       v 18.0 25.0 1.0 6.2 none      -- --project "$PROJ_JSON"

# Verify round-trip duration equality
if [[ -n "${CASE_DUR[16_proj_save_15v]:-}" && -n "${CASE_DUR[17_proj_load_15v]:-}" ]]; then
  RT_OK=$(python3 -c "a=float('${CASE_DUR[16_proj_save_15v]}'); b=float('${CASE_DUR[17_proj_load_15v]}'); print('PASS' if abs(a-b) <= 0.05 else f'FAIL({a}!={b})')")
  echo "=== Project round-trip duration match: $RT_OK (save=${CASE_DUR[16_proj_save_15v]}s vs load=${CASE_DUR[17_proj_load_15v]}s) ==="
  if [[ "$RT_OK" != "PASS" ]]; then
    FAIL_COUNT=$((FAIL_COUNT + 1))
  fi
else
  echo "=== Project round-trip duration match: FAIL (missing duration) ==="
  FAIL_COUNT=$((FAIL_COUNT + 1))
fi

# Optional GUI screenshot check (self-closing; never wrapped in timeout, never killed)
if [[ "$WITH_GUI" -eq 1 ]]; then
  GUI_PNG="$OUT_ROOT/gui_screenshot.png"
  echo "=== [gui_screenshot] capturing $GUI_PNG ==="
  CLIP_SCREENSHOT="$GUI_PNG" CLIP_OPEN="$R_T1_NOMOD" CLIP_SEEK=6000 "$BIN" >"$OUT_ROOT/logs/gui.out" 2>"$OUT_ROOT/logs/gui.log" || true
  if [[ -s "$GUI_PNG" ]]; then
    gdim=$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0:s=x "$GUI_PNG" 2>/dev/null || echo "err")
    echo "  -> GUI screenshot OK: $GUI_PNG ($gdim)"
  else
    echo "  -> GUI screenshot FAILED (missing or empty: $GUI_PNG)"
    FAIL_COUNT=$((FAIL_COUNT + 1))
  fi
fi

echo ""
echo "========================================"
echo "TESTPASS COMPLETE: PASS=$PASS_COUNT FAIL=$FAIL_COUNT"
echo "Summary TSV: $RESULTS_TSV"
echo "Frames:      $OUT_ROOT/frames/"
echo "Thumbnails:  $OUT_ROOT/thumbs/"
echo "Texts:       $OUT_ROOT/texts/"
echo "========================================"
[[ "$FAIL_COUNT" -eq 0 ]]
