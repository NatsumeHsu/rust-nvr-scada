"""Exercise the camera wall with four independent local RTSP servers."""
from pathlib import Path
import json
import os
import secrets
import subprocess
import tempfile
import time
from urllib.request import Request, urlopen

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]


def check(browser, password):
    page = browser.new_page()
    page.goto("http://127.0.0.1:18504/")
    page.fill("#signIn [name=username]", "admin")
    page.fill("#signIn [name=password]", password)
    if "TEST_ICE_URL" in os.environ:
        page.click("#iceBox summary")
        page.fill("#ice", os.environ["TEST_ICE_URL"])
        page.fill("#user", os.environ.get("TEST_ICE_USER", ""))
        page.fill("#pass", os.environ.get("TEST_ICE_PASSWORD", ""))
    page.click("#signIn button.primary")
    page.wait_for_selector(".videoBox video")
    page.wait_for_function("""() => {
        const players = [...document.querySelectorAll('.videoBox video')];
        return players.length === 4 && players.every(v => v.videoWidth && v.currentTime > 0.2)
    }""", timeout=20000)
    page.click("#diagram", button="right")
    page.click("#pageNav button:has-text('Playback')")
    page.wait_for_selector(".track i:not(.head)")
    assert page.locator(".videoBox").count() == 0
    assert page.locator("[data-key=player1] select").first.input_value() == "source3"
    page.locator(".track i:not(.head)").first.click()
    page.wait_for_function("(v => v.src.startsWith('blob:') && v.currentTime > 0.1)(document.querySelector('.film video'))")
    print("PASS: four video graphics, page change, playback")


def layout():
    """Four pictures on the first page and the recordings of one camera on the second."""
    def page(number, title, widgets):
        return dict(id=f"p{number}", page=dict(title=title, width=1280, height=720, fit="meet"), widgets=widgets)
    videos = [dict(key=f"video{i}", type="video", id="", name="", x=i % 2 * 640, y=i // 2 * 360, w=640, h=360,
                   video=dict(camera=f"source{i}")) for i in range(4)]
    player = dict(key="player1", type="player", id="", name="", x=0, y=0, w=1280, h=720, panel=dict(camera="source3"))
    return dict(pages=[page(1, "Live", videos), page(2, "Playback", [player])])


def save(url, password, pages):
    def post(route, body, **headers):
        request = Request(url + route, json.dumps(body).encode(), {"Content-Type": "application/json", **headers})
        with urlopen(request, timeout=10) as response:
            return response.read()
    token = json.loads(post("login", dict(name="admin", password=password)))["token"]
    post("scada/layout", pages, Authorization="Bearer " + token)


def run(folder):
    env = {k: v for k, v in os.environ.items() if not k.startswith("NVR_")}
    env["NVR_ADMIN_PASSWORD"] = secrets.token_hex(16)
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
            save("http://127.0.0.1:18504/api/", env["NVR_ADMIN_PASSWORD"], layout())
            with sync_playwright() as pw:
                browser = pw.chromium.launch(executable_path="/usr/bin/chromium")
                check(browser, env["NVR_ADMIN_PASSWORD"])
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
