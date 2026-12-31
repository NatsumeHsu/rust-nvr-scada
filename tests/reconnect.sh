#!/usr/bin/env bash
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo build --locked --features nvr
temp=$(mktemp -d)
cd "$temp"
export NVR_RTSP_URL=rtsp://127.0.0.1:8554/test
export NVR_HEALTH_TOKEN=$(openssl rand -hex 32)
unset NVR_RTSP_USER NVR_RTSP_PASSWORD
printf 'port=18500\n[camera]\nid="test"\nallowed_ip="127.0.0.1"\nsegment_seconds=2\n' > test.toml
cleanup() {
    if [[ -n ${app:-} ]]; then kill -TERM "$app" || true; wait "$app" || true; fi
    if [[ -n ${server:-} ]]; then kill "$server" || true; wait "$server" || true; fi
    rm -rf "$temp"
}
trap cleanup EXIT
start_camera() {
    /usr/bin/python3 "$root/tests/rtsp_server.py" &
    server=$!
    sleep 1
    kill -0 "$server"
}
start_camera
"$root/target/debug/rust-nvr-scada" test.toml &
app=$!
sleep 6
kill -KILL "$server"
wait "$server" || true
server=
sleep 3
start_camera
sleep 9
kill -TERM "$app"
wait "$app"
app=
/usr/bin/python3 - <<'PY'
import pathlib, sqlite3, subprocess
rows = sqlite3.connect("monitor.db").execute(
    "SELECT path,size_bytes,status FROM recordings ORDER BY id"
).fetchall()
assert len({path.split("-")[0] for path, _, _ in rows}) >= 2, rows
for path, size, status in rows:
    assert status == "complete" and pathlib.Path(path).stat().st_size == size > 0
    codec = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries",
        "stream=codec_name", "-of", "csv=p=0", path], text=True)
    assert codec.strip() == "h264"
print("Verified", len(rows), "H.264 segments across reconnect")
PY
