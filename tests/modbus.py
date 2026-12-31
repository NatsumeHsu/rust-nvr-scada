"""Linux local-only Modbus integration test. Requires cargo build, no PLC."""
import json
import os
from pathlib import Path
import pty
import secrets
import socket
import struct
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
READ, ACK, HEALTH = (secrets.token_hex(32) for _ in range(3))
errors = []
online = threading.Event()
online.set()
temperature = 950
split = False
requests = []


def tcp(listener):
    while True:
        client, _ = listener.accept()
        with client, client.makefile("rb") as stream:
            while packet := stream.read(12):
                if not online.is_set():
                    break
                seq, protocol, length, unit, fc, addr, count = struct.unpack(">HHHBBHH", packet)
                requests.append((unit, fc, addr, count))
                if (protocol, length, unit, fc) != (0, 6, 7, 3):
                    errors.append(packet)
                    return
                if split and count > 1:
                    response = bytes([unit, fc | 128, 2])
                else:
                    data = struct.pack(">HH", temperature, 42)[2 * addr:2 * (addr + count)]
                    response = bytes([unit, fc, len(data)]) + data
                client.sendall(struct.pack(">HHH", seq, 0, len(response)) + response)


def crc(data):
    val = 65535
    for byte in data:
        val ^= byte
        for _ in range(8):
            val = (val >> 1) ^ (0xA001 if val & 1 else 0)
    return struct.pack("<H", val)


def rtu(master):
    while True:
        packet = b""
        while len(packet) < 8:
            packet += os.read(master, 8 - len(packet))
        if packet[:6] != bytes([8, 2, 0, 10, 0, 1]) or packet[6:] != crc(packet[:6]):
            errors.append(packet)
            return
        response = bytes([8, 2, 1, 1])
        os.write(master, response + crc(response))


def wait(check):
    until = time.monotonic() + 8
    while time.monotonic() < until:
        assert not errors, errors
        try:
            if result := check():
                return result
        except (urllib.error.URLError, KeyError, IndexError):
            pass
        time.sleep(0.05)
    raise AssertionError("condition timed out")


def run(folder):
    global temperature, split
    master, slave = pty.openpty()
    server = socket.socket()
    server.bind(("127.0.0.1", 0))
    server.listen()
    with socket.socket() as http:
        http.bind(("127.0.0.1", 0))
        port = http.getsockname()[1]
    for fn, arg in [(tcp, server), (rtu, master)]:
        threading.Thread(target=fn, args=(arg,), daemon=True).start()
    config = folder / "test.toml"
    config.write_text(f'''port={port}
[[scada.devices]]
id="line"
tcp="127.0.0.1:{server.getsockname()[1]}"
period_ms=100
timeout_ms=250
tags=[
 {{id="heat",unit=7,table="holding",address=0,kind="i16",scale=0.1,deadband=1.0,alarm={{hi=80.0,hihi=90.0,lo=10.0,lolo=5.0,hysteresis=2.0,delay_ms=100}}}},
 {{id="count",unit=7,table="holding",address=1,kind="u16"}}
]
[[scada.devices]]
id="serial"
serial="{os.ttyname(slave)}"
period_ms=100
timeout_ms=250
tags=[{{id="open",unit=8,table="discrete",address=10,kind="bool",alarm={{discrete=true}}}}]
''')
    env = dict(os.environ, SCADA_READ_TOKEN=READ, SCADA_ACK_TOKEN=ACK, NVR_HEALTH_TOKEN=HEALTH)

    def start():
        return subprocess.Popen([ROOT / "target/debug/rust-nvr-scada", config], env=env, cwd=folder)

    def api(path, token=READ, method="GET"):
        req = urllib.request.Request(f"http://127.0.0.1:{port}/api/scada/{path}", method=method)
        req.add_header("Authorization", "Bearer " + token)
        with urllib.request.urlopen(req, timeout=2) as response:
            return json.load(response) if response.status == 200 else response.status

    def current():
        return {row["tag"]: row for row in api("tags")}

    app = start()
    try:
        wait(lambda: len(api("alarms")) == 3)
        assert current()["open"]["value"] is True and current()["heat"]["value"] == 95
        assert set(requests) == {(7, 3, 0, 2)}, requests
        alarms = api("alarms?device=line")
        assert {row["level"] for row in alarms} == {"HI", "HIHI"}
        action = f"alarms/{alarms[0]['id']}/ack"
        for path, token, method, status in [("tags", HEALTH, "GET", 401), (action, READ, "POST", 403)]:
            try:
                api(path, token, method)
                raise AssertionError("unexpected access")
            except urllib.error.HTTPError as exc:
                assert exc.code == status
        assert api(action, ACK, "POST") == 204
        assert api("alarms?device=line")[0]["ack_ms"]
        assert len(api("tags?device=line&offset=1")) == 1
        online.clear()
        wait(lambda: current()["heat"]["quality"] == "Bad")
        assert current()["heat"]["value"] is None
        last = current()["open"]["utc_ms"]
        wait(lambda: current()["open"]["utc_ms"] > last)
        assert all(a["cleared_ms"] is None for a in api("alarms"))
        app.terminate()
        assert app.wait(timeout=5) == 0
        online.set()
        temperature = 890
        split = True
        app = start()
        wait(lambda: current()["heat"]["value"] == 89)
        assert (7, 3, 1, 1) in requests and current()["count"]["value"] == 42
        assert len(api("alarms")) == 3
        assert all(a["cleared_ms"] is None for a in api("alarms"))
        split = False
        temperature = 500
        wait(lambda: all(a["cleared_ms"] for a in api("alarms?device=line")))
        temperature = 20
        wait(lambda: len(api("alarms")) == 5)
        rows = api("history?device=line&tag=heat&from=0&to=9999999999999")
        assert any(row["quality"] == "Bad" and row["value"] is None for row in rows)
        assert {a["level"] for a in api("alarms")} == {"HIHI","HI","LO","LOLO","DISCRETE"}
        print("PASS TCP batches, RTU, exceptions, outage, restart, alarms, access, history")
    finally:
        app.terminate()
        app.wait(timeout=5)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(Path(temp))
