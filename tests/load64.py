"""Run with /usr/bin/python3 on Linux after cargo build --features nvr."""
import os
import re
import math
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
        log = folder/"recorder.log"
        env["NO_COLOR"]="1"
        with log.open("w") as output:
            app = subprocess.Popen([ROOT/"target/debug/rust-nvr-scada","test.toml"],
                                   env=env,cwd=folder,stdout=output,stderr=subprocess.STDOUT)
        try:
            for _ in range(12):
                time.sleep(5)
                assert app.poll() is None, log.read_text()[-1500:]
                with sqlite3.connect(folder/"monitor.db") as db:
                    print(db.execute("SELECT count(distinct camera_id),count(*),sum(size_bytes) FROM recordings WHERE status='complete'").fetchone(),flush=True)
            print(next(s for s in Path(f"/proc/{app.pid}/status").read_text().splitlines() if s.startswith("VmHWM")))
        finally:
            shutdown_start = time.monotonic()
            app.terminate()
            assert app.wait(timeout=40)==0
            print("shutdown seconds", time.monotonic() - shutdown_start)
        assert not list(folder.rglob("*.mp4.part")), "unfinished fragments after shutdown"
        with sqlite3.connect(folder/"monitor.db") as db:
            rows=db.execute("SELECT camera_id,count(*),sum(size_bytes),sum(end_utc_ms-start_utc_ms) FROM recordings WHERE status='complete' AND codec='h265' GROUP BY camera_id").fetchall()
            print(len(rows),min(r[1] for r in rows),max(r[1] for r in rows),sum(r[2] for r in rows)*8/sum(r[3] for r in rows),"kbps")
            events = log.read_text()
            assert "shutting down" in events
            for line in events.splitlines():
                if "WARN" in line or "ERROR" in line:
                    print(line)
            timings=sorted(int(t) for t in re.findall(r"index_us=(\d+)",events))
            assert timings, events[-1500:]
            print("index operations", len(timings), "p50/p95/p99/max ms",
                  [timings[math.ceil(q*len(timings))-1]/1000 for q in (.5,.95,.99,1)])
            assert len(rows)==64 and min(r[1] for r in rows)>=9
            assert db.execute("SELECT count(*) FROM recordings WHERE status!='complete'").fetchone()[0]==0
            assert len(timings)==2*sum(row[1] for row in rows)
            previous={}
            discontinuities=[]
            for camera,start,end,path,size in db.execute(
                    "SELECT camera_id,start_utc_ms,end_utc_ms,path,size_bytes "
                    "FROM recordings ORDER BY camera_id,start_utc_ms,id"):
                assert (folder/path).stat().st_size==size>0, path
                if camera in previous and start!=previous[camera]:
                    discontinuities.append((camera,start,start-previous[camera]))
                previous[camera]=end
            print("index discontinuities",len(discontinuities),discontinuities[:10])
            assert not discontinuities
            assert "recording gap, retrying" not in events
    finally:
        server.terminate()
        server.wait()
