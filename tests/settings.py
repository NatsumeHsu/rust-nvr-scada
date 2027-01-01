"""Run after cargo build --features nvr. Uses an isolated SQLite database."""
from contextlib import closing
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import sqlite3
import subprocess
import tempfile
import time
from urllib.parse import quote
from urllib.request import Request, urlopen
from urllib.error import HTTPError

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "target/debug" / ("rust-nvr-scada.exe" if os.name == "nt" else "rust-nvr-scada")



def versions(port, token):
    """Nobody replaces pages, styles or groups without having seen them."""
    def call(path, body=None, seen=None):
        headers = {"Authorization": "Bearer " + token, "Content-Type": "application/json"}
        if seen:
            headers["If-Match"] = seen
        req = Request(f"http://127.0.0.1:{port}/api/scada/{path}", body and json.dumps(body).encode(), headers)
        try:
            with urlopen(req, timeout=10) as response:
                return response.status, response.headers["ETag"], json.loads(response.read() or b"null")
        except HTTPError as error:
            return error.code, None, None

    for path, name in (("layout", lambda v: v["pages"][0]["page"]), ("styles", lambda v: v[0]), ("groups", lambda v: v[0])):
        status, first, value = call(path)
        original = json.dumps(value)
        field = "title" if path == "layout" else "name"
        name(value)[field] = "Changed"
        status, second, _ = call(path, value, first)
        assert status == 204 and second and second != first
        assert call(path)[1] == second
        assert call(path, json.loads(original), first)[0] == 412
        assert name(call(path)[2])[field] == "Changed"
        assert call(path, json.loads(original), second)[:2] == (204, first)


def internal(api, change, devices, rejects, token, reader):
    """Parameters, variables and event templates."""
    change("parameter", "add", "", fields=dict(name="Limit", kind="number", value=80, min=0, max=100))
    change("variable", "add", "", fields=dict(name="Double", kind="number", formula="{par/3} * 2"))
    high = dict(name="Too high", kind="number", events=[dict(name="High", when="ge", value="{limit=90}", hysteresis=1)])
    change("template", "add", "", fields=high, points=[dict(point="2/1", values=dict(limit="{par/3}")), dict(point="var/4")])
    saved = devices()
    assert [p["id"] for p in saved["parameters"] + saved["variables"] + saved["templates"]] == ["3", "4", "1"]
    assert saved["plcs"][1]["tags"][0]["templates"] == [dict(id="1", values=dict(limit="{par/3}"))]
    assert saved["variables"][0]["templates"] == [dict(id="1")]
    names = api("scada/names", token=reader)
    assert names["par/3"] == dict(plc="參數", tag="Limit", parameter=dict(kind="number", min=0, max=100)) and names["var/4"] == dict(plc="變數", tag="Double")
    for kind, name, fields, why in (
        ("parameter", "3", dict(value=101), "必須介於 0 到 100"), ("parameter", "3", dict(value=True), "必須是數值"), ("parameter", "3", dict(formula="1"), "請檢查"),
        ("variable", "4", dict(formula="{par/9}"), "par/9 不存在"), ("variable", "4", dict(formula="1 +"), "公式第 4 個字"), ("variable", "4", dict(formula="{var/4}"), "互相引用"),
        ("template", "1", dict(kind="bool"), "不符合規則"), ("template", "1", dict(events=[dict(name="High", when="ge", value="{other}")]), "沒有填寫「other」"),
    ):
        try:
            change(kind, "edit", name, fields=fields)
        except HTTPError as error:
            text = error.read().decode()
            assert error.code == 400 and why in text, (fields, text)
        else:
            raise AssertionError(fields)
    # Somebody still needs the parameter. Points that do not exist cannot use a template.
    rejects(400, lambda: change("parameter", "delete", "3"))
    rejects(400, lambda: change("template", "edit", "1", points=[dict(point="2/99")]))
    change("template", "add", "", fields=dict(name="Short", kind="bool", events=[dict(name="Start", when="rise", record=True), dict(name="Stop", when="fall", record=True)]), points=[dict(point="2/2")])
    change("template", "delete", "2")
    assert "templates" not in devices()["plcs"][1]["tags"][1]
    # Setting a value needs an operator, and leaves the other settings alone.
    rejects(403, lambda: api("parameters/3", dict(value=50), reader))
    rejects(400, lambda: api("parameters/3", dict(value=-1), token))
    rejects(404, lambda: api("parameters/9", dict(value=1), token))
    api("parameters/3", dict(value=40.5), token)
    saved["parameters"][0]["value"] = 40.5
    again = devices()
    saved.pop("revision"), again.pop("revision")
    assert again == saved
    assert any(row[2] == "parameter Limit (3) 80 to 40.5" for row in api("audit", token=token))


def shown(api, token, folder):
    """Several alarms are confirmed at once, and found by the names that people see."""
    now = int(time.time() * 1000)
    with closing(sqlite3.connect(folder / "monitor.db")) as db, db:
        for n, level in enumerate(("HI", "LOLO", "Custom")):
            db.execute("INSERT INTO alarms(id,device,tag,level,raised_ms,raised_value,cleared_ms) VALUES(?,'x','y',?,?,'1',?)", (900 + n, level, now, now))

    def found(text):
        return sorted(a["id"] for a in api(f"scada/alarm-log?from={now}&to={now + 1}&event={quote(text)}", token=token))

    assert found("") == [900, 901, 902] and found("高限") == [900] and found("低限") == [901] and found("cust") == [902] and found("hi") == [900]
    assert api("scada/alarms/ack", [900, 901, 12345], token) == 2
    assert api("scada/alarms/ack", [900, 902], token) == 1


def live(api, change, token):
    """New values of parameters and other formulas count at once, for events as well."""
    def wait(check, what):
        for _ in range(60):
            if check():
                return
            time.sleep(0.1)
        raise AssertionError(what)

    def values():
        return {f"{t['device']}/{t['tag']}": (t["value"], t["quality"]) for t in api("scada/tags", token=token)}

    def events():
        return [a["level"] for a in api("scada/alarms", token=token) if a["device"] == "var" and not a["cleared_ms"]]

    wait(lambda: values().get("var/4") == (81, "Good"), values())
    assert values()["par/3"] == (40.5, "Good") and events() == []
    api("parameters/3", dict(value=45), token)
    wait(lambda: values()["var/4"] == (90, "Good") and events() == ["High"], (values(), events()))
    api("parameters/3", dict(value=44), token)
    wait(lambda: events() == [], events())
    change("variable", "edit", "4", fields=dict(formula="{par/3} * 3"))
    wait(lambda: values()["var/4"] == (132, "Good") and events() == ["High"], (values(), events()))
    # Without its template, the event is over.
    change("template", "delete", "1")
    wait(lambda: events() == [], events())
    change("parameter", "add", "", fields=dict(name="Switch", kind="bool", value=True))
    added = api("devices", token=token)["parameters"][-1]["id"]
    wait(lambda: values().get("par/" + added) == (True, "Good"), values())
    change("parameter", "delete", added)
    wait(lambda: "par/" + added not in values(), values())


def transfer(api, port, token, reader, password, devices, rejects, folder):
    """Exports and imports every setting, and runs the program of a graphic."""
    def call(query="", text=None, key=token):
        req = Request(f"http://127.0.0.1:{port}/api/settings/csv?{query}", text and text.encode(), {"Authorization": "Bearer " + key, "Content-Type": "text/plain"})
        try:
            with urlopen(req, timeout=30) as response:
                body = response.read().decode("utf-8-sig")
                return json.loads(body) if text else body
        except HTTPError as error:
            if error.code != 400:
                raise
            return json.loads(error.read())["problems"]

    def apply(text, **options):
        query = "&".join(f"{k}={str(v).lower()}" for k, v in options.items())
        plan = call(query, text)
        assert isinstance(plan, dict), plan
        assert not plan["saved"]
        return call(f"{query}&state={plan['state']}", text)

    def counts(result):
        return {s["name"]: [s[k]["count"] for k in ("added", "changed", "removed")] for s in result["sections"] if any(s[k]["count"] for k in ("added", "changed", "removed"))}

    names = "general,cameras,plcs,templates,template_events,tags,variables,parameters,events,uses,images,styles,groups,pages,widgets,users"
    rejects(403, lambda: call(key=reader))
    full = call("sections=" + names)
    assert password not in full and "$argon2" not in full
    stored = [api(p, token=token) for p in ("devices", "scada/layout", "scada/styles", "scada/groups", "scada/images")]
    # What was exported changes nothing, and building everything again gives the same settings.
    assert counts(call("remove=true", full)) == {}
    assert counts(apply(full.replace("Flow rate", "Flow 2"), remove="true")) == {"tags": [0, 1, 0]}
    assert devices()["plcs"][1]["tags"][0]["name"] == "Flow 2"
    assert counts(apply(full, remove="true")) == {"tags": [0, 1, 0]}
    again = [api(p, token=token) for p in ("devices", "scada/layout", "scada/styles", "scada/groups", "scada/images")]
    stored[0].pop("revision"), again[0].pop("revision")
    assert again == stored
    # Some columns of some rows, as a spreadsheet may write them.
    assert counts(apply("#tags,,\r\nplc,id,scale\r\n2,1,0.25\r\n,,\r\n#events,,\r\nplc,tag,name,when\r\n2,1,Gone,bad")) == {"tags": [0, 1, 0], "events": [1, 0, 0]}
    tag = devices()["plcs"][1]["tags"][0]
    assert tag["scale"] == 0.25 and tag["name"] == "Flow rate" and [e["name"] for e in tag["events"]] == ["Lost", "Moved", "Gone"]
    added = apply("#tags\nplc,id,name,table,address,kind\n2,,New A,holding,20,u16\n2,,New B,holding,21,u16")
    assert counts(added) == {"tags": [2, 0, 0]} and added["devices"] and not added["reload"] and not added["applying"] and added["problem"] is None
    assert len({t["id"] for t in devices()["plcs"][1]["tags"]}) == 4
    # Applies a template to another point, and makes a parameter.
    more = apply("#parameters\nid,name,kind,value\n,Mode,string,5\n#uses\ntemplate,plc,tag,title,value\n1,var,4,limit,50\n#template_events\ntemplate,name,when,value\n1,Low,le,{low=5}")
    assert counts(more) == {"parameters": [1, 0, 0], "uses": [0, 1, 0], "template_events": [1, 0, 0]} and more["devices"]
    now = devices()
    assert now["parameters"][1]["value"] == "5" and now["variables"][0]["templates"] == [dict(id="1", values=dict(limit=50))]
    assert [e["name"] for e in now["templates"][0]["events"]] == ["High", "Low"]
    # Nothing is saved when anything is wrong, and every problem names its line.
    before = devices()["revision"]
    for text, line in (("#tags\nplc,id,address\n2,1,x", "第 3 行"), ("#tags\nplc,id,alarm.hi,alarm.lo\n2,1,5,50", "第 3 行"), ("#tags\nplc,id,name\n9,1,a", "第 3 行"),
                       ("#tags\nplc,id,color\n2,1,a", "第 2 行"), ("#nothing\na", "第 1 行"), ("#widgets\npage,key,w\np1,text1,5", "第 3 行"),
                       ("#widgets\npage,key,type,x\np1,new,tank,5", "第 3 行"), ("#users\nname,role\nadmin,viewer", "第 3 行"), ("#users\nname,role\nfresh,viewer", "第 3 行"),
                       ("#cameras\nid,rtsp\ngate,http://127.0.0.1/", "第 3 行"), ("#groups\nid,name,plc,tag\ng1,Tank,2,", "第 3 行"), ("#styles\nid,name,condition,when,value\ns1,Heat,1,ge,hot", "第 3 行"),
                       ("#uses\ntemplate,plc,tag\n1,2,99", "第 3 行"), ("#uses\ntemplate,plc,tag\n9,2,1", "第 3 行"), ("#events\nplc,tag,name,when\npar,77,a,bad", "第 3 行"),
                       ("#variables\nid,name,kind,formula\n4,V,number,{9/9}", "9/9 不存在"), ("#parameters\nid,min\n3,90", "必須介於 90 到 100"), ("#template_events\ntemplate,name,when,value\n1,High,ge,{need}", "沒有填寫「need」")):
        problems = call("", text)
        assert isinstance(problems, list) and line in problems[0], (text, problems)
    assert devices()["revision"] == before
    rejects(409, lambda: call("state=0", "#tags\nplc,id,scale\n2,1,1"))
    # A camera keeps its stored password unless its address changes.
    shown = call("sections=cameras")
    assert counts(apply(shown.replace(",West,", ",Dusk,"))) == {"cameras": [0, 1, 0]}
    warned = call("", shown.replace("127.0.0.1:1/other", "127.0.0.1:1/moved"))
    assert any("cam2" in n for n in warned["notes"])
    # An account with a new password can sign in, and the old session of a changed one ends.
    apply(f"#users\nname,role,enabled,password\nfresh,viewer,TRUE,{password}x\nreader,operator,TRUE,")
    assert api("login", dict(name="fresh", password=password + "x"))["role"] == "viewer"
    rejects(401, lambda: api("devices", token=reader))
    operator = api("login", dict(name="reader", password=password))["token"]
    trigger = dict(page="p1", key="text1", action=dict(on="dblclick", do="program", program="hello.bat", args=["a b", "%PATH%"]))
    rejects(404, lambda: api("programs/run", trigger, operator))
    if os.name == "nt":
        (folder / "programs").mkdir()
        hello = folder / "programs/hello.bat"
        hello.write_text("@echo off\necho got=%1 secret=%NVR_TEST_SECRET%\nexit /b 3\n")
        assert api("programs", token=token)["files"] == ["hello.bat"]
        done = api("programs/run", trigger, operator)
        assert done["code"] == 3 and done["output"] == 'got="a b" secret=', done
        # The program finishes although the screen that started it is gone.
        hello.write_text("@echo off\nping -n 3 127.0.0.1 >nul\necho x>finished.txt\n")
        leaving = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        leaving.request("POST", "/api/programs/run", json.dumps(trigger), {"Authorization": "Bearer " + operator, "Content-Type": "application/json"})
        time.sleep(0.5)
        leaving.close()
        for _ in range(100):
            if any(row[2] == "program hello.bat ended code=0" for row in api("audit", token=token)):
                break
            time.sleep(0.1)
        else:
            raise AssertionError("the program ended with the request")
        assert (folder / "programs/finished.txt").exists()
    rejects(403, lambda: api("programs", token=operator))
    rejects(403, lambda: api("programs/run", trigger, api("login", dict(name="fresh", password=password + "x"))["token"]))
    # A screen with an older drawing cannot start what it does not show.
    for other in (dict(key="video1"), dict(page="p2"), dict(action=trigger["action"] | dict(program="other.bat")), dict(action=dict(on="enter", do="script", code="app.message(1)"))):
        rejects(409, lambda: api("programs/run", trigger | other, operator))
    # Leave the settings as they were for the checks after a restart.
    apply(full, remove="true")


def run(folder):
    def free():
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            return sock.getsockname()[1]

    port = free()
    # The place where a service looks. It is read only while the database is empty.
    config = folder / "config/local.toml"
    config.parent.mkdir()
    source = (ROOT / "tests/integrated.toml").read_text(encoding="utf8")
    source = source.replace('id = "temperature"', 'id = "temperature"\nunit = 42\nperiod_ms = 123')
    config.write_text(source.replace("port = 8080", f'port = {port}\nrecording_dir = "video"'), encoding="utf8")
    env = {k: v for k, v in os.environ.items() if not k.startswith(("NVR_", "SCADA_"))}
    password = secrets.token_hex(16)
    env["NVR_TEST_SECRET"] = "hidden"
    widget = dict(key="text1", type="label", id="line1/temperature", name="Tank\n{}", go="p2", group="group1", points=["2/1"], angle=-90, actions=[dict(on="enter", do="script", code="app.message(1)"), dict(on="dblclick", do="program", program="hello.bat", args=["a b", "%PATH%"])], x=10.0, y=20.0, w=205.0, h=112.0,
                  design=dict(font="sans", size=24, color="#12aBef", align="center", image=1, place="top", rotate=-90, back="surface", back2="blue", border_width=2, shadow=True))
    video = dict(key="video1", type="video", id="", name="", x=0.0, y=200.0, w=480.0, h=300.0, links=["text1"], video=dict(camera="gate", fit="cover"))
    pipe = dict(key="pipe1", type="pipe", id="line1/temperature", name="", x=5.0, y=5.0, w=100.0, h=0.0, pipe=dict(shape="curve", points=[[0, 0], [50, 0], [100, 0]], width=12, wall="gray", flow="on"))
    trend = dict(key="trend1", type="trend", id="", name="", x=0.0, y=0.0, w=520.0, h=280.0, panel=dict(pens=[dict(id="line1/temperature")], minutes=5))
    player = dict(key="player1", type="player", id="", name="", x=0.0, y=0.0, w=640.0, h=420.0, panel=dict(camera="gate"))
    main = dict(id="p1", page=dict(title="Main", width=1280, height=720, fit="meet"), widgets=[widget, video, pipe, trend])
    second = dict(id="p2", page=dict(title="Second", width=1920, height=1080, fit="fill"), widgets=[player])
    widgets = dict(pages=[main, second])

    def api(route, body=None, token=None, method=None):
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = "Bearer " + token
        data = body if body is None or isinstance(body, bytes) else json.dumps(body).encode()
        req = Request(f"http://127.0.0.1:{port}/api/{route}", data, headers, method=method)
        with urlopen(req, timeout=10) as response:
            content = response.read()
            return content if response.headers.get_content_maintype() == "image" else json.loads(content or b"null")

    for first in (True, False):
        args = [APP]
        launch = env.copy()
        if not first:
            port = free()
            args += ["-p", str(port)]
        if first:
            launch.update(NVR_RTSP_URL="rtsp://127.0.0.1:1/test", NVR_RTSP_USER="camera", NVR_RTSP_PASSWORD=password)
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
            styles = [dict(id="s1", name="Heat", look=dict(fill="blue", image=1), conditions=[
                dict(when="ge", value=80, look=dict(text="#ff0000", label="Hot", blink=True)),
                dict(point="line1/temperature", when="bad", any=True, more=[dict(point="2/1", when="eq", value=True)], look=dict(hidden=True, animation="spin", seconds=0.5))], hover=dict(text="blue"), press={})]
            assert first or api("scada/images", token=token) == [dict(id=1, name="pump.svg", size=41)]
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
                for bad in (dict(name=""), dict(look=dict(fill="url(x)")), dict(conditions=[dict(when="ge", value="a")]),
                            dict(conditions=[dict(when="bad", value=1)]), dict(hover=dict(hidden=True)), dict(look=dict(animation="fly")), dict(conditions=[dict(when="bad", more=[dict(when="ge")])])):
                    rejects(400, lambda: api("scada/styles", [styles[0] | bad], token))
                rejects(400, lambda: api("scada/styles", styles * 2, token))
                for bad in (dict(x=-8000), dict(w=5), dict(angle=400), dict(points=["line1/temperature"]), dict(id="", points=["2/1"]), dict(actions=[dict(on="click", do="command", command="page", target="p9")]), dict(actions=[dict(on="click", do="command", command="home")] * 2), dict(actions=[dict(on="click", do="program", program="../a.bat")]), dict(links=["none"]), dict(key="video1"), dict(video=dict(camera="")), dict(group="a b"), dict(type="tank"), dict(id="x"), dict(pipe=dict(shape="poly", points=[[0, 0], [1, 1]])),
                            dict(type="pipe", design=None, pipe=dict(shape="straight", points=[[0, 0], [1, 1], [2, 2]])), dict(type="trend", design=None, panel=dict(pens=[dict(id="x")])),
                            dict(design=dict(color="url(x)")), dict(design=dict(size=5)), dict(design=dict(extra=1))):
                    rejects(400, lambda: api("scada/layout", dict(pages=[main | dict(widgets=[widget | bad, video]), second]), token))
                for bad in ([], [main, main], [main], [main | dict(page=main["page"] | dict(title=" ")), second]):
                    rejects(400, lambda: api("scada/layout", dict(pages=bad), token))
                assert api("scada/groups", token=token) == []
                group = dict(id="g1", name="Tank", points=["line1/temperature", "2/1"])
                for bad in (dict(points=[]), dict(points=["x"]), dict(points=["a/b"] * 2), dict(points=[f"a/{i}" for i in range(9)]), dict(name=" ")):
                    rejects(400, lambda: api("scada/groups", [group | bad], token))
                rejects(403, lambda: api("scada/groups", [group], reader))
                api("scada/groups", [group], token)
                assert api("scada/groups", token=reader) == [group]
                rejects(400, lambda: api("scada/trend?device=line1&tag=temperature&from=5&to=5", token=reader))
                svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>"
                assert api("scada/images?name=pump.svg", svg, token) == dict(id=1)
                large = b"\x89PNG\r\n\x1a\n" + bytes(1_900_000)
                assert api("scada/images?name=large.png", large, token) == dict(id=2)
                assert api("scada/images/2", token=reader) == large
                rejects(413, lambda: api("scada/images?name=huge.png", large + bytes(300_000), token))
                rejects(415, lambda: api("scada/images?name=page.svg", b"<html></html>", token))
                rejects(403, lambda: api("scada/images?name=a.svg", svg, reader))
                rejects(403, lambda: api("scada/images/2", token=reader, method="DELETE"))
                rejects(401, lambda: api("scada/images/2"))
                api("scada/images/2", token=token, method="DELETE")
                rejects(404, lambda: api("scada/images/2", token=token))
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
                # Importing also works before these settings exist.
                req = Request(f"http://127.0.0.1:{port}/api/settings/csv", "#tags\nplc,id,name\n2,1,Flow rate".encode(), {"Authorization": "Bearer " + token})
                with urlopen(req, timeout=10) as response:
                    assert json.load(response)["saved"] is False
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
                internal(api, change, devices, rejects, token, reader)
                versions(port, token)
                transfer(api, port, token, reader, password, devices, rejects, folder)
            else:
                saved = devices()
                assert (saved["applying"], saved["problem"]) == (False, None)
                live(api, change, token)
                shown(api, token, folder)
                rejects(403, lambda: api("scada/alarms/ack", [1], api("login", dict(name="reader", password=password))["token"]))
                assert sorted(api("cameras", token=token)) == ["2", "cam2", "gate"]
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
                assert sorted(api("cameras", token=token)) == ["cam2", "gate"]
                assert devices()["problem"] is None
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
    print("Settings, accounts, cameras and pages before and after a restart OK")
