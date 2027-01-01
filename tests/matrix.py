"""Exercise the camera wall with four independent local RTSP servers."""
from pathlib import Path
import os
import secrets
import subprocess
import tempfile
import time

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]


def check(browser, key):
    page = browser.new_page()
    page.goto("http://127.0.0.1:18504/")
    page.fill("#token", key)
    page.click("form button")
    page.click("#videoTab")
    page.wait_for_selector("#list button", timeout=10000)
    if "TEST_ICE_URL" in os.environ:
        page.click("summary")
        page.fill("#ice", os.environ["TEST_ICE_URL"])
        page.fill("#user", os.environ.get("TEST_ICE_USER", ""))
        page.fill("#pass", os.environ.get("TEST_ICE_PASSWORD", ""))
    page.select_option("#layout", "4")
    page.wait_for_function("""() => {
        const players = [...document.querySelectorAll('#wall video')];
        return players.length === 4 && players.every(v=> v.videoWidth && v.currentTime > 0.2)
    }""", timeout=20000)
    page.click("#stop")
    page.select_option("#camera", "source3")
    page.wait_for_selector("#list button:has-text('source3')")
    assert all("source3" in row for row in page.locator("#list button").all_text_contents())
    page.locator("#list button").first.click()
    page.wait_for_function("player.src.startsWith('blob:') && player.currentTime > 0.1")
    for size in [9, 16, 36, 64]:
        page.select_option("#layout", str(size))
        assert page.locator("#wall .tile").count() == size
        page.click("#stop")
    print("PASS: four video streams, filtered playback, all matrix sizes")


def run(folder):
    env = {k: v for k, v in os.environ.items() if not k.startswith("NVR_")}
    env["NVR_HEALTH_TOKEN"] = secrets.token_hex(32)
    config = "port=18504\n"
    servers = []
    try:
        for i in range(4):
            servers.append(subprocess.Popen(
                ["/usr/bin/python3", ROOT / "tests/rtsp_server.py"],
                env=dict(os.environ, TEST_RTSP_PORT=str(18700+i)),
            ))
            env[f"MATRIX{i}_URL"] = f"rtsp://127.0.0.1:{18700+i}/test"
            config += f'''[[cameras]]
id="source{i}"
env_prefix="MATRIX{i}"
allowed_ip="127.0.0.1"
segment_seconds=2
'''
        (folder / "test.toml").write_text(config)
        time.sleep(1)
        assert all(s.poll() is None for s in servers)
        app = subprocess.Popen([ROOT / "target/debug/rust-nvr-scada", "test.toml"], cwd=folder, env=env)
        try:
            time.sleep(5)
            assert app.poll() is None
            with sync_playwright() as pw:
                browser = pw.chromium.launch(executable_path="/usr/bin/chromium")
                check(browser, env["NVR_HEALTH_TOKEN"])
                browser.close()
        finally:
            app.terminate()
            app.wait(timeout=20)
    finally:
        for server in servers:
            server.terminate()
            server.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
