(() => {
    'use strict';
    const { svg, value, draw, pipes, look, normalize, setPage } = window.Mimic;
    const node = (name, text) => { const el = document.createElement(name); el.textContent = text; return el };
    const stamp = t => new Date(t).toLocaleString('zh-TW', { hour12: false });
    let pointNames = {};
    const pointLabel = id => pointNames[id] ? pointNames[id].plc + ' / ' + pointNames[id].tag : id;
    const ref = t => t.device + '/' + t.tag;
    const note = text => $('actionMsg').textContent = text;
    const line = 'var(--line)', gray = 'var(--muted)', blue = 'var(--accent)';
    const tracks = new Map();
    const board = $('diagram');
    let secret = '', ws, retry, watchdog, online = false;
    let points = new Map(), events = [], alarmKeys = new Map(), selected = '';
    const doc = normalize(null);
    let trendId = 0, lastTrend = 0, oldEvents = [], lastAlarm = '';
    let restored = false, storedLayout = null, styles = [];
    const layoutKey = 'scada-layout-v1';
    const views = { scadaTab: ['scada', '製程圖控'], videoTab: ['videoPage', '影像監控'], trendTab: ['trendPage', '歷史趨勢'], alarmTab: ['alarmPage', '警報與事件'] };
    function show(name) {
        const leaving = !$('videoPage').hidden && name !== 'videoTab';
        for (const [id, [page]] of Object.entries(views)) {
            $(page).hidden = id !== name;
            $(id).setAttribute('aria-pressed', id === name);
        }
        $('viewTitle').textContent = views[name][1];
        if (leaving) stop();
        shell();
        if (name === 'trendTab') trend();
    }
    for (const id of Object.keys(views)) $(id).onclick = () => show(id);
    async function request(path, ack) {
        const response = await fetch('/api/scada/' + path, { headers: { Authorization: 'Bearer ' + (ack || secret) }, method: ack ? 'POST' : 'GET', cache: 'no-store' });
        if (!response.ok) throw Error(({ 401: 'SCADA 讀取權杖無效', 403: '確認權杖無效或未啟用', 404: '未啟用 SCADA API', 409: '警報已確認或不存在', 413: '資料過多，請縮短查詢時間' })[response.status] || '請求失敗 ' + response.status);
        return response.status === 204 ? null : response.json();
    }
    function status(text, good = false) { $('sStatus').textContent = text; $('sStatus').className = good ? 'ok' : 'warn' }
    function offline() {
        online = false;
        points.forEach(p => { p.quality = 'Stale'; p.value = null });
        $('bad').textContent = points.size; $('updated').textContent = '離線';
        renderTags(); renderBoard(); renderStrip();
    }
    function connect() {
        const socket = ws = new WebSocket((location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host + '/api/scada/ws');
        socket.onopen = () => socket.send(secret);
        function guard() { clearTimeout(watchdog); watchdog = setTimeout(() => socket.close(), 12000) }
        guard();
        socket.onclose = () => {
            if (ws !== socket) return;
            clearTimeout(watchdog); offline(); status('即時連線中斷，正在重試');
            retry = setTimeout(connect, 3000);
        };
        socket.onmessage = e => {
            if (ws !== socket) return;
            guard(); const packet = JSON.parse(e.data);
            if (packet.error) { offline(); status('資料庫暫時無法使用'); return }
            online = true; status('● SCADA 即時連線', true);
            points = new Map(packet.tags.map(p => [ref(p), p]));
            for (const [id, p] of points) {
                const track = tracks.get(id) || [];
                if (p.quality === 'Good' && ['number', 'boolean'].includes(typeof p.value)) track.push(Number(p.value));
                tracks.set(id, track.slice(-40));
            }
            if (!points.has(selected)) selected = points.keys().next().value || '';
            events = packet.alarms;
            const active = events.filter(a => !a.cleared_ms && !a.record);
            alarmKeys = new Map();
            for (const a of active) alarmKeys.set(ref(a), alarmKeys.get(ref(a)) || !a.ack_ms);
            $('total').textContent = points.size; $('bad').textContent = packet.tags.filter(p => p.quality !== 'Good').length;
            $('raised').textContent = active.length; $('badge').textContent = active.length || '';
            $('updated').textContent = clock(Date.now());
            if (!restored && !designer.active && (points.size || storedLayout)) { restore(); restored = true; shell() }
            renderTags(); renderPens(); renderStrip(); if (!designer.busy) renderBoard();
            if (designer.active) designer.tick();
            const sig = JSON.stringify(events);
            if (sig !== lastAlarm) { lastAlarm = sig; oldEvents = []; renderAlarms() }
            if (!$('trendPage').hidden && !$('until').value && Date.now() - lastTrend > 5000) trend();
        };
    }
    $('sLogin').onsubmit = async e => {
        e.preventDefault(); secret = $('sToken').value;
        try {
            await request('tags');
            pointNames = await request('names');
            storedLayout = await request('layout');
            styles = await request('styles');
            $('designMode').hidden = !!window.accountRole && window.accountRole !== 'admin';
            $('sToken').value = ''; $('sLogin').hidden = true; $('sExit').hidden = false;
            status('正在連線…'); shell(); connect()
        } catch (err) { secret = ''; status(err.message) }
    };
    $('sExit').onclick = () => {
        clearTimeout(retry); clearTimeout(watchdog); ws?.close(); ws = null; secret = ''; online = false;
        $('ackToken').value = ''; $('sLogin').hidden = false; $('sExit').hidden = true;
        points.clear(); tracks.clear(); restored = false; events = []; oldEvents = []; selected = ''; lastAlarm = ''; trendId++;
        $('badge').textContent = ''; $('plot').replaceChildren(); $('trendText').textContent = ''; $('trendTitle').textContent = '歷史趨勢';
        for (const id of ['total', 'bad', 'raised', 'updated']) $(id).textContent = '—';
        alarmKeys.clear(); designer.leave(); Object.assign(doc, normalize(null)); shell(); renderTags(); renderPens(); renderAlarms(); renderStrip(); status('已中斷連線');
    };
    function choose(id) { selected = id; renderTags(); renderPens(); trend() }
    function renderTags() {
        const list = $('tagList'), filter = $('filterTag').value.toLowerCase();
        const scroll = list.scrollTop;
        if (list.contains(document.activeElement) && document.activeElement.matches(':active')) return;
        list.replaceChildren();
        for (const [id, p] of points) {
            if (!(id+' '+pointLabel(id)).toLowerCase().includes(filter)) continue;
            const button = node('button', ''), quality = node('strong', p.quality);
            quality.className = p.quality === 'Good' ? 'ok' : 'warn';
            button.append(node('b', pointNames[id]?.tag || p.tag), node('span', value(p.value)), node('small', pointNames[id]?.plc || p.device), quality);
            if (alarmKeys.has(id)) button.className = 'alarm';
            button.title = id + ' · ' + value(p.value) + ' · ' + stamp(p.utc_ms);
            button.setAttribute('aria-pressed', selected === id);
            button.onclick = () => choose(id);
            list.append(button);
        }
        list.scrollTop = scroll;
        if (!list.childElementCount) list.append(node('small', '沒有符合的資料點'))
    }
    $('filterTag').oninput = renderTags;
    // Rebuilding an open select would close it, so only do so when its choices change.
    function fillPoints(select, current) {
        const ids = [...points.keys()];
        if (current && !points.has(current)) ids.push(current);
        const sig = JSON.stringify(ids.map(id => [id, pointLabel(id)]));
        if (select.dataset.sig !== sig) {
            select.replaceChildren(...ids.map(id => new Option(pointLabel(id), id)));
            select.dataset.sig = sig;
        }
        if (document.activeElement !== select) select.value = current;
    }
    function renderPens() { fillPoints($('trendTag'), selected) }
    $('trendTag').onchange = () => choose($('trendTag').value);
    function renderStrip() {
        const active = events.filter(a => !a.cleared_ms && !a.record), waiting = active.filter(a => !a.ack_ms);
        const a = waiting[0] || active[0];
        $('strip').classList.toggle('on', !!a || !online);
        $('alarmLine').className = a ? 'active' + (waiting.length ? ' unack' : '') : '';
        $('stripLevel').textContent = a ? a.level : '';
        $('stripText').textContent = a ? stamp(a.raised_ms) + '　' + pointLabel(ref(a)) + '　觸發值 ' + value(a.raised_value) + '　（未確認 ' + waiting.length + '，警報中 ' + active.length + '）' :
            online ? '目前沒有作用中的警報' : '尚未取得警報資料';
        if (!online && a) $('stripText').textContent = '連線中斷，以下為最後狀態　' + $('stripText').textContent;
        $('stripAck').hidden = !online || !waiting.length || window.accountRole === 'viewer';
        $('stripAck').onclick = async () => {
            $('stripAck').disabled = true;
            try { await ack(waiting[0]) } catch (err) { $('stripText').textContent = err.message } finally { $('stripAck').disabled = false }
        };
    }
    function restore() {
        let saved = storedLayout;
        if (!saved) try { saved = JSON.parse(localStorage.getItem(layoutKey)) } catch { }
        if (!saved) saved = [...points.keys()].slice(0, 12).map((id, i) => ({ id, x: 30 + i % 5 * 230, y: 30 + Math.floor(i / 5) * 140, type: 'meter', name: '', max: 100 }));
        try { Object.assign(doc, normalize(saved)) } catch { Object.assign(doc, normalize(null)) }
    }
    function renderBoard() {
        const { page, items } = doc, editing = designer.active;
        setPage(board, page);
        board.replaceChildren(...items.map(w => draw(w, points.get(w.id), {
            name: w.type === 'video' ? id => id ? cameraName(id) : editing ? '未選擇攝影機' : '' : pointNames[w.id]?.tag || w.id,
            title: w.id ? pointLabel(w.id) : w.key, unack: alarmKeys.get(w.id), track: tracks.get(w.id), design: editing,
            look: look(styles.find(s => s.id === w.style), w.id, id => points.get(id), id => alarmKeys.has(id))
        })));
        pipes(board, items);
        if (!items.length) board.append(svg('text', { x: page.width / 2, y: page.height / 2, 'font-size': 20, fill: gray, 'text-anchor': 'middle' }, editing ? '從左側工具箱加入圖元' : online ? '尚無圖元，請切換到設計模式新增' : '等待 SCADA 連線'));
        if (editing) designer.overlay();
        renderPeek();
    }
    // Both modes use the whole window; the menu brings the other pages back.
    function shell() {
        const full = !$('scada').hidden && !!secret, editing = designer.active;
        document.body.classList.toggle('full', full);
        document.body.classList.toggle('designing', full && editing);
        if (!full) menu(false);
        $('connect').hidden = full;
        $('runBar').hidden = !full || editing;
        for (const id of ['designBar', 'toolbox', 'inspector', 'designStatus']) $(id).hidden = !editing;
        board.classList.toggle('editing', editing);
        document.title = (doc.page.title || '監控中心') + ' · NVR / SCADA';
        renderBoard();
        window.videoLayer.sync(doc.items, full && !editing);
    }
    window.refreshMimic = shell;
    function menu(on) { document.body.classList.toggle('menu', on); $('menu').setAttribute('aria-expanded', on) }
    $('menu').onclick = $('designMenu').onclick = e => { e.stopPropagation(); menu(!document.body.classList.contains('menu')) };
    $('runFull').onclick = () => $('full').click();
    document.addEventListener('pointerdown', e => { if (!e.target.closest('#tabs, #top, #menu, #designMenu')) menu(false) });
    document.addEventListener('keydown', e => { if (e.key === 'Escape') { menu(false); peek = ''; renderPeek() } });
    async function store(path, body, problem) {
        const response = await fetch('/api/scada/' + path, {
            method: 'POST',
            headers: { Authorization: 'Bearer ' + (window.sessionKey || $('ackToken').value || secret), 'Content-Type': 'application/json' },
            body: JSON.stringify(body)
        });
        if (!response.ok) throw Error(({ 400: problem, 403: '需要管理員權限或寫入權杖', 413: '內容過大，請減少圖元' })[response.status] || '儲存失敗');
    }
    const designer = window.createDesigner({
        doc, paint: renderBoard,
        points: () => [...points.keys()].map(id => [id, pointLabel(id)]),
        selected: type => ['label', 'panel', 'video'].includes(type) ? '' : selected,
        current: id => { const p = points.get(id); return p ? value(p.value) + '（' + p.quality + '）' : '無資料' },
        styles: () => styles,
        cameras: extra => [...new Set([...cameras, ...(extra ? [extra] : [])])].map(id => [id, cameraName(id)]),
        plcs: async () => {
            const r = await fetch('/api/devices', { headers: { Authorization: 'Bearer ' + window.sessionKey }, cache: 'no-store' });
            if (!r.ok) throw Error('無法讀取點位設定');
            return (await r.json()).plcs;
        },
        save: async layout => { await store('layout', layout, '請檢查圖元屬性'); if (!window.sessionKey) $('ackToken').value = ''; storedLayout = layout },
        openStyles: (used, done) => window.openStyles({
            styles, points: [...points.keys()].map(id => [id, pointLabel(id)]), used,
            save: async list => { await store('styles', list, '請檢查樣式名稱、條件與比較值'); styles = list; done() }
        })
    });
    $('designMode').onclick = () => {
        if (!online) return status('連線 SCADA 後才能進入設計模式');
        peek = ''; designer.enter(); shell();
    };
    $('runMode').onclick = () => {
        if (designer.dirty() && !confirm('圖控有未儲存的變更，切換到執行模式會放棄這些變更。確定切換？')) return;
        designer.leave(); shell();
    };
    window.onbeforeunload = e => { if (designer.dirty()) e.preventDefault() };
    // Details of the graphic that was clicked while running.
    let peek = '';
    board.addEventListener('click', e => {
        if (designer.active) return;
        const g = e.target.closest('[data-key]'), w = g && doc.items.find(w => w.key === g.dataset.key);
        peek = w?.id ? w.key : ''; if (w?.id) selected = w.id;
        renderPeek(); renderTags(); renderPens();
    });
    function renderPeek() {
        const w = !designer?.active && doc.items.find(w => w.key === peek), box = $('peek');
        box.hidden = !w;
        if (!w) { box.dataset.key = ''; return }
        if (box.dataset.key !== peek) {
            box.dataset.key = peek;
            const go = (text, tab) => { const b = node('button', text); b.onclick = () => show(tab); return b };
            box.replaceChildren(node('b', pointLabel(w.id)), node('strong', ''), node('small', ''), go('歷史趨勢', 'trendTab'), go('警報與事件', 'alarmTab'));
        }
        const p = points.get(w.id), m = board.getScreenCTM(), o = $('surface').getBoundingClientRect();
        box.children[1].textContent = p ? value(p.value) : '無資料'; box.children[2].textContent = p ? p.quality + ' · ' + stamp(p.utc_ms) : '';
        const left = m.e + (w.x + w.w) * m.a - o.left + 8, fits = left + box.offsetWidth < o.width;
        box.style.left = Math.max(8, fits ? left : m.e + w.x * m.a - o.left - box.offsetWidth - 8) + 'px';
        box.style.top = Math.max(8, Math.min(o.height - box.offsetHeight - 8, m.f + w.y * m.d - o.top)) + 'px';
    }
    new ResizeObserver(() => renderPeek()).observe(board);
    async function trend() {
        const s = points.get(selected), plot = $('plot'), n = ++trendId;
        if (!s || !secret || $('trendPage').hidden) return;
        lastTrend = Date.now();
        const to = $('until').value ? new Date($('until').value).getTime() : lastTrend + 1;
        const from = to - Number($('range').value) * 60000;
        $('trendTitle').textContent = '歷史趨勢 · ' + pointLabel(selected);
        try {
            const rows = await request('history?' + new URLSearchParams({ device: s.device, tag: s.tag, from, to }));
            if (n !== trendId) return;
            plot.replaceChildren();
            const valid = r => r.quality === 'Good' && ['number', 'boolean'].includes(typeof r.value);
            const values = rows.filter(valid).map(r => Number(r.value));
            if (!values.length) { $('trendText').textContent = '此區間沒有有效的數值或布林資料'; return }
            const low = Math.min(...values), high = Math.max(...values), pad = low === high ? 1 : (high - low) * 0.1;
            const x = t => 76 + 1000 * (t - from) / (to - from), y = v => 383 - 360 * (v - low + pad) / (high - low + 2 * pad);
            const label = (x, y, text, anchor) => plot.append(svg('text', { x, y, fill: gray, 'font-size': 13, 'text-anchor': anchor }, text));
            for (let i = 0; i <= 4; i++) {
                const yy = 23 + i * 90;
                plot.append(svg('line', { x1: 76, x2: 1076, y1: yy, y2: yy, stroke: line }), svg('line', { x1: 76 + i * 250, x2: 76 + i * 250, y1: 23, y2: 383, stroke: line }));
                label(68, yy + 4, Number((high + pad - (high - low + 2 * pad) * i / 4).toPrecision(4)), 'end');
                label(76 + i * 250, 408, clock(from + (to - from) * i / 4), i === 0 ? 'start' : i === 4 ? 'end' : 'middle')
            }
            let d = '', area = '', move = true, last;
            const close = () => { if (last !== undefined) area += 'L' + last + ' 383Z'; last = undefined };
            for (const r of rows) {
                if (!valid(r)) { move = true; close(); continue }
                const xx = x(r.utc_ms), yy = y(Number(r.value));
                d += (move ? 'M' : 'L') + xx + ' ' + yy;
                area += (move ? 'M' + xx + ' 383L' : 'L') + xx + ' ' + yy; move = false; last = xx;
                if (values.length <= 300) {
                    const dot = svg('circle', { cx: xx, cy: yy, r: 5, fill: blue });
                    dot.append(svg('title', {}, stamp(r.utc_ms) + ' · ' + value(r.value))); plot.append(dot)
                }
            }
            close();
            plot.prepend(svg('path', { d: area, fill: blue, opacity: .14 }), svg('path', { d, fill: 'none', stroke: blue, 'stroke-width': 2.5, 'stroke-linejoin': 'round' }));
            $('trendText').textContent = values.length + ' 筆有效值 · 最低 ' + value(low) + ' · 最高 ' + value(high) + ' · ' + stamp(to);
        } catch (err) { if (n === trendId) { plot.replaceChildren(); $('trendText').textContent = err.message } }
    }
    $('trendLoad').onclick = $('range').onchange = trend;
    $('follow').onclick = () => { $('until').value = ''; trend() };
    function button(text, action) {
        const b = node('button', text); b.onclick = async () => {
            b.disabled = true;
            try { await action() } catch (err) { note(err.message) } finally { b.disabled = false }
        }; return b
    }
    async function ack(a) {
        const credential = window.sessionKey || $('ackToken').value;
        if (!credential) { $('ackToken').focus(); return note('請輸入 SCADA 確認權杖') }
        $('ackToken').value = '';
        await request('alarms/' + a.id + '/ack', credential);
        note('已確認警報 #' + a.id);
    }
    async function camera(a, history) {
        if (!key) { show('videoTab'); $('token').focus(); return msg('請先連線 NVR，再回到警報選取影片') }
        if (!history && !cameras.includes(a.camera_id)) throw Error('攝影機目前未設定');
        const recordings = history ? await (await api('/api/events/' + a.id + '/recordings')).json() : [];
        if (history && !recordings.length) throw Error('尚無已完成的事件片段，請待關檔後重試');
        if (![...$('camera').options].some(o => o.value === a.camera_id)) $('camera').add(new Option(a.camera_id, a.camera_id));
        show('videoTab'); stop(); query++; $('camera').value = a.camera_id; $('layout').value = '1';
        if (!history) { recent(); search(); live(); return }
        showClips(recordings, a.video_from_ms, a.video_to_ms);
        const first = recordings[0];
        play(first, Math.max(0, (a.video_from_ms - first.start_utc_ms) / 1000));
    }
    function renderAlarms() {
        const body = $('alarmRows'), mode = $('alarmFilter').value;
        body.replaceChildren();
        const seen = new Set();
        for (const a of [...events, ...oldEvents]) {
            if (seen.has(a.id)) continue;
            seen.add(a.id);
            if (mode !== 'all' && a.record !== (mode === 'record')) continue;
            if (mode === 'open' && a.cleared_ms || mode === 'unack' && a.ack_ms || mode === 'cleared' && !a.cleared_ms) continue;
            const tr = document.createElement('tr');
            tr.className = a.record ? '' : (a.cleared_ms ? '' : 'open') + (a.ack_ms ? '' : ' unack');
            for (const field of [stamp(a.raised_ms), pointLabel(ref(a)), a.level, value(a.raised_value)]) tr.append(node('td', field));
            const state = node('td', a.record ? a.cleared_ms === a.raised_ms ? '紀錄' : a.cleared_ms ? '紀錄 · 結束於 ' + stamp(a.cleared_ms) : '紀錄 · 進行中' : a.cleared_ms ? '已恢復 · ' + stamp(a.cleared_ms) : '警報中');
            state.className = a.record ? '' : a.cleared_ms ? 'ok' : 'warn';
            const confirm = node('td', a.ack_ms ? stamp(a.ack_ms) : a.record ? '—' : '');
            if (!a.record && !a.ack_ms && window.accountRole !== 'viewer') confirm.append(button('確認', () => ack(a)));
            const cam = node('td', a.camera_id ? cameraName(a.camera_id) + ' ' : '—');
            if (a.camera_id) cam.append(button('即時', () => camera(a, false)), button('事件回放', () => camera(a, true)));
            tr.append(state, confirm, cam); body.append(tr);
        }
        $('older').hidden = events.length < 2000;
        note('顯示 ' + body.childElementCount + ' 筆');
    }
    $('alarmFilter').onchange = renderAlarms;
    $('older').onclick = async () => {
        try {
            const data = await request('alarms?offset=' + (events.length + oldEvents.length));
            oldEvents.push(...data); renderAlarms(); $('older').hidden = data.length < 2000
        } catch (err) { note(err.message) }
    };
})();
