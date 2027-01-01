"""Run after cargo build --features nvr. Uses an isolated SQLite database."""
from contextlib import closing
import json
import os
from pathlib import Path
import secrets
import socket
import sqlite3
import subprocess
import tempfile
import time
from urllib.request import Request, urlopen
from urllib.error import HTTPError

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "target/debug" / ("rust-nvr-scada.exe" if os.name == "nt" else "rust-nvr-scada")


def run(folder):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    config = folder / "import.toml"
    source = (ROOT / "config/integrated.toml").read_text(encoding="utf8")
    source = source.replace('id = "temperature"', 'id = "temperature"\nunit = 42\nperiod_ms = 123')
    config.write_text(source.replace("port = 8080", f'port = {port}\nrecording_dir = "video"'), encoding="utf8")
    env = {k: v for k, v in os.environ.items() if not k.startswith(("NVR_", "SCADA_"))}
    password = secrets.token_hex(16)
    widget = dict(key="tank1", type="meter", id="line1/temperature", name="Tank", x=10.0, y=20.0, w=205.0, h=112.0, max=100.0)
    video = dict(key="video1", type="video", id="", name="", x=0.0, y=200.0, w=480.0, h=300.0, max=100.0, links=["tank1"], split=4, cameras=["gate", ""])
    widgets = dict(page=dict(title="Main", width=1280, height=720, fit="meet"), widgets=[widget, video])

    def api(route, body=None, token=None):
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = "Bearer " + token
        data = None if body is None else json.dumps(body).encode()
        req = Request(f"http://127.0.0.1:{port}/api/{route}", data, headers)
        with urlopen(req, timeout=10) as response:
            return json.loads(response.read() or b"null")

    for first in (True, False):
        args = [APP]
        launch = env.copy()
        if first:
            args.append(config)
            launch.update(NVR_RTSP_URL="rtsp://127.0.0.1:1/test", NVR_RTSP_USER="camera", NVR_RTSP_PASSWORD=password)
        else:
            config.unlink()
        app = subprocess.Popen(args, cwd=folder, env=launch)
        try:
            for _ in range(100):
                assert app.poll() is None
                try:
                    with socket.create_connection(("127.0.0.1", port), timeout=0.1):
                        break
                except OSError:
                    time.sleep(0.1)
            login = api("login", {"name": "admin", "password": "admin"})
            assert login["role"] == "admin"
            token = login["token"]
            if first:
                api("scada/layout", widgets, token)
            assert api("scada/layout", token=token) == widgets
            styles = [dict(id="s1", name="Heat", look=dict(color="blue"), conditions=[
                dict(when="ge", value=80, look=dict(color="red", label="Hot", blink=True)),
                dict(point="line1/temperature", when="bad", look=dict(hidden=True))])]
            if first:
                assert api("scada/styles", token=token) == []
                api("scada/styles", styles, token)
            assert api("scada/styles", token=token) == styles
            def devices():
                return api("devices", token=token)

            def change(kind, action, name, **kwargs):
                body = dict(kind=kind, action=action, id=name, revision=devices()["revision"], **kwargs)
                api("devices", body, token)

            def rejects(status, operation):
                try:
                    operation()
                except HTTPError as error:
                    assert error.code == status, error
                else:
                    raise AssertionError("invalid request succeeded")

            assert "unit" not in devices()["plcs"][0]["tags"][0]
            assert "period_ms" not in devices()["plcs"][0]["tags"][0]
            if first:
                rejects(401, lambda: api("devices"))
                api("users", dict(name="reader", role="viewer", enabled=True, password=password), token)
                reader = api("login", dict(name="reader", password=password))["token"]
                rejects(403, lambda: api("devices", token=reader))
                rejects(403, lambda: api("scada/styles", styles, reader))
                assert api("scada/styles", token=reader) == styles
                for bad in (dict(name=""), dict(look=dict(color="url(x)")), dict(conditions=[dict(when="ge", value="a")]),
                            dict(conditions=[dict(when="bad", value=1)])):
                    rejects(422 if "look" in bad else 400, lambda: api("scada/styles", [styles[0] | bad], token))
                rejects(400, lambda: api("scada/styles", styles * 2, token))
                rejects(400, lambda: change("camera", "delete", "gate"))
                change("plc", "add", "", fields=dict(name="Auto",unit=2,tcp="127.0.0.1:2"))
                assert devices()["plcs"][-1]["id"] == "1"
                change("plc","delete","1")
                change("plc", "add", "", fields=dict(name="Pump",unit=7,tcp="127.0.0.1:1"))
                assert devices()["plcs"][-1]["id"] == "2"
                rejects(409, lambda: change("plc", "add", "2"))
                rejects(409, lambda: api("devices", dict(action="delete",kind="plc",id="2",revision=0),token))
                change("plc", "edit", "2", fields=dict(period_ms=750))
                change("tag", "add", "", plc="2", fields=dict(name="Flow", table="holding", address=2, kind="f32"))
                assert api("scada/names",token=token)["2/1"] == dict(plc="Pump",tag="Flow")
                rejects(400, lambda: change("tag","edit","1",plc="2",fields=dict(period_ms=100)))
                change("tag", "edit", "1", plc="2", fields=dict(scale=0.5,name="Flow rate"))
                alarm = dict(lolo=5, lo=10.5, hi=80, hihi=90, hysteresis=2, delay_ms=500, camera_id="gate", pre_seconds=10, post_seconds=20)
                for bad in (dict(lo=10, hi=5), dict(camera_id="gate"), dict(hi=5, camera_id="missing"), dict(discrete=True), dict(hi=5, hysteresis=-1)):
                    rejects(400, lambda: change("tag", "edit", "1", plc="2", fields=dict(alarm=bad)))
                change("tag", "edit", "1", plc="2", fields=dict(alarm=alarm))
                events = [dict(name="Lost", when="bad", delay_ms=5000), dict(name="Moved", when="change", value=2, record=True, camera_id="gate", pre_seconds=5, post_seconds=5)]
                for bad in (dict(name="HI", when="bad"), dict(name="x", when="eq", value="text"), dict(name="x", when="bad", camera_id="missing")):
                    rejects(400, lambda: change("tag", "edit", "1", plc="2", fields=dict(events=[bad])))
                change("tag", "edit", "1", plc="2", fields=dict(events=events))
                change("tag", "add", "", plc="2", fields=dict(name="Door", table="coil", address=0, kind="bool", alarm=dict(discrete=False)))
                assert devices()["storage"] == dict(retention_days=None, quota_bytes=None, used_bytes=0)
                for bad in (dict(retention_days=0), dict(retention_days=1.5), dict(quota_bytes=0), dict(low_space_bytes=1)):
                    rejects(400, lambda: change("storage", "edit", "", fields=bad))
                rejects(400, lambda: change("storage", "delete", ""))
                rejects(403, lambda: api("devices", dict(kind="storage", action="edit", revision=0, fields={}), reader))
                change("storage", "edit", "", fields=dict(retention_days=30, quota_bytes=500_000_000_000))
                rejects(400, lambda: change("camera", "add", "cam2", connection=dict(url="rtsp://invalid/test")))
                change("camera", "add", "cam2", connection=dict(url=f"rtsp://user:{password}@127.0.0.2:1/other"))
                assert devices()["cameras"][1]["allowed_ip"] == "127.0.0.2"
                change("camera", "edit", "cam2", connection=dict(url=f"rtsp://user:{password}@127.0.0.1:1/other"))
                change("camera", "edit", "cam2", fields=dict(segment_seconds=15))
                change("camera", "add", "", fields=dict(name="East"), connection=dict(url="rtsp://127.0.0.1:1/east"))
                assert devices()["cameras"][-1]["id"] == "1"
                change("camera", "delete", "1")
                change("camera", "add", "", fields=dict(name="West"), connection=dict(url="rtsp://127.0.0.1:1/west"))
                assert api("camera-names",token=token)["2"]=="West"
                assert password not in json.dumps(devices())
            else:
                saved = devices()
                assert saved["cameras"][1]["allowed_ip"] == "127.0.0.1"
                assert saved["cameras"][1]["segment_seconds"] == 15
                assert saved["plcs"][1]["period_ms"] == 750
                assert saved["plcs"][1]["name"]=="Pump"
                assert saved["plcs"][1]["unit"]==7
                assert saved["storage"] == dict(retention_days=30, quota_bytes=500_000_000_000, used_bytes=0)
                change("storage", "edit", "", fields=dict(retention_days=None))
                assert devices()["storage"]["retention_days"] is None
                assert devices()["storage"]["quota_bytes"] == 500_000_000_000
                assert saved["plcs"][1]["tags"][0]["alarm"] == alarm
                assert saved["plcs"][1]["tags"][1]["alarm"] == dict(discrete=False)
                assert saved["plcs"][1]["tags"][0]["events"] == [dict(name="Lost", when="bad", delay_ms=5000), dict(name="Moved", when="change", value=2, record=True, camera_id="gate", pre_seconds=5, post_seconds=5)]
                change("tag", "edit", "1", plc="2", fields=dict(alarm=None))
                assert "alarm" not in devices()["plcs"][1]["tags"][0]
                change("camera", "delete", "2")
                assert saved["plcs"][1]["tags"][0]["scale"] == 0.5
                assert saved["plcs"][1]["tags"][0]["name"] == "Flow rate"
                change("tag", "delete", "1", plc="2")
                change("plc", "delete", "2")
                change("camera", "delete", "cam2")
                assert len(devices()["plcs"]) == len(devices()["cameras"]) == 1
            assert (folder / "video/gate").is_dir()
            with closing(sqlite3.connect(folder / "monitor.db")) as db:
                assert db.execute("SELECT password_hash FROM users").fetchone()[0].startswith("$argon2id$")
                assert password.encode() not in db.execute("SELECT encrypted FROM camera_connections").fetchone()[0]
                assert "temperature" in db.execute("SELECT config_toml FROM system_settings").fetchone()[0]
        finally:
            app.terminate()
            app.wait(timeout=15)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory))
    print("Settings import, account, camera and layout restart OK")
