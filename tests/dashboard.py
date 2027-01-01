"""Run after cargo build --features nvr with Playwright, Chromium and the RTSP fixture."""
import json
import os
from pathlib import Path
import socket
import sqlite3
import subprocess
import tempfile
import threading
import time
from playwright.sync_api import sync_playwright
import modbus


def check(page, folder):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto("http://127.0.0.1:18506/")
    page.set_default_timeout(10000)
    assert page.evaluate("""() => new Promise(resolve => {
        const socket=new WebSocket('ws://'+location.host+'/api/scada/ws');
        socket.onopen=()=>socket.send('unauthorized');
        socket.onmessage=()=>resolve(false);
        socket.onclose=()=>resolve(true);
    })""")
    def sign_in():
        page.fill("#token", modbus.HEALTH)
        page.click("#login button")
        page.wait_for_function("document.querySelector('#connectNote').textContent.includes('影像已連線')")
        page.fill("#sToken", modbus.READ)
        page.click("#sLogin button")
    sign_in()
    page.wait_for_selector("#diagram g")
    page.click("#diagram", button="right")
    page.click("#designMode")
    page.dblclick('[data-tool="label"]')
    page.get_by_label("內容").fill("Tank 1")
    page.keyboard.press("Control+Enter")
    g = page.locator("#diagram [data-key=text2]")
    initial = g.get_attribute("transform")
    box = g.bounding_box()
    page.mouse.move(box["x"]+15, box["y"]+15)
    page.mouse.down()
    page.mouse.move(box["x"]+100, box["y"]+100, steps=5)
    page.mouse.up()
    assert g.get_attribute("transform") != initial
    page.keyboard.press("Control+a")
    page.click('[data-do="link"]')
    assert page.locator("#diagram .pipe").count() == 1
    page.evaluate("text => { ackToken.value = text }", modbus.ACK)
    with page.expect_response("**/api/scada/layout") as saved:
        page.click("#save")
    assert saved.value.status == 204
    with sqlite3.connect(folder / "monitor.db") as db:
        stored = db.execute("SELECT widgets FROM scada_layout WHERE id=1").fetchone()[0]
    assert "Tank 1" in stored and modbus.READ not in stored
    # Show a chart and the event list on a second page.
    layout = json.loads(stored)
    parts = [dict(key="history1", type="history", x=10, y=10, panel=dict(pens=[dict(id="line/temp")], minutes=15)),
             dict(key="alarmlog1", type="alarmlog", x=10, y=360, panel=dict())]
    layout["pages"].append(dict(id="p2", page=dict(title="Events", width=1280, height=720, fit="meet"),
                                widgets=[dict(id="", name="", w=1200, h=330) | part for part in parts]))
    saved = page.request.post("http://127.0.0.1:18506/api/scada/layout", data=layout,
                              headers={"Authorization": "Bearer " + modbus.ACK})
    assert saved.status == 204
    page.goto("about:blank")
    page.goto("http://127.0.0.1:18506/#p2")
    sign_in()
    page.wait_for_selector("[data-key=history1] .plot path")
    modbus.temperature = 950
    page.wait_for_selector("[data-key=alarmlog1] tbody button")
    page.wait_for_selector("#strip.on #stripLevel:text('高限')")
    page.fill("#ackToken", modbus.ACK)
    page.get_by_role("button", name="確認", exact=True).click()
    page.wait_for_function("document.querySelector('[data-key=alarmlog1] tbody').innerText.includes('已確認')")
    modbus.online.clear()
    page.wait_for_function("document.querySelector('[data-key=history1] .keys').innerText.includes('讀取失敗')")
    modbus.temperature = 500
    modbus.online.set()
    page.wait_for_function("document.querySelector('[data-key=alarmlog1] tbody').innerText.includes('已恢復')")
    with sqlite3.connect(folder / "monitor.db") as db:
        def protected():
            return db.execute("""SELECT count(*) FROM recordings r JOIN recording_events e
                ON e.recording_id=r.id JOIN alarms a ON e.event_id='alarm:'||a.id
                WHERE r.locked=1 AND r.end_utc_ms>a.raised_ms""").fetchone()[0]
        modbus.wait(protected)
        assert db.execute("""SELECT count(*) FROM recordings r JOIN recording_events e
            ON e.recording_id=r.id JOIN alarms a ON e.event_id='alarm:'||a.id
            WHERE r.locked=1 AND r.end_utc_ms<=a.raised_ms""").fetchone()[0]
    page.get_by_role("button", name="播放").first.click()
    page.wait_for_function("(v=>v.videoWidth>0 && v.currentTime>0)(document.querySelector('#film video'))")
    assert not errors, errors
    print("PASS WebSocket auth, SVG drag/save, trend, outage, ack, recovery, pre/post video and playback")


def run(folder):
    server = socket.socket()
    server.bind(("127.0.0.1", 0))
    server.listen()
    modbus.temperature = 400
    threading.Thread(target=modbus.tcp, args=(server,), daemon=True).start()
    (folder / "test.toml").write_text(f'''port=18506
[camera]
id="gate"
allowed_ip="127.0.0.1"
segment_seconds=2
[[scada.devices]]
id="line"
tcp="127.0.0.1:{server.getsockname()[1]}"
period_ms=100
unit=7
tags=[{{id="temp",table="holding",address=0,kind="u16",scale=0.1,alarm={{hi=80.0,camera_id="gate"}}}}]
''')
    env = {k: v for k, v in os.environ.items() if not k.startswith("NVR_")}
    env.update(NVR_HEALTH_TOKEN=modbus.HEALTH, SCADA_READ_TOKEN=modbus.READ,
               SCADA_ACK_TOKEN=modbus.ACK, NVR_RTSP_URL="rtsp://127.0.0.1:18779/test")
    camera = subprocess.Popen(["/usr/bin/python3", modbus.ROOT/"tests/rtsp_server.py"],
                              env=dict(os.environ, TEST_RTSP_PORT="18779"))
    try:
        time.sleep(1)
        assert camera.poll() is None
        app = subprocess.Popen([modbus.ROOT/"target/debug/rust-nvr-scada","test.toml"], cwd=folder,env=env)
        try:
            time.sleep(5)
            assert app.poll() is None
            with sync_playwright() as pw:
                browser = pw.chromium.launch(executable_path="/usr/bin/chromium")
                check(browser.new_page(), folder)
                browser.close()
        finally:
            app.terminate()
            app.wait(timeout=15)
    finally:
        camera.terminate()
        camera.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(Path(temp))
