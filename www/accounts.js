(() => {
    const byId = id => document.getElementById(id);
    for (const id of ['connect', 'ackToken']) byId(id).style.display = 'none';
    document.body.insertAdjacentHTML('beforeend', `
 <dialog class="window" id="welcome"><div class="caption"><h2>登入監控系統</h2></div><div class="content">
 <form id="signIn"><input aria-label="帳號" placeholder="帳號" autocomplete="username" name="username" required>
 <input type="password" aria-label="密碼" placeholder="密碼" autocomplete="current-password" name="password" required>
 <button class="primary">登入</button><output></output></form></div></dialog>
 <dialog class="window" id="consolePanel"><div class="caption"><h2>主機資源與帳號</h2>
 <button id="reloadPanel">更新</button><button id="closePanel">關閉</button></div><div class="content">
 <div id="resources"></div>
 <section id="management" hidden><h3>帳號管理</h3>
 <div id="people"></div>
 <p>點選帳號進行編輯，或輸入新帳號。修改後該帳號須重新登入。</p>
 <form id="editUser"><input name="username" required placeholder="帳號" pattern="[A-Za-z0-9_.\\-]{1,48}">
 <select name="role"><option>viewer</option><option>operator</option><option>admin</option></select>
 <input name="password" type="password" autocomplete="new-password" placeholder="新密碼（留空保留）">
 <label><input type="checkbox" name="enabled" checked> 啟用</label>
 <button>儲存</button><output></output></form>
 <h3>最近 100 筆操作</h3><div class="scroll"><table class="grid"><thead><tr><th>時間（UTC）</th><th>帳號</th><th>操作</th><th>結果</th></tr></thead>
 <tbody id="auditList"></tbody></table></div></section></div></dialog>`);
    byId('signIn').after(byId('iceBox'));
    const welcome = byId('welcome'), panel = byId('consolePanel'), edit = byId('editUser');
    welcome.oncancel = e => e.preventDefault();
    welcome.showModal();
    let role, current, again = false;
    const signIn = byId('signIn'), say = text => { signIn.querySelector('output').textContent = text };
    say(sessionStorage.getItem('notice') || ''); sessionStorage.removeItem('notice');
    // The server no longer accepts the session. While designing, the page and its windows stay as they are, and the same account signs in again.
    window.signInAgain = reason => {
        if (again) return;
        again = true;
        if (!window.designing?.()) { sessionStorage.setItem('notice', reason); return location.reload() }
        signIn.elements.username.value = current; signIn.elements.username.readOnly = true;
        say(reason + '。畫面上未儲存的內容會保留。'); welcome.showModal(); signIn.elements.password.focus();
    };
    async function request(route, data) {
        const headers = { 'Content-Type': 'application/json' };
        if (window.sessionKey) headers.Authorization = 'Bearer ' + window.sessionKey;
        const r = await fetch('/api/' + route, { headers, method: data ? 'POST' : 'GET', body: JSON.stringify(data) });
        if (r.status === 401 && window.sessionKey && !['login', 'logout'].includes(route)) window.signInAgain('登入已到期，請重新登入');
        if (!r.ok) throw Error(r.status === 429 ? '嘗試次數過多，請稍後再試' : '操作失敗，請檢查帳號、密碼及權限');
        return r;
    }
    async function refresh() {
        try {
            const m = await (await request('system')).json();
            const gb = n => (n / 1e9).toFixed(2) + ' GB';
            const tile = (title, text, ratio) => {
                const box = document.createElement('div'), b = document.createElement('b');
                b.textContent = text; box.append(title, b);
                if (ratio != null) { const bar = document.createElement('i'); bar.style.setProperty('--part', Math.min(100, ratio * 100) + '%'); box.append(bar) }
                return box;
            };
            byId('resources').replaceChildren(...(m ? [
                tile('CPU', m.cpu_percent.toFixed(1) + '%', m.cpu_percent / 100),
                tile('記憶體', gb(m.ram_used_bytes) + ' / ' + gb(m.ram_total_bytes), m.ram_used_bytes / m.ram_total_bytes),
                tile('服務累計寫入', m.process_written_bytes == null ? '—' : gb(m.process_written_bytes)),
                tile('網路累計接收', gb(m.rx_bytes)), tile('網路累計傳送', gb(m.tx_bytes)),
                ...m.disk_free_bytes.map(([p, n]) => tile('可用空間 ' + p, gb(n)))] : [tile('主機資源', '取樣中')]));
            if (role !== 'admin') return;
            byId('management').hidden = false;
            const accounts = await (await request('users')).json();
            byId('people').replaceChildren(...accounts.map(([name, level, on]) => {
                const b = document.createElement('button');
                b.textContent = name + ' · ' + level + (on ? '' : '（停用）');
                b.onclick = () => { edit.reset(); edit.elements.username.value = name; edit.elements.role.value = level; edit.elements.enabled.checked = on };
                return b;
            }));
            byId('auditList').replaceChildren(...(await (await request('audit')).json()).map(r => {
                const row = document.createElement('tr');
                for (const field of r) row.insertCell().textContent = field;
                return row;
            }));
        } catch (e) { byId('resources').textContent = e.message }
    }
    edit.onsubmit = async e => {
        e.preventDefault();
        const f = edit.elements, name = f.username.value, out = edit.querySelector('output');
        try {
            await request('users', { name, role: f.role.value, enabled: f.enabled.checked, password: f.password.value || undefined });
            if (name === current) return location.reload();
            edit.reset(); out.textContent = '已儲存'; await refresh();
        } catch (err) { out.textContent = err.message }
    };
    byId('closePanel').onclick = () => panel.close();
    byId('reloadPanel').onclick = refresh;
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
                window.sessionKey = login.token; welcome.close(); return window.resumeMimic(login.token);
            }
            form.reset(); say(''); role = login.role; window.sessionKey = login.token; window.accountRole = role;
            welcome.close();
            for (const [field, id] of [['token', 'login'], ['sToken', 'sLogin']]) {
                byId(field).value = login.token; byId(id).requestSubmit();
            }
            byId('who').textContent = current + '（' + ({ admin: '管理員', operator: '操作員', viewer: '檢視者' })[role] + '）';
            if (role === 'admin') { window.enableDeviceManager(); window.enableTransfer() }
            if (role !== 'viewer') {
                const button = document.createElement('button');
                button.textContent = role === 'admin' ? '系統管理' : '主機資源';
                button.onclick = () => { panel.showModal(); refresh() };
                byId(role === 'admin' ? 'adminNav' : 'operatorNav').append(button);
            }
            byId('exit').onclick = async () => {
                try { await request('logout', {}) } finally { location.reload() }
            };
        } catch (err) { form.querySelector('output').textContent = err.message }
    };
})();
