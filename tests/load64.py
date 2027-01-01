"""Run with /usr/bin/python3 on Linux after cargo build --features nvr."""
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time
import secrets

ROOT = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory() as directory:
    folder = Path(directory)
    env = {k:v for k,v in os.environ.items() if not k.startswith("NVR_")}
    env.update(NVR_ADMIN_PASSWORD=secrets.token_hex(24), TEST_RTSP_PORT="18512", TEST_SHARED="1")
    config = "port=18513\n"
    for i in range(64):
        env[f"CAM{i}_URL"] = f"rtsp://127.0.0.1:18512/test?stream={i}"
        config += f'''[[cameras]]
id="cam{i}"
env_prefix="CAM{i}"
allowed_ip="127.0.0.1"
h265=true
segment_seconds=5
'''
    (folder/"test.toml").write_text(config)
    server = subprocess.Popen(["/usr/bin/python3",ROOT/"tests/rtsp_server.py"],env=env)
    try:
        time.sleep(1)
        assert server.poll() is None
        app = subprocess.Popen([ROOT/"target/debug/rust-nvr-scada","test.toml"],env=env,cwd=folder)
        try:
            for _ in range(12):
                time.sleep(5)
                assert app.poll() is None
                with sqlite3.connect(folder/"monitor.db") as db:
                    print(db.execute("SELECT count(distinct camera_id),count(*),sum(size_bytes) FROM recordings WHERE status='complete'").fetchone(),flush=True)
            print(next(s for s in Path(f"/proc/{app.pid}/status").read_text().splitlines() if s.startswith("VmHWM")))
        finally:
            app.terminate()
            assert app.wait(timeout=40)==0
        with sqlite3.connect(folder/"monitor.db") as db:
            rows=db.execute("SELECT camera_id,count(*),sum(size_bytes),sum(end_utc_ms-start_utc_ms) FROM recordings WHERE status='complete' AND codec='h265' GROUP BY camera_id").fetchall()
            print(len(rows),min(r[1] for r in rows),max(r[1] for r in rows),sum(r[2] for r in rows)*8/sum(r[3] for r in rows),"kbps")
            assert len(rows)==64 and min(r[1] for r in rows)>=9
    finally:
        server.terminate()
        server.wait()
