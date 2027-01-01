"""Simulated water works: one Modbus TCP PLC and three RTSP cameras.

python plant_sim.py            all of it, on the loopback address only
PLC      127.0.0.1:15020, unit 1
Cameras  rtsp://127.0.0.1:18554/tank, /pumps and /gate

Values and pictures follow the same clock: the level in the tank picture is the
level that the PLC reports, and the fans turn while the pumps run. Needs FFmpeg
with libx264 and GStreamer with gst-rtsp-server. Only the Python standard
library is used.
"""
import ctypes as c
import math
import os
from pathlib import Path
import shutil
import socketserver
import struct
import subprocess
import threading
import time

from replay_sim import library

ART = Path(__file__).with_name("plant_sim")
CYCLE = 300
# RTP uses even ports and the odd ones after them.
PLC_PORT, RTSP_PORT, VIDEO_PORT = 15020, 18554, 18562


def state(now):
    """Everything the PLC reports. The same conditions appear in the video filters below."""
    u, turn = now % CYCLE, int(now // CYCLE)

    def wave(size, *periods):
        return size * sum(math.sin(2 * math.pi * now / p) for p in periods) / len(periods)

    filling = u < 150
    level = 40 + 48 * u / 150 if filling else 88 - 48 * (u - 150) / 150
    fault = turn % 4 == 0 and 200 <= u < 215
    one, two = u < 200, 120 <= u
    running = one + two
    flow_in = 46 + wave(1.5, 7, 19) if filling else 0
    flow_out = running * 21 + wave(1, 11, 23) if running else 0
    clear = 62 + 10 * math.sin(2 * math.pi * (now / CYCLE - 0.2))
    day = now - time.mktime(time.localtime(now)[:3] + (0, 0, 0, 0, 0, -1))
    made = day / 3600 * 28.5
    registers = [
        level * 10, flow_in * 10, clear * 10, (2.1 + 1.15 * running + wave(0.05, 13, 31)) * 100, flow_out * 10,
        (0.55 + 0.25 * math.sin(2 * math.pi * now / 900) + (0.45 if 20 <= u < 50 else 0)) * 100,
        (7.25 + wave(0.08, 240, 77)) * 100, (0.62 + wave(0.07, 310, 91)) * 100,
        (18.4 + wave(0.4, 9, 17)) * 10 if one else 0, (43 + 9 * math.sin(2 * math.pi * (now / CYCLE - 0.15))) * 10,
        int(made) >> 16, int(made) & 0xffff, (7.5 + 11.2 * running + wave(0.3, 8, 21)) * 10,
    ]
    coils = [filling, one, two, filling, 240 <= u < 270, True, 60 <= u < 90, fault]
    return [max(0, min(65535, int(round(v)))) for v in registers], coils


class Plc(socketserver.BaseRequestHandler):
    def handle(self):
        while True:
            data = b""
            while len(data) < 12:
                chunk = self.request.recv(12 - len(data))
                if not chunk:
                    return
                data += chunk
            function, start, count = data[7], *struct.unpack(">HH", data[8:12])
            registers, coils = state(time.time())
            if function in (1, 2):
                body = bytearray((count + 7) // 8)
                for i in range(count):
                    if start + i < len(coils) and coils[start + i]:
                        body[i // 8] |= 1 << i % 8
            elif function in (3, 4):
                body = b"".join(struct.pack(">H", registers[start + i] if start + i < len(registers) else 0) for i in range(count))
            else:
                # Read only, like the service that uses it.
                self.request.sendall(data[:4] + struct.pack(">H", 3) + bytes([data[6], function | 0x80, 1]))
                continue
            reply = bytes([data[6], function, len(body)]) + bytes(body)
            self.request.sendall(data[:4] + struct.pack(">H", len(reply)) + reply)


def scene(name, now):
    """Pictures and filters of one camera. The last output is [v]."""
    u = f"mod(t+{now % CYCLE:.3f},{CYCLE})"
    if name == "tank":
        level = f"if(lt({u},150),40+48*{u}/150,88-48*({u}-150)/150)"
        return ["tank_back", "tank_water", "tank_front"], f"[0][1]overlay=540:'570-4*({level})':eval=frame[a];[a][2]overlay[v]"
    if name == "pumps":
        runs = [f"lt({u},200)", f"gte({u},120)"]
        graph, last = "", "0"
        for i, run in enumerate(runs):
            x = 150 + 560 * i
            # The angle is a multiple of a sixth while stopped, where the fan looks the same.
            graph += (f"[{1 + 3 * i}]rotate='if({run},7*t,0)':c=none[f{i}];[{last}][f{i}]overlay={x + 30}:410[a{i}];"
                      f"[a{i}][{2 + 3 * i}]overlay={x + 386}:362[b{i}];[b{i}][{3 + 3 * i}]overlay={x + 386}:362:enable='{run}'[c{i}];")
            last = f"c{i}"
        return ["pump_back"] + ["pump_fan", "lamp_off", "lamp_on"] * 2, graph + f"[{last}]null[v]"
    return ["gate_back", "truck", "gate_post", "gate_bar", "gate_bar"], (
        f"[0][1]overlay='-420+1750*({u}-62)/26':430:eval=frame:enable='between({u},62,88)'[a];[a][2]overlay[b];"
        f"[b][3]overlay=330:430:enable='not(between({u},60,90))'[d];[4]transpose=1[up];[d][up]overlay=946:-196:enable='between({u},60,90)'[v]")


def job():
    """A Windows job that ends its processes when this program ends, however that happens."""
    if os.name != "nt":
        return None
    kernel = c.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.restype = c.c_void_p
    handle = kernel.CreateJobObjectW(None, None)
    # JOBOBJECT_EXTENDED_LIMIT_INFORMATION with only KILL_ON_JOB_CLOSE set.
    limits = (c.c_ubyte * (144 if c.sizeof(c.c_void_p) == 8 else 112))()
    struct.pack_into("<I", limits, 16, 0x2000)
    if not kernel.SetInformationJobObject(c.c_void_p(handle), 9, limits, len(limits)):
        raise c.WinError(c.get_last_error())
    return kernel, handle


JOB = job()


def end_with_us(child):
    if JOB:
        JOB[0].AssignProcessToJobObject(c.c_void_p(JOB[1]), c.c_void_p(int(child._handle)))


def film(number, name):
    """Draws one camera without end and sends it to the RTSP server."""
    while True:
        now = time.time()
        files, graph = scene(name, now)
        # Each picture is decoded once and repeated, which keeps the load low.
        files += ["digits", f"title{number}"]
        graph = graph.replace("[v]", "[view]")
        for i in range(len(files)):
            graph = graph.replace(f"[{i}]", f"[p{i}]")
        graph = "".join(f"[{i}]loop=-1:1,setpts=N/10/TB,fps=10[p{i}];" for i in range(len(files))) + graph
        clock = time.localtime(now)
        seconds = f"mod(t+{clock.tm_hour * 3600 + clock.tm_min * 60 + clock.tm_sec + now % 1:.3f},86400)"
        n = len(files) - 2
        digits = [f"floor({seconds}/36000)", f"mod(floor({seconds}/3600),10)", None, f"mod(floor({seconds}/600),6)",
                  f"mod(floor({seconds}/60),10)", None, f"mod(floor({seconds}/10),6)", f"mod(floor({seconds}),10)"]
        graph += f";[p{n}]split=8" + "".join(f"[s{i}]" for i in range(8))
        for i, digit in enumerate(digits):
            graph += f";[s{i}]crop=30:48:0:{480 if digit is None else chr(39) + '48*' + digit + chr(39)}[t{i}]"
        graph += ";" + "".join(f"[t{i}]" for i in range(8)) + "hstack=8[time];[view][time]overlay=1020:22[w]"
        graph += f";[w][p{n + 1}]overlay=20:20,format=yuv420p,realtime[out]"
        command = [shutil.which("ffmpeg") or "ffmpeg", "-nostdin", "-v", "error"]
        for file in files:
            command += ["-i", str(ART / f"{file}.png")]
        command += ["-filter_complex", graph, "-map", "[out]", "-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency",
                    "-threads", "2", "-g", "10", "-crf", "27", "-maxrate", "900k", "-bufsize", "900k", "-bsf:v", "dump_extra",
                    "-f", "rtp", "-sdp_file", os.devnull, f"rtp://127.0.0.1:{VIDEO_PORT + 2 * (number - 1)}?pkt_size=1200"]
        child = subprocess.Popen(command)
        end_with_us(child)
        child.wait()
        print(f"camera {name} stopped, starting again", flush=True)
        time.sleep(2)


def cameras(names):
    gst, rtsp, glib = library("gstreamer-1.0"), library("gstrtspserver-1.0"), library("glib-2.0")

    def call(lib, name, *args, result=c.c_void_p):
        function = getattr(lib, name)
        function.restype = result
        function.argtypes = [c.c_char_p if isinstance(a, bytes) else c.c_int if isinstance(a, int) else c.c_void_p for a in args]
        return function(*args)

    call(gst, "gst_init", None, None)
    server = c.c_void_p(call(rtsp, "gst_rtsp_server_new"))
    call(rtsp, "gst_rtsp_server_set_address", server, b"127.0.0.1", result=None)
    call(rtsp, "gst_rtsp_server_set_service", server, str(RTSP_PORT).encode(), result=None)
    mounts = c.c_void_p(call(rtsp, "gst_rtsp_server_get_mount_points", server))
    for i, name in enumerate(names):
        factory = c.c_void_p(call(rtsp, "gst_rtsp_media_factory_new"))
        launch = (f"( udpsrc address=127.0.0.1 port={VIDEO_PORT + 2 * i} buffer-size=1000000 "
                  "caps=\"application/x-rtp,media=video,clock-rate=90000,encoding-name=H264,payload=96\" "
                  "! rtpjitterbuffer latency=100 ! rtph264depay ! h264parse config-interval=1 ! rtph264pay name=pay0 pt=96 )")
        call(rtsp, "gst_rtsp_media_factory_set_launch", factory, launch.encode(), result=None)
        # One pipeline for everyone, as only one can listen for the picture.
        call(rtsp, "gst_rtsp_media_factory_set_shared", factory, 1, result=None)
        call(rtsp, "gst_rtsp_mount_points_add_factory", mounts, f"/{name}".encode(), factory, result=None)
    if not call(rtsp, "gst_rtsp_server_attach", server, None, result=c.c_uint):
        raise SystemExit("RTSP port unavailable")
    threading.Thread(target=call, args=(glib, "g_main_loop_run", c.c_void_p(call(glib, "g_main_loop_new", None, 0))), daemon=True).start()


if __name__ == "__main__":
    socketserver.ThreadingTCPServer.allow_reuse_address = os.name != "nt"
    socketserver.ThreadingTCPServer.daemon_threads = True
    plc = socketserver.ThreadingTCPServer(("127.0.0.1", PLC_PORT), Plc)
    threading.Thread(target=plc.serve_forever, daemon=True).start()
    views = ["tank", "pumps", "gate"]
    cameras(views)
    for i, view in enumerate(views):
        threading.Thread(target=film, args=(i + 1, view), daemon=True).start()
    print(f"PLC 127.0.0.1:{PLC_PORT}, cameras rtsp://127.0.0.1:{RTSP_PORT}/" + ", /".join(views), flush=True)
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        pass
