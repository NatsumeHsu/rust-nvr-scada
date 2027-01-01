"""Local TLS integration test. Requires openssl, Playwright and Chromium."""
import os
from pathlib import Path
import secrets
import sqlite3
import ssl
import subprocess
import tempfile
import time
import urllib.request
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
URL = "https://127.0.0.1:18514"
password = secrets.token_hex(18)
legacy = secrets.token_hex(24)


def check(page, folder):
    page.set_default_timeout(8000)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    page.goto(URL)
    page.fill("#signIn [name=username]", "admin")
    page.fill("#signIn [name=password]", password)
    page.click("#signIn button")
    page.click("#diagram", button="right")
    page.click("#designMode")
    page.get_by_role("button", name="系統管理", exact=True).click()
    page.wait_for_selector("#people button")
    admin = page.evaluate("window.sessionKey")

    def api(route, token="", body=None, status=200):
        res = page.request.fetch(URL+"/api/"+route, method="POST" if body is not None else "GET",
                                 headers={"Authorization":"Bearer "+token}, data=body)
        assert res.status == status, (route, res.status)
        if res.body():
            return res.json()

    assert "ram_total_bytes" in api("system", admin)
    api("cameras", legacy, status=401)
    api("login", body=dict(name="admin", password="wrong"), status=401)
    with sqlite3.connect(folder/"monitor.db") as db:
        assert db.execute("SELECT password_hash FROM users").fetchone()[0].startswith("$argon2id$")
        db.execute("INSERT INTO alarms(device,tag,level,raised_ms,raised_value) VALUES('device','tag','high',1,'1')")
    user = dict(name="staff", role="viewer", enabled=True)
    api("users", admin, dict(user, password=password))
    login = dict(name="staff",password=password)
    viewer = api("login",body=login)["token"]
    api("scada/tags",viewer)
    api("users",viewer,status=403)
    api("scada/alarms/1/ack",viewer,{},403)
    page.evaluate("""token => new Promise(resolve=>{
      const ws=new WebSocket('wss://'+location.host+'/api/scada/ws');
      ws.onopen=()=>ws.send(token);
      ws.onmessage=()=>resolve(true);
      ws.onclose=()=>window.viewerClosed=true;
    })""", viewer)
    user["role"]="operator"
    api("users",admin,user)
    api("cameras",viewer,status=401)
    page.wait_for_function("window.viewerClosed")
    operator = api("login",body=login)["token"]
    api("scada/alarms/1/ack",operator,{},204)
    api("audit",operator,status=403)
    api("users",admin,dict(user, enabled=False))
    api("cameras",operator,status=401)
    api("login",body=login,status=401)
    audit=api("audit",admin)
    assert any(r[1:]==["staff","POST /api/scada/alarms/1/ack",204] for r in audit)
    assert password not in str(audit)
    api("logout",admin,{})
    api("users",admin,status=401)
    assert not errors, errors


with tempfile.TemporaryDirectory() as tmp:
    folder=Path(tmp)
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1",
                    "-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1",
                    "-keyout","key.pem","-out","cert.pem"], cwd=folder,check=True,stderr=subprocess.DEVNULL)
    (folder/"test.toml").write_text("port=18514\n")
    env=dict(os.environ,NVR_TLS_CERT="cert.pem",NVR_TLS_KEY="key.pem",
             NVR_ADMIN_PASSWORD=password,NVR_HEALTH_TOKEN=legacy)
    app=subprocess.Popen([ROOT/"target/debug/rust-nvr-scada","test.toml"],cwd=folder,env=env)
    try:
        ctx=ssl.create_default_context(cafile=str(folder/"cert.pem"))
        for _ in range(100):
            assert app.poll() is None
            try:
                with urllib.request.urlopen(URL,context=ctx,timeout=2) as res:
                    assert res.status==200
                break
            except urllib.error.URLError:
                time.sleep(.1)
        else:
            raise RuntimeError("HTTPS did not start")
        with sync_playwright() as pw:
            browser=pw.chromium.launch(executable_path="/usr/bin/chromium")
            check(browser.new_page(ignore_https_errors=True),folder)
            browser.close()
    finally:
        app.terminate()
        app.wait(timeout=15)
