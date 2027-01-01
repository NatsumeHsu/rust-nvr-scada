import os
import gi
gi.require_version('Gst','1.0')
gi.require_version('GstRtspServer','1.0')
from gi.repository import Gst,GstRtspServer,GLib
Gst.init(None)
s=GstRtspServer.RTSPServer()
s.set_address('127.0.0.1')
s.set_service(os.environ.get("TEST_RTSP_PORT", "8554"))
f=GstRtspServer.RTSPMediaFactory()
f.set_launch('( videotestsrc is-live=true ! video/x-raw,width=320,height=240,framerate=15/1 ! x264enc tune=zerolatency key-int-max=15 ! rtph264pay name=pay0 pt=96 )')
if os.getenv("TEST_SHARED"):
    class Shared(GstRtspServer.RTSPMediaFactory):
        def do_gen_key(self,url):
            return "shared"
    f=Shared()
    f.set_shared(True)
    rate=int(os.getenv("TEST_KBPS", "1024"))
    f.set_launch(f"( videotestsrc is-live=true ! video/x-raw,format=I420,width=1920,height=1080,framerate=15/1 ! x265enc speed-preset=ultrafast tune=zerolatency key-int-max=15 bitrate={rate} option-string=pools=none:frame-threads=1:vbv-maxrate={rate}:vbv-bufsize={rate}:strict-cbr=1 ! rtph265pay name=pay0 config-interval=-1 pt=96 )")
s.get_mount_points().add_factory('/test',f)
assert s.attach(None)
GLib.MainLoop().run()
