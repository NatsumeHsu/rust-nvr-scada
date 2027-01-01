"""Simulated PLC and RTSP camera that show the same wall-clock signal.

python replay_sim.py plc 15021
python replay_sim.py camera 18555 h264|h265

The picture turns white and coil 0 turns on in the first 5 seconds of every 20.
Needs GStreamer with gst-rtsp-server. Only the Python standard library is used.
"""
import ctypes as c
import os
import socketserver
import struct
import sys
import threading
import time

CYCLE, WIDTH = 20, 5


def signal(now):
    return now % CYCLE < WIDTH


class Plc(socketserver.BaseRequestHandler):
    def handle(self):
        while True:
            data = b""
            while len(data) < 12:
                chunk = self.request.recv(12 - len(data))
                if not chunk:
                    return
                data += chunk
            head, function, start, count = data[:4], data[7], *struct.unpack(">HH", data[8:12])
            now = time.time()
            if function == 1:
                coils = [signal(now), not signal(now)]
                body = bytearray((count + 7) // 8)
                for i in range(count):
                    if start + i < len(coils) and coils[start + i]:
                        body[i // 8] |= 1 << i % 8
            else:
                level = 900 if signal(now) else int(300 + 15 * (now % CYCLE))
                values = [level, int(now % CYCLE * 10)]
                body = b"".join(struct.pack(">H", values[start + i] if start + i < 2 else 0) for i in range(count))
            reply = bytes([data[6], function, len(body)]) + bytes(body)
            self.request.sendall(head + struct.pack(">H", len(reply)) + reply)


def plc(port):
    socketserver.ThreadingTCPServer.allow_reuse_address = os.name != "nt"
    socketserver.ThreadingTCPServer.daemon_threads = True
    socketserver.ThreadingTCPServer(("127.0.0.1", port), Plc).serve_forever()


def library(name):
    if os.name == "nt":
        for folder in os.environ["PATH"].split(os.pathsep):
            path = os.path.join(folder, name + "-0.dll")
            if os.path.exists(path):
                os.add_dll_directory(folder)
                return c.CDLL(path)
        raise SystemExit("missing " + name)
    return c.CDLL("lib" + name + ".so.0")


def camera(port, codec):
    gst, rtsp = library("gstreamer-1.0"), library("gstrtspserver-1.0")
    gobject, glib = library("gobject-2.0"), library("glib-2.0")

    def call(lib, name, *args, result=c.c_void_p):
        function = getattr(lib, name)
        function.restype = result
        function.argtypes = [c.c_char_p if isinstance(a, bytes) else c.c_void_p if not isinstance(a, int) or a > 2**31 else c.c_long for a in args]
        return function(*args)

    call(gst, "gst_init", None, None)
    encode = {
        "h264": "x264enc tune=zerolatency speed-preset=veryfast key-int-max=15 bitrate=1000 ! rtph264pay",
        "h265": "x265enc tune=zerolatency speed-preset=ultrafast key-int-max=15 bitrate=1000 ! rtph265pay",
    }[codec]
    launch = (
        "( videotestsrc name=src is-live=true pattern=black ! video/x-raw,format=I420,width=640,height=360,framerate=15/1 "
        f"! clockoverlay halignment=center valignment=center font-desc=\"Sans 36\" ! {encode} name=pay0 pt=96 config-interval=1 )"
    )
    sources = []

    @c.CFUNCTYPE(None, c.c_void_p, c.c_void_p, c.c_void_p)
    def configure(_factory, media, _data):
        element = c.c_void_p(call(rtsp, "gst_rtsp_media_get_element", c.c_void_p(media)))
        sources.append(c.c_void_p(call(gst, "gst_bin_get_by_name", element, b"src")))

    server = c.c_void_p(call(rtsp, "gst_rtsp_server_new"))
    call(rtsp, "gst_rtsp_server_set_address", server, b"127.0.0.1", result=None)
    call(rtsp, "gst_rtsp_server_set_service", server, str(port).encode(), result=None)
    factory = c.c_void_p(call(rtsp, "gst_rtsp_media_factory_new"))
    call(rtsp, "gst_rtsp_media_factory_set_launch", factory, launch.encode(), result=None)
    connect = gobject.g_signal_connect_data
    connect.argtypes = [c.c_void_p, c.c_char_p, c.c_void_p, c.c_void_p, c.c_void_p, c.c_int]
    connect.restype = c.c_ulong
    connect(factory, b"media-configure", c.cast(configure, c.c_void_p), None, None, 0)
    mounts = c.c_void_p(call(rtsp, "gst_rtsp_server_get_mount_points", server))
    call(rtsp, "gst_rtsp_mount_points_add_factory", mounts, b"/test", factory, result=None)
    if not call(rtsp, "gst_rtsp_server_attach", server, None, result=c.c_uint):
        raise SystemExit("RTSP port unavailable")

    def paint():
        shown = {}
        while True:
            state = signal(time.time())
            for index, source in enumerate(list(sources)):
                if shown.get(index) != state:
                    call(gst, "gst_util_set_object_arg", source, b"pattern", b"white" if state else b"black", result=None)
                    shown[index] = state
            time.sleep(0.005)

    threading.Thread(target=paint, daemon=True).start()
    loop = c.c_void_p(call(glib, "g_main_loop_new", None, c.c_void_p(0)))
    call(glib, "g_main_loop_run", loop, result=None)


if __name__ == "__main__":
    if sys.argv[1] == "plc":
        plc(int(sys.argv[2]))
    else:
        camera(int(sys.argv[2]), sys.argv[3])
