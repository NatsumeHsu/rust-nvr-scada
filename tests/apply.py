"""Changes cameras, PLCs and recording rules while the service runs, and checks that nothing else is disturbed.

Run after cargo build --features nvr. Needs GStreamer with gst-rtsp-server, x264enc and FFmpeg. Uses simulated
devices on free loopback ports and a temporary folder. Only the Python standard library is used.
"""
import base64
from contextlib import closing
import ctypes as c
import json
import os
from pathlib import Path
import signal
import socket
import socketserver
import sqlite3
import struct
import subprocess
import tempfile
import threading
import time
from urllib.request import Request, urlopen

from replay_sim import library

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "target/debug" / ("rust-nvr-scada.exe" if os.name == "nt" else "rust-nvr-scada")


def free():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Camera:
    """One RTSP server with a moving picture. Counts its clients."""
    loaded = None

    def __init__(self):
        cls = type(self)
        first = cls.loaded is None
        if first:
            cls.loaded = [library(name) for name in ("gstreamer-1.0", "gstrtspserver-1.0", "gobject-2.0", "glib-2.0")]
        gst, rtsp, gobject, glib = cls.loaded

        def call(lib, name, *args, result=c.c_void_p):
            function = getattr(lib, name)
            function.restype = result
            function.argtypes = [c.c_char_p if isinstance(a, bytes) else c.c_int if isinstance(a, int) else c.c_void_p for a in args]
            return function(*args)

        if first:
            call(gst, "gst_init", None, None)
        self.port, self.clients = free(), 0
        server = c.c_void_p(call(rtsp, "gst_rtsp_server_new"))
        call(rtsp, "gst_rtsp_server_set_address", server, b"127.0.0.1", result=None)
        call(rtsp, "gst_rtsp_server_set_service", server, str(self.port).encode(), result=None)
        factory = c.c_void_p(call(rtsp, "gst_rtsp_media_factory_new"))
        picture = ("( videotestsrc is-live=true pattern=ball ! video/x-raw,width=320,height=240,framerate=15/1 ! x264enc tune=zerolatency "
                   "speed-preset=ultrafast key-int-max=15 bitrate=200 ! rtph264pay name=pay0 pt=96 )")
        call(rtsp, "gst_rtsp_media_factory_set_launch", factory, picture.encode(), result=None)
        mounts = c.c_void_p(call(rtsp, "gst_rtsp_server_get_mount_points", server))
        call(rtsp, "gst_rtsp_mount_points_add_factory", mounts, b"/live", factory, result=None)

        def connected(*_):
            self.clients += 1
        self.keep = c.CFUNCTYPE(None, c.c_void_p, c.c_void_p, c.c_void_p)(connected)
        gobject.g_signal_connect_data.argtypes = [c.c_void_p, c.c_char_p, c.c_void_p, c.c_void_p, c.c_void_p, c.c_int]
        gobject.g_signal_connect_data(server, b"client-connected", c.cast(self.keep, c.c_void_p), None, None, 0)
        assert call(rtsp, "gst_rtsp_server_attach", server, None, result=c.c_uint)
        if first:
            loop = c.c_void_p(call(glib, "g_main_loop_new", None, 0))
            threading.Thread(target=call, args=(glib, "g_main_loop_run", loop), daemon=True).start()

    @property
    def connection(self):
        return dict(url=f"rtsp://127.0.0.1:{self.port}/live")


class Plc(socketserver.ThreadingTCPServer):
    """Register n holds n * 10. Counts its clients."""
    daemon_threads = True

    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            self.server.clients += 1
            try:
                with self.request.makefile("rb") as stream:
                    while len(ask := stream.read(12)) == 12:
                        start, count = struct.unpack(">HH", ask[8:])
                        data = struct.pack(f">{count}H", *(10 * (start + i) for i in range(count)))
                        self.request.sendall(ask[:4] + struct.pack(">H", 3 + len(data)) + ask[6:8] + bytes([len(data)]) + data)
            except ConnectionError:
                pass

    def __init__(self):
        super().__init__(("127.0.0.1", 0), self.Handler)
        self.clients = 0
        threading.Thread(target=self.serve_forever, daemon=True).start()


class Screen:
    """An open page. Collects the numbers of the settings that the service sends."""
    def __init__(self, port, token):
        self.numbers = []
        sock = socket.create_connection(("127.0.0.1", port))
        key = base64.b64encode(os.urandom(16)).decode()
        sock.sendall(f"GET /api/scada/ws HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        stream = sock.makefile("rb")
        assert b"101" in stream.readline()
        while stream.readline().strip():
            pass
        mask, text = os.urandom(4), token.encode()
        sock.sendall(bytes([0x81, 0x80 | len(text)]) + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(text)))
        threading.Thread(target=self.read, args=(stream,), daemon=True).start()

    def read(self, stream):
        while len(head := stream.read(2)) == 2:
            size = head[1]
            if size > 125:
                size = struct.unpack(">H" if size == 126 else ">Q", stream.read(2 if size == 126 else 8))[0]
            packet = stream.read(size)
            if head[0] & 15 == 1 and "settings" in (packet := json.loads(packet)):
                self.numbers.append(packet["settings"])


def wait(check, what, seconds=15):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if found := check():
            return found
        time.sleep(0.1)
    raise AssertionError(what)


def stop(app):
    """Asks the service to end, as Ctrl+C does."""
    if os.name != "nt":
        app.send_signal(signal.SIGTERM)
        assert app.wait(timeout=20) == 0
        return
    kernel = c.WinDLL("kernel32")
    kernel.FreeConsole()
    assert kernel.AttachConsole(app.pid)
    kernel.SetConsoleCtrlHandler(None, True)
    try:
        assert kernel.GenerateConsoleCtrlEvent(0, 0)
        assert app.wait(timeout=20) == 0
    finally:
        kernel.FreeConsole()
        kernel.AttachConsole(-1)


def check(api, port, folder):
    token = api("login", dict(name="admin", password="admin"))["token"]

    def devices():
        return api("devices", token=token)

    def change(kind, action, name="", **more):
        began = time.monotonic()
        api("devices", dict(kind=kind, action=action, id=name, revision=devices()["revision"], **more), token)
        return time.monotonic() - began

    def rows(sql, *values):
        with closing(sqlite3.connect(folder / "monitor.db", timeout=10)) as db:
            return db.execute(sql, values).fetchall()

    def records(name, count=1):
        done = "SELECT count(*) FROM recordings WHERE camera_id=? AND status='complete'"
        wait(lambda: rows(done, name)[0][0] >= count, f"camera {name} does not record: {rows('SELECT * FROM recordings')}")

    def values():
        return {f"{t['device']}/{t['tag']}": t["value"] for t in api("scada/tags", token=token) if t["quality"] == "Good"}

    def settled():
        state = devices()
        assert (state["applying"], state["problem"]) == (False, None), state
        return state

    gate, yard, other = Camera(), Camera(), Camera()
    first, second = Plc(), Plc()
    screen = Screen(port, token)
    assert api("cameras", token=token) == []

    # The first camera of a service that had none.
    change("camera", "add", fields=dict(name="Gate", segment_seconds=2), connection=gate.connection)
    assert api("cameras", token=token) == ["1"]
    records("1")
    # Everything else from here on must not disturb the first camera and the first PLC.
    change("plc", "add", fields=dict(name="One", tcp="127.0.0.1:%d" % first.server_address[1], period_ms=200))
    change("tag", "add", plc="1", fields=dict(name="Level", table="holding", address=4, kind="u16"))
    wait(lambda: values() == {"1/1": 40}, values())

    change("camera", "add", fields=dict(name="Yard", segment_seconds=2), connection=yard.connection)
    assert api("cameras", token=token) == ["1", "2"]
    records("2")
    # Another source closes the file first. Another name changes nothing at all.
    took = change("camera", "edit", "2", connection=other.connection)
    parts = rows("SELECT status,count(*) FROM recordings WHERE camera_id='2' GROUP BY status")
    settled()
    count = rows("SELECT count(*) FROM recordings WHERE camera_id='2' AND status='complete'")[0][0]
    records("2", count + 1)
    change("camera", "edit", "2", fields=dict(name="Back yard"))
    change("camera", "edit", "1", fields=dict(name="Main gate"))
    assert api("camera-names", token=token) == {"1": "Main gate", "2": "Back yard"}

    change("tag", "add", plc="1", fields=dict(name="Flow", table="holding", address=7, kind="u16", scale=0.5))
    change("plc", "add", fields=dict(name="Two", tcp="127.0.0.1:%d" % second.server_address[1], period_ms=200))
    change("tag", "add", plc="2", fields=dict(name="Speed", table="holding", address=1, kind="u16"))
    change("variable", "add", fields=dict(name="Sum", kind="number", formula="{1/1} + {2/3}"))
    wait(lambda: values() == {"1/1": 40, "1/2": 35, "2/3": 10, "var/4": 50}, values())
    change("variable", "delete", "4")
    change("plc", "delete", "2")
    assert settled()["plcs"][0]["id"] == "1"
    wait(lambda: values() == {"1/1": 40, "1/2": 35}, values())
    assert (first.clients, second.clients) == (1, 1)

    # A camera with a problem is reported, and does not keep the others from recording.
    blocked = folder / "video/blocked"
    blocked.write_text("not a folder")
    change("camera", "add", "blocked", connection=yard.connection)
    assert "blocked" in devices()["problem"] and not devices()["applying"]
    blocked.unlink()
    change("camera", "edit", "blocked", fields=dict(segment_seconds=2))
    settled()
    records("blocked")
    for name in ("blocked", "2"):
        change("camera", "delete", name)
        assert name not in api("cameras", token=token)
        found = rows("SELECT path,status FROM recordings WHERE camera_id=?", name)
        assert found and all(status == "complete" and Path(folder, path).is_file() for path, status in found), found
        assert not list((folder / "video" / name).glob("*.part"))

    # New rules count at once, for old files of cameras that are gone as well.
    old = folder / "video/2/1700000000000000000-00000000.mp4"
    old.write_bytes(b"1234")
    with closing(sqlite3.connect(folder / "monitor.db", timeout=10)) as db, db:
        db.execute("INSERT INTO recordings(camera_id,start_utc_ms,end_utc_ms,codec,path,size_bytes,status) VALUES('2',1,2,'h264','video/2/'||?,4,'complete')", (old.name,))
    time.sleep(1)
    assert old.exists()
    change("storage", "edit", fields=dict(retention_days=1))
    wait(lambda: not old.exists(), "the old file is still there", 5)

    # One connection and one line of time without a gap, whatever happened around it.
    records("1", 8)
    times = rows("SELECT start_utc_ms,end_utc_ms FROM recordings WHERE camera_id='1' AND status='complete' ORDER BY id")
    gaps = [b[0] - a[1] for a, b in zip(times, times[1:])]
    assert max(map(abs, gaps)) <= 1, gaps
    assert (gate.clients, other.clients, first.clients) == (1, 1, 1), (gate.clients, yard.clients, other.clients)
    wait(lambda: len(set(screen.numbers)) > 10, screen.numbers)
    assert screen.numbers == sorted(screen.numbers)
    print(f"{len(times)} files without a gap, changing a camera took {took:.1f} s {parts}, {len(set(screen.numbers))} changes shown")


def run(folder):
    port = free()
    (folder / "config").mkdir()
    (folder / "config/local.toml").write_text(f'port = {port}\nrecording_dir = "video"\n')
    env = {k: v for k, v in os.environ.items() if not k.startswith(("NVR_", "SCADA_"))}

    def api(route, body=None, token=None):
        headers = {"Content-Type": "application/json", "Authorization": f"Bearer {token}"}
        with urlopen(Request(f"http://127.0.0.1:{port}/api/{route}", body and json.dumps(body).encode(), headers), timeout=15) as response:
            return json.loads(response.read() or b"null")

    options = {}
    if os.name == "nt":
        # A console of its own, so that Ctrl+C reaches nobody else. Whoever started this test may ignore it.
        c.WinDLL("kernel32").SetConsoleCtrlHandler(None, False)
        hidden = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=0)
        options = dict(creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=hidden)
    with open(folder / "service.log", "wb") as log:
        app = subprocess.Popen([APP], cwd=folder, env=env, stdout=log, stderr=log, **options)
        try:
            def opened():
                assert app.poll() is None
                with socket.socket() as sock:
                    return sock.connect_ex(("127.0.0.1", port)) == 0
            wait(opened, "the service does not start")
            check(api, port, folder)
            stop(app)
            with closing(sqlite3.connect(folder / "monitor.db")) as db:
                left = db.execute("SELECT status,count(*) FROM recordings GROUP BY status").fetchall()
            assert [row[0] for row in left] == ["complete"], left
            assert not list((folder / "video").rglob("*.part"))
        except BaseException:
            text = (folder / "service.log").read_text(encoding="utf8", errors="replace")
            print("\n".join(line for line in text.splitlines() if "index updated" not in line)[-6000:])
            raise
        finally:
            if app.poll() is None:
                app.kill()
                app.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        run(Path(directory))
    print("Changes of cameras, PLCs and rules while running OK")
