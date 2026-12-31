"""Linux synthetic RTSP soak and crash test. Run in an isolated workspace."""
import argparse
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def camera(i):
    return subprocess.Popen(
        ["/usr/bin/python3", ROOT / "tests/rtsp_server.py"],
        env=dict(os.environ, TEST_RTSP_PORT=str(18600 + i)),
    )


def stop(process):
    if process.poll() is None:
        process.terminate()
        process.wait(timeout=20)


def run(folder, count, seconds):
    env = {k: v for k, v in os.environ.items() if not k.startswith("NVR_")}
    env["NVR_HEALTH_TOKEN"] = secrets.token_hex(32)
    config = "port=18503\n"
    for i in range(count):
        env[f"CAM{i}_URL"] = f"rtsp://127.0.0.1:{18600+i}/test"
        config += f'''[[cameras]]
id="cam{i}"
env_prefix="CAM{i}"
allowed_ip="127.0.0.1"
segment_seconds=2
'''
    (folder / "test.toml").write_text(config)
    servers = [camera(i) for i in range(count)]
    app = None

    def start():
        return subprocess.Popen(
            [ROOT / "target/debug/rust-nvr-scada", "test.toml"], cwd=folder, env=env
        )

    def totals():
        with sqlite3.connect(folder / "monitor.db") as db:
            return dict(db.execute("SELECT camera_id,count(*) FROM recordings WHERE status='complete' GROUP BY camera_id"))

    try:
        time.sleep(1)
        assert all(s.poll() is None for s in servers)
        app = start()
        time.sleep(8)
        before = totals()
        assert len(before) == count, before
        servers[0].kill()
        servers[0].wait()
        time.sleep(7)
        during = totals()
        assert all(during[c] > before[c] for c in before if c != "cam0")
        servers[0] = camera(0)
        time.sleep(12)
        assert totals()["cam0"] > during["cam0"]
        app.kill()
        app.wait()
        with sqlite3.connect(folder / "monitor.db") as db:
            path = db.execute("SELECT path FROM recordings WHERE status='complete' LIMIT 1").fetchone()[0]
            db.execute("DELETE FROM recordings WHERE path=?", (path,))
            assert db.execute("SELECT count(*) FROM recordings WHERE status='writing'").fetchone()[0]
        app = start()
        peak = 0
        started = time.monotonic()
        while time.monotonic() - started < seconds:
            time.sleep(2)
            assert app.poll() is None
            status = Path(f"/proc/{app.pid}/status").read_text().splitlines()
            peak = max(peak, int(next(x for x in status if x.startswith("VmHWM:")).split()[1]))
        stop(app)
        with sqlite3.connect(folder / "monitor.db") as db:
            assert db.execute("SELECT status,locked FROM recordings WHERE path=?", (path,)).fetchone() == ("complete",1)
            assert db.execute("SELECT count(*) FROM recordings WHERE status='quarantined'").fetchone()[0]
            assert not db.execute("SELECT count(*) FROM recordings WHERE status='writing'").fetchone()[0]
            for name, size in db.execute("SELECT path,size_bytes FROM recordings WHERE status='complete'"):
                assert (folder / name).stat().st_size == size > 0
        after = totals()
        assert all(after[c] >= during[c] + seconds // 2 - 2 for c in before)
        print("PASS", before, during, after, "peak recorder KiB", peak)
    finally:
        if app:
            stop(app)
        for server in servers:
            stop(server)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--count", type=int, default=4, choices=range(2,65))
    parser.add_argument("--seconds", type=int, default=60)
    args = parser.parse_args()
    if args.seconds < 10:
        parser.error("at least 10 seconds required")
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp), args.count, args.seconds)
