(() => {
    const byId = id => document.getElementById(id);
    for (const id of ['connect', 'ackToken']) byId(id).style.display = 'none';
    document.body.insertAdjacentHTML('beforeend', `
 <dialog class="window" id="welcome"><div class="caption"><h2>登入監控系統</h2></div><div class="content">
 <form id="signIn"><input aria-label="帳號" placeholder="帳號" autocomplete="username" name="username" required>
 <input type="password" aria-label="密碼" placeholder="密碼" autocomplete="current-password" name="password" required>
 <button class="primary">登入</button><output></output></form></div></dialog>
 <dialog class="window" id="consolePanel"><div class="caption"><h2 id="panelTitle">系統管理</h2>
 <button id="closePanel">關閉</button></div><div class="content">
 <div id="resources"></div>
 <section id="management" hidden><h3>帳號<button id="newUser">新增帳號</button></h3>
 <div id="people"></div>
 <form id="editUser" hidden><label>帳號<input name="username" required placeholder="英數字與 _ . -" pattern="[A-Za-z0-9_.\\-]{1,48}"></label>
 <label>角色<select name="role"><option value="viewer">檢視者</option><option value="operator">操作員</option><option value="admin">管理員</option></select><small id="roleHelp"></small></label>
 <label>密碼<input name="password" type="password" autocomplete="new-password" minlength="12" maxlength="256"><small id="passwordHelp"></small></label>
 <label class="tick"><input type="checkbox" name="enabled" checked> 可以登入</label>
 <div class="line"><button class="primary">儲存帳號</button><button type="button" id="cancelUser">取消</button><output></output></div></form>
 <h3>最近的操作</h3><div class="scroll"><table class="grid"><thead><tr><th>時間</th><th>帳號</th><th>操作</th><th>結果</th></tr></thead>
 <tbody id="auditList"></tbody></table></div></section></div></dialog>`);
    byId('signIn').after(byId('iceBox'));
    const welcome = byId('welcome'), panel = byId('consolePanel'), edit = byId('editUser');
    welcome.oncancel = e => e.preventDefault();
    let role, current, again = false;
    const ROLES = { admin: '管理員', operator: '操作員', viewer: '檢視者' };
    const MAY = { viewer: '只能觀看畫面、警報與錄影', operator: '另外可以確認警報、修改參數、執行後端程式', admin: '可以修改所有設定與圖面' };
    // Loading the page again goes on with the same session, until the browser tab is closed.
    const keep = {
        read() { try { return JSON.parse(sessionStorage.getItem('session')) } catch { return null } },
        write(session) { session ? sessionStorage.setItem('session', JSON.stringify(session)) : sessionStorage.removeItem('session') }
    };
    const ask = () => { welcome.showModal(); signIn.elements[current ? 'password' : 'username'].focus() };
    const signIn = byId('signIn'), say = text => { signIn.querySelector('output').textContent = text };
    say(sessionStorage.getItem('notice') || ''); sessionStorage.removeItem('notice');
    // The server no longer accepts the session. While designing, the page and its windows stay as they are, and the same account signs in again.
    window.signInAgain = reason => {
        if (again) return;
        again = true;
        keep.write(null);
        if (!window.designing?.()) { sessionStorage.setItem('notice', reason); return location.reload() }
        signIn.elements.username.value = current; signIn.elements.username.readOnly = true;
        say(reason + '。畫面上未儲存的內容會保留。'); welcome.showModal(); signIn.elements.password.focus();
    };
    async function request(route, data) {
        const headers = { 'Content-Type': 'application/json' };
        if (window.sessionKey) headers.Authorization = 'Bearer ' + window.sessionKey;
        const r = await fetch('/api/' + route, { headers, method: data ? 'POST' : 'GET', body: JSON.stringify(data) });
        if (r.status === 401 && window.sessionKey && !['login', 'logout'].includes(route)) window.signInAgain('登入已到期，請重新登入');
        if (!r.ok) throw Error(r.status === 429 ? '嘗試次數過多，請稍後再試' : route !== 'login' ? '操作失敗，請檢查輸入內容與權限' : r.status < 500 ? '帳號或密碼錯誤' : '伺服器暫時無法處理，請稍後再試');
        return r;
    }
    async function refresh() {
        try {
            const m = await (await request('system')).json();
            const gb = n => (n / 1e9).toFixed(n < 1e10 ? 1 : 0) + ' GB';
            const tile = (title, text, ratio) => {
                const box = document.createElement('div'), b = document.createElement('b');
                b.textContent = text; box.append(title, b);
                if (ratio != null) { const bar = document.createElement('i'); bar.style.setProperty('--part', Math.min(100, ratio * 100) + '%'); box.append(bar) }
                return box;
            };
            byId('resources').replaceChildren(...(m ? [
                tile('CPU', m.cpu_percent.toFixed(1) + '%', m.cpu_percent / 100),
                tile('記憶體', gb(m.ram_used_bytes) + ' ／ ' + gb(m.ram_total_bytes), m.ram_used_bytes / m.ram_total_bytes),
                tile('服務已寫入磁碟', m.process_written_bytes == null ? '—' : gb(m.process_written_bytes)),
                tile('網路已接收', gb(m.rx_bytes)), tile('網路已傳送', gb(m.tx_bytes)),
                ...m.disk_free_bytes.map(([p, n]) => tile('磁碟剩餘 ' + p, gb(n)))] : [tile('主機資源', '取樣中')]));
            if (role !== 'admin') return;
            byId('management').hidden = false;
            const accounts = await (await request('users')).json();
            const table = document.createElement('table'); table.className = 'grid';
            for (const [name, level, on] of accounts) {
                const row = table.insertRow(), b = document.createElement('button');
                b.textContent = '修改'; b.onclick = () => fill(name, level, on);
                for (const text of [name + (name === current ? '（你）' : ''), ROLES[level] || level, on ? '可以登入' : '已停用']) row.insertCell().textContent = text;
                row.insertCell().append(b);
            }
            byId('people').replaceChildren(table);
            byId('auditList').replaceChildren(...(await (await request('audit')).json()).filter(([, , work]) => work !== 'GET /api/audit').map(([at, who, work, code]) => {
                const row = document.createElement('tr'), good = code < 400;
                for (const text of [window.Mimic.stamp(new Date(at.replace(' ', 'T') + 'Z')), who, told(work), good ? '成功' : { 401: '未登入或密碼錯誤', 403: '權限不足', 409: '內容已變更' }[code] || '失敗（' + code + '）']) row.insertCell().textContent = text;
                row.cells[2].title = work; row.cells[3].className = good ? '' : 'warn';
                return row;
            }));
        } catch (e) { byId('resources').textContent = e.message }
    }
    // The log holds requests. This says what they did.
    const WORK = [
        [/^login$/, '登入'], [/^POST \/api\/logout$/, '登出'], [/^POST \/api\/devices$/, '修改設備設定'], [/^POST \/api\/scada\/layout$/, '儲存圖面'],
        [/^POST \/api\/scada\/styles$/, '修改共用樣式'], [/^POST \/api\/scada\/groups$/, '修改點位群組'], [/^POST \/api\/scada\/images$/, '上傳圖片'], [/^DELETE \/api\/scada\/images/, '刪除圖片'],
        [/^POST \/api\/scada\/alarms\/ack$/, '確認多筆警報'], [/^POST \/api\/scada\/alarms\/(\d+)\/ack$/, '確認警報（編號 $1）'], [/^POST \/api\/users$/, '儲存帳號'],
        [/^parameter (.+) \(.+?\) (.+) to (.+)$/, '參數「$1」由 $2 改為 $3'], [/^POST \/api\/parameters\/.*$/, '修改參數'],
        [/^settings imported.*$/, '匯入設定'], [/^GET \/api\/settings\/csv$/, '匯出設定'], [/^POST \/api\/settings\/csv$/, '檢查或匯入 CSV'],
        [/^GET \/api\/recordings\/\d+$/, '播放錄影'], [/^GET \/api\/events\/(\d+)\/clips\/.*$/, '播放事件錄影（編號 $1）'], [/^POST \/api\/offer$/, '觀看即時影像'],
        [/^POST \/api\/programs\/run$/, '執行後端程式'], [/^program (.+) started.*$/, '程式 $1 開始'], [/^program (.+) ended code=(.+)$/, '程式 $1 結束，代碼 $2'],
        [/^user (\S+) role=(\w+) enabled=(\w+) password_changed=(\w+)$/, (all, name, level, on, changed) => '帳號 ' + name + '：' + (ROLES[level] || level) + (on === 'true' ? '' : '，停用') + (changed === 'true' ? '，更換密碼' : '')]
    ];
    const told = work => { const found = WORK.find(([form]) => form.test(work)); return found ? work.replace(...found) : work };
    function fill(name = '', level = 'viewer', on = true) {
        const f = edit.elements; edit.reset(); edit.hidden = false; edit.querySelector('output').textContent = '';
        f.username.value = name; f.username.readOnly = !!name; f.role.value = level; f.enabled.checked = on;
        // Nobody can lock themselves out.
        f.role.disabled = f.enabled.disabled = name === current;
        f.password.required = !name; byId('passwordHelp').textContent = '至少 12 個字元' + (name ? '，留空則沿用原密碼' : '');
        edit.onchange(); f[name ? 'password' : 'username'].focus();
    }
    edit.onchange = () => { byId('roleHelp').textContent = MAY[edit.elements.role.value] };
    byId('newUser').onclick = () => fill();
    byId('cancelUser').onclick = () => { edit.hidden = true };
    edit.onsubmit = async e => {
        e.preventDefault();
        const f = edit.elements, name = f.username.value, out = edit.querySelector('output');
        try {
            await request('users', { name, role: f.role.value, enabled: f.enabled.checked, password: f.password.value || undefined });
            // A changed account has to sign in again.
            if (name === current) { keep.write(null); sessionStorage.setItem('notice', '密碼已更換，請重新登入'); return location.reload() }
            edit.hidden = true; await refresh();
        } catch (err) { out.textContent = err.message }
    };
    byId('closePanel').onclick = () => panel.close();
    let timer;
    const openSystem = window.openSystem = () => { edit.hidden = true; panel.showModal(); refresh(); clearInterval(timer); timer = setInterval(() => { if (edit.hidden) refresh() }, 5000) };
    panel.onclose = () => clearInterval(timer);
    byId('signIn').onsubmit = async e => {
        e.preventDefault();
        const form = e.target;
        try {
            current = form.elements.username.value;
            const login = await (await request('login', { name: current, password: form.elements.password.value })).json();
            if (again) {
                // Another role needs another page.
                if (login.role !== role) { say('帳號的權限已變更，請重新載入畫面'); return location.reload() }
                again = form.elements.username.readOnly = false; form.reset(); say('');
                window.sessionKey = login.token; keep.write({ name: current, role, token: login.token }); welcome.close(); return window.resumeMimic(login.token);
            }
            window.weakPassword = form.elements.password.value === 'admin';
            form.reset(); say(''); welcome.close();
            enter({ name: current, role: login.role, token: login.token, weak: window.weakPassword });
        } catch (err) { say(err.message); form.elements.password.select() }
    };
    function enter(session) {
        keep.write(session);
        current = session.name; role = session.role; window.sessionKey = session.token; window.accountRole = role; window.weakPassword = !!session.weak;
        for (const [field, id] of [['token', 'login'], ['sToken', 'sLogin']]) {
            byId(field).value = session.token; byId(id).requestSubmit();
        }
        byId('who').textContent = current + '（' + ROLES[role] + '）';
        if (role === 'admin') { window.enableDeviceManager(); window.enableTransfer() }
        if (role !== 'viewer') {
            const button = document.createElement('button');
            button.textContent = byId('panelTitle').textContent = role === 'admin' ? '系統管理' : '主機資源';
            button.onclick = openSystem;
            byId(role === 'admin' ? 'adminNav' : 'operatorNav').append(button);
        }
        byId('exit').onclick = async () => {
            keep.write(null);
            try { await request('logout', {}) } finally { location.reload() }
        };
    }
    const former = keep.read();
    if (!former) ask();
    else fetch('/api/scada/names', { headers: { Authorization: 'Bearer ' + former.token }, cache: 'no-store' }).then(r => { if (r.ok) return enter(former); keep.write(null); ask() }, ask);
})();
