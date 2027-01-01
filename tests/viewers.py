"""Run after cargo build --features nvr on Linux with Chromium and Playwright."""
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import time

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
TOKEN = secrets.token_hex(32)


def watch(browser):
    page = browser.new_page()
    page.goto("http://127.0.0.1:18501/")
    page.fill("#token", TOKEN)
    page.click("form button")
    page.click("#videoTab")
    page.wait_for_selector("#list button", timeout=10000)
    if "TEST_ICE_URL" in os.environ:
        page.click("summary")
        page.fill("#ice", os.environ["TEST_ICE_URL"])
        page.fill("#user", os.environ.get("TEST_ICE_USER", ""))
        page.fill("#pass", os.environ.get("TEST_ICE_PASSWORD", ""))
    page.click("#live")
    page.wait_for_function("player.videoWidth > 0 && player.currentTime > 0.2", timeout=15000)
    return page


def count(db):
    return db.execute("SELECT count(*) FROM recordings WHERE status='complete'").fetchone()[0]


def exercise(folder):
    with sync_playwright() as pw, sqlite3.connect(folder / "monitor.db") as db:
        browser = pw.chromium.launch(executable_path="/usr/bin/chromium")
        first = watch(browser)
        second = watch(browser)
        stamp = second.evaluate("player.currentTime")
        assert first.evaluate("player.currentTime") > 0
        before = count(db)
        first.close()
        second.wait_for_function("t => player.currentTime > t + 3", arg=stamp, timeout=9000)
        assert count(db) > before
        second.click("#list button:first-of-type")
        second.wait_for_function("player.src.startsWith('blob:') && player.currentTime > 0.1")
        browser.close()
        print("Two viewers, continued recording, and playback OK")


def run(folder):
    config = folder / "camera.toml"
    config.write_text('port=18501\n[camera]\nid="lab"\nallowed_ip="127.0.0.1"\nsegment_seconds=2\n')
    env = {k: v for k, v in os.environ.items() if not k.startswith("NVR_")}
    env.update(NVR_HEALTH_TOKEN=TOKEN, NVR_RTSP_URL="rtsp://127.0.0.1:8554/test")
    camera = subprocess.Popen(["/usr/bin/python3", ROOT / "tests/rtsp_server.py"])
    try:
        time.sleep(1)
        assert camera.poll() is None
        app = subprocess.Popen([ROOT / "target/debug/rust-nvr-scada", config], cwd=folder, env=env)
        try:
            time.sleep(5)
            assert app.poll() is None
            exercise(folder)
        finally:
            app.terminate()
            app.wait(timeout=15)
    finally:
        camera.terminate()
        camera.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
