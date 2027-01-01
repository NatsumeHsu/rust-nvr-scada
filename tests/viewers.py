"""Run after cargo build --features nvr on Linux with Chromium and Playwright."""
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import tempfile
import time

from playwright.sync_api import sync_playwright

from matrix import save

ROOT = Path(__file__).resolve().parents[1]
PASSWORD = secrets.token_hex(16)


def watch(browser):
    page = browser.new_page()
    page.goto("http://127.0.0.1:18501/")
    page.fill("#signIn [name=username]", "admin")
    page.fill("#signIn [name=password]", PASSWORD)
    if "TEST_ICE_URL" in os.environ:
        page.click("#iceBox summary")
        page.fill("#ice", os.environ["TEST_ICE_URL"])
        page.fill("#user", os.environ.get("TEST_ICE_USER", ""))
        page.fill("#pass", os.environ.get("TEST_ICE_PASSWORD", ""))
    page.click("#signIn button.primary")
    page.wait_for_function("(v => v && v.videoWidth > 0 && v.currentTime > 0.2)(document.querySelector('.videoBox video'))", timeout=15000)
    return page


def count(db):
    return db.execute("SELECT count(*) FROM recordings WHERE status='complete'").fetchone()[0]


def exercise(folder):
    with sync_playwright() as pw, sqlite3.connect(folder / "monitor.db") as db:
        browser = pw.chromium.launch(executable_path="/usr/bin/chromium")
        first = watch(browser)
        second = watch(browser)
        stamp = second.evaluate("document.querySelector('.videoBox video').currentTime")
        assert first.evaluate("document.querySelector('.videoBox video').currentTime") > 0
        before = count(db)
        first.close()
        second.wait_for_function("t => document.querySelector('.videoBox video').currentTime > t + 3", arg=stamp, timeout=9000)
        assert count(db) > before
        second.evaluate("openRecordings('lab')")
        second.locator(".extra .track i:not(.head)").first.click()
        second.wait_for_function("(v => v.src.startsWith('blob:') && v.currentTime > 0.1)(document.querySelector('.extra video'))")
        browser.close()
        print("Two viewers, continued recording, and playback OK")


def run(folder):
    config = folder / "camera.toml"
    config.write_text('port=18501\n[camera]\nid="lab"\nallowed_ip="127.0.0.1"\nsegment_seconds=2\n')
    env = {k: v for k, v in os.environ.items() if not k.startswith("NVR_")}
    env.update(NVR_ADMIN_PASSWORD=PASSWORD, NVR_RTSP_URL="rtsp://127.0.0.1:8554/test")
    camera = subprocess.Popen(["/usr/bin/python3", ROOT / "tests/rtsp_server.py"])
    try:
        time.sleep(1)
        assert camera.poll() is None
        app = subprocess.Popen([ROOT / "target/debug/rust-nvr-scada", config], cwd=folder, env=env)
        try:
            time.sleep(5)
            assert app.poll() is None
            video = dict(key="video1", type="video", id="", name="", x=0, y=0, w=1280, h=720, video=dict(camera="lab"))
            page = dict(title="Live", width=1280, height=720, fit="meet")
            save("http://127.0.0.1:18501/api/", PASSWORD, dict(pages=[dict(id="p1", page=page, widgets=[video])]))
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
