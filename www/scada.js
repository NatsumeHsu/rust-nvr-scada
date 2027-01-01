(() => {
    'use strict';
    const { svg, value, level, quality, stamp, draw, show: paintPage, look, normalize, starter, pointsOf, alarmOf, area } = window.Mimic;
    const node = (name, text) => { const el = document.createElement(name); el.textContent = text; return el };
    let pointNames = {};
    const pointLabel = id => pointNames[id] ? pointNames[id].plc + ' / ' + pointNames[id].tag : id;
    const ref = t => t.device + '/' + t.tag;
    const gray = 'var(--muted)';
    const cache = new Map();
    const board = $('diagram');
    let secret = '', ws, retry, watchdog, online = false, trouble = '正在連線…';
    let points = new Map(), events = [], alarmKeys = new Map();
    // The open page is reached through page and items.
    const doc = {
        pages: normalize(null), at: 0,
        get page() { return this.pages[this.at].page }, set page(v) { this.pages[this.at].page = v },
        get items() { return this.pages[this.at].items }, set items(v) { this.pages[this.at].items = v }
    };
    let automatic = false, cards = null, restored = false, storedLayout = null, styles = [], groups = [];
    const layoutKey = 'scada-layout-v1';
    async function call(path, ack, body) {
        const response = await fetch('/api/scada/' + path, { headers: { Authorization: 'Bearer ' + (ack || secret), ...(body ? { 'Content-Type': 'application/json' } : {}) }, method: ack ? 'POST' : 'GET', body: body && JSON.stringify(body), cache: 'no-store' });
        if (response.status === 401 && window.sessionKey) expired();
        if (!response.ok) throw Error(({ 401: 'SCADA 讀取權杖無效', 403: '確認權杖無效或未啟用', 404: '未啟用 SCADA API', 409: '警報已確認或不存在', 413: '資料過多，請縮短查詢時間' })[response.status] || '請求失敗 ' + response.status);
        return response;
    }
    const request = async (path, ack, body) => { const response = await call(path, ack, body); return response.status === 204 ? null : response.json() };
    // Pages, styles and groups have a version. Saving with an older one is refused.
    const seen = {};
    async function latest(path) { const response = await call(path); return { value: await response.json(), version: response.headers.get('ETag') } }
    async function open(path) { const { value, version } = await latest(path); seen[path] = version; return value }
    const status = text => { $('connectNote').textContent = text };
    // Nothing on the screen may look current after this.
    function offline(why) {
        online = false; trouble = why;
        points.forEach(p => { p.quality = 'Stale'; p.value = null });
        renderBoard(); renderStrip(); panels.update();
    }
    const expired = () => window.signInAgain ? window.signInAgain('登入已到期，請重新登入') : location.reload();
    // Goes on with a new key after signing in again, without loading the page anew.
    window.resumeMimic = token => { secret = key = token; clearTimeout(retry); connect() };
    // Somebody has changed points or cameras while this page was open.
    let applied = 0, round = 0;
    async function renew() {
        const mine = ++round;
        try {
            const [names] = await Promise.all([request('names'), key && loadCameras()]);
            if (mine !== round) return;
            const before = pointNames;
            pointNames = names;
            // Charts and lists took the names when they were made.
            if (Object.keys({ ...before, ...names }).some(id => before[id]?.tag !== names[id]?.tag || before[id]?.plc !== names[id]?.plc)) {
                $('peek').dataset.key = '';
                panels.renew();
            }
            renderStrip(); if (!designer.busy) renderBoard();
            if (designer.active) designer.points(); else window.videoLayer.sync(doc.items, !!secret);
        } catch { if (mine === round && secret) setTimeout(() => { if (mine === round) renew() }, 5000) }
    }
    window.unsavedWork = () => designer.dirty();
    window.designing = () => designer.active;
    function connect() {
        const former = ws, socket = ws = new WebSocket((location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host + '/api/scada/ws');
        former?.close();
        socket.onopen = () => socket.send(secret);
        function guard() { clearTimeout(watchdog); watchdog = setTimeout(() => socket.close(), 12000) }
        guard();
        socket.onclose = () => {
            if (ws !== socket) return;
            clearTimeout(watchdog); offline('與伺服器的連線中斷，畫面資料已停止更新，正在重新連線…');
            retry = setTimeout(connect, 3000);
        };
        socket.onmessage = e => {
            if (ws !== socket) return;
            guard(); const packet = JSON.parse(e.data);
            if (packet.error === 'login') { ws = null; clearTimeout(watchdog); offline('登入已到期，畫面資料已停止更新'); return expired() }
            if (packet.error) return offline('資料庫暫時無法使用，畫面資料已停止更新');
            if (packet.settings) { if (applied !== packet.settings) renew(); applied = packet.settings; return }
            online = true; status('');
            const previous = points;
            points = new Map(packet.tags.map(p => [ref(p), p]));
            // The first sample can arrive after the settings notification.
            if (designer.active && (previous.size !== points.size || packet.tags.some(p => !previous.has(ref(p))))) designer.points();
            events = packet.alarms;
            const active = events.filter(a => !a.cleared_ms && !a.record);
            alarmKeys = new Map();
            for (const a of active) alarmKeys.set(ref(a), alarmKeys.get(ref(a)) || !a.ack_ms);
            if (!restored && !designer.active && (points.size || storedLayout)) { restore(); restored = true; shell(); hint() }
            renderStrip(); if (!designer.busy) renderBoard();
            if (designer.active) designer.tick();
            panels.update();
        };
    }
    $('sLogin').onsubmit = async e => {
        e.preventDefault(); secret = $('sToken').value;
        try {
            await request('tags');
            pointNames = await request('names');
            storedLayout = await open('layout');
            styles = await open('styles'); groups = await open('groups');
            $('designMode').hidden = !!window.accountRole && window.accountRole !== 'admin';
            $('sToken').value = ''; $('sLogin').hidden = true;
            status('正在連線…');
            window.Pickers.connect((path, options = {}) => fetch('/api/scada/' + path, { ...options, cache: 'no-store', headers: { Authorization: 'Bearer ' + (options.method ? window.sessionKey || $('ackToken').value || secret : secret) } }), renderBoard);
            shell(); connect()
        } catch (err) { secret = ''; status(err.message) }
    };
    function renderStrip() {
        const active = events.filter(a => !a.cleared_ms && !a.record), waiting = active.filter(a => !a.ack_ms);
        const a = waiting[0] || active[0];
        $('strip').classList.toggle('on', !!a || !online);
        $('alarmLine').className = (a ? 'active' + (waiting.length ? ' unack' : '') : '') + (online ? '' : ' lost');
        $('stripLevel').textContent = a ? level(a.level) : '';
        $('stripText').textContent = a ? stamp(a.raised_ms) + '　' + pointLabel(ref(a)) + (a.raised_value == null ? '' : '　觸發值 ' + value(a.raised_value)) + (waiting.length ? '' : '　（已確認，尚未恢復）') :
            online ? '目前沒有作用中的警報' : trouble;
        if (!online && a) $('stripText').textContent = trouble + '　最後狀態：' + $('stripText').textContent;
        $('stripAck').hidden = !online || !waiting.length || window.accountRole === 'viewer';
        $('stripAll').hidden = !active.length; $('stripAll').textContent = '全部 ' + active.length + ' 筆' + (waiting.length ? '（' + waiting.length + ' 未確認）' : '');
        $('stripAck').onclick = async () => {
            $('stripAck').disabled = true;
            try { await ack(waiting[0]) } catch (err) { $('stripText').textContent = err.message } finally { $('stripAck').disabled = false }
        };
    }
    function restore() {
        let saved = storedLayout;
        if (!saved) try { saved = JSON.parse(localStorage.getItem(layoutKey)) } catch { }
        automatic = !saved; cards = null;
        if (!saved) saved = { widgets: starter([...points.keys()].slice(0, 12).map(id => [id, pointNames[id]?.tag || id])) };
        try { doc.pages = normalize(saved) } catch { doc.pages = normalize(null) }
        doc.at = Math.max(0, doc.pages.findIndex(p => '#' + p.id === location.hash));
    }
    // Opens another page. Charts, lists and pictures of the former one are closed.
    function turn(at) {
        doc.at = at; peek = ''; mouse.reset(); cache.clear(); panels.clear();
        history.replaceState(null, '', '#' + doc.pages[at].id);
        shell();
    }
    const openPage = id => { const at = doc.pages.findIndex(p => p.id === id); if (at >= 0 && at !== doc.at) turn(at) };
    window.onhashchange = () => { if (!designer.active) openPage(location.hash.slice(1)) };
    function renderBoard() {
        // Only the generated starter page follows the first twelve live points.
        if (automatic && !storedLayout && !designer.active) {
            const list = [...points.keys()].slice(0, 12).map(id => [id, pointNames[id]?.tag || id]);
            const signature = JSON.stringify(list);
            if (signature !== cards) {
                cards = signature;
                doc.items = normalize({ widgets: starter(list) })[0].items;
            }
        }
        const { page, items } = doc, editing = designer.active;
        for (const key of cache.keys()) if (!items.some(w => w.key === key)) { cache.delete(key); panels.drop(key) }
        paintPage(board, page, items, items.map(w => draw(w, pointsOf(w).map(id => points.get(id)), {
            name: w.type === 'video' ? id => id ? cameraName(id) : editing ? '未選擇攝影機' : '' : '',
            title: pointsOf(w).map(pointLabel).join('、') || w.key, unack: alarmOf(w, alarmKeys), design: editing, cache, panel: w => panels.get(w),
            look: look(styles.find(s => s.id === w.style), w.id, id => points.get(id), id => alarmKeys.has(id), editing ? {} : { hover: mouse.on(w.key), press: mouse.pressed(w.key) })
        })));
        const start = !editing && online && doc.pages.every(p => !p.items.length);
        if (!items.length && !start) board.append(svg('text', { x: page.width / 2, y: page.height / 2, 'font-size': 20, fill: gray, 'text-anchor': 'middle' }, editing ? '從左側工具箱拖曳圖元到這裡，或拖曳資料點直接顯示數值' : online ? '這一頁還沒有圖元' : '等待連線'));
        renderGuide(start);
        if (editing) designer.overlay();
        renderPeek();
    }
    function shell() {
        const full = !!secret, editing = designer.active;
        document.body.classList.toggle('full', full);
        document.body.classList.toggle('designing', full && editing);
        $('connect').hidden = full;
        $('runBar').hidden = true;
        for (const id of ['designBar', 'sheets', 'toolbox', 'inspector', 'designStatus']) $(id).hidden = !editing;
        board.classList.toggle('editing', editing);
        document.title = doc.page.title + ' · NVR / SCADA';
        $('pageNav').hidden = doc.pages.length < 2;
        $('pageNav').replaceChildren(...doc.pages.map((p, i) => { const b = node('button', p.page.title); b.setAttribute('aria-pressed', i === doc.at); b.onclick = () => openPage(p.id); return b }));
        renderBoard();
        window.videoLayer.sync(doc.items, full && !editing);
    }
    window.refreshMimic = shell;
    // Without any drawing there is nothing to watch yet, so show how to get there.
    let guided = '';
    function renderGuide(on) {
        const box = $('guide'), admin = !window.accountRole || window.accountRole === 'admin', state = on ? JSON.stringify([admin, points.size > 0, cameras.length > 0, !!window.weakPassword]) : '';
        if (state === guided) return;
        guided = state; box.hidden = !on; if (!on) return;
        if (!admin) return box.replaceChildren(node('h2', '還沒有圖面'), node('p', '請管理員登入後新增圖面。'));
        const step = (done, title, help, act) => { const b = node('button', ''); b.append(node('i', done ? '✓' : ''), node('b', title), node('small', help)); b.classList.toggle('done', done); b.onclick = act; return b };
        box.replaceChildren(node('h2', '開始使用'),
            ...(window.weakPassword ? [step(false, '修改預設密碼', '目前任何人都能用預設密碼登入', () => window.openSystem())] : []),
            ...(window.openDevices ? [step(points.size > 0, '新增 PLC 和點位', points.size ? '已有 ' + points.size + ' 個點位' : '設定連線，再加入要讀取的點位', () => window.openDevices('plc')),
            step(cameras.length > 0, '新增攝影機', cameras.length ? '已有 ' + cameras.length + ' 台攝影機' : '不需要影像可以略過', () => window.openDevices('camera'))] : []),
            step(false, '設計圖面', '把點位、影像和趨勢圖放到畫面上', () => $('designMode').click()));
    }
    document.addEventListener('keydown', e => {
        if (designer.active || !secret || document.querySelector('dialog[open]') || e.target.matches?.('input, select, textarea')) return;
        if (e.key === 'Escape') { menu.hidden = true; peek = ''; renderPeek() }
        const by = { PageDown: 1, PageUp: -1 }[e.key];
        if (by && doc.pages[doc.at + by]) { e.preventDefault(); turn(doc.at + by) }
    });
    // Everything that is not a graphic is in this menu, so that the drawing has the whole window.
    const menu = $('runBar');
    document.addEventListener('contextmenu', e => {
        if (designer.active || !secret || document.querySelector('dialog[open]') || e.target.closest('input, textarea')) return;
        e.preventDefault(); if (menu.contains(e.target)) return;
        menu.hidden = false; localStorage.setItem('menuSeen', '1');
        $('openFilms').hidden = !cameras.length && !archived.length; $('openTrend').hidden = !points.size;
        // The menu key gives no useful position.
        menu.style.left = Math.max(4, Math.min(e.clientX, innerWidth - menu.offsetWidth - 4)) + 'px';
        menu.style.top = Math.max(4, Math.min(e.clientY, innerHeight - menu.offsetHeight - 4)) + 'px';
        menu.querySelector('button:not([hidden])').focus({ focusVisible: false });
    });
    document.addEventListener('pointerdown', e => { if (!menu.contains(e.target)) menu.hidden = true });
    menu.addEventListener('click', e => { if (e.target.closest('button')) menu.hidden = true });
    // A window for a single chart, list or player that is not on the page.
    const extra = node('dialog', ''); extra.className = 'window extra';
    const extraTitle = node('h2', ''), extraBox = node('div', ''), extraClose = node('button', '關閉'), extraHead = node('div', '');
    extraHead.className = 'caption'; extraBox.className = 'content'; extraHead.append(extraTitle, extraClose); extra.append(extraHead, extraBox); document.body.append(extra);
    extraClose.onclick = () => extra.close(); // The event comes late, when the window may already show something else.
    extra.onclose = () => { if (extra.open) return; extraBox.replaceChildren(); panels.drop('#extra') };
    function pop(title, type, panel) {
        extraTitle.textContent = title; panels.drop('#extra');
        extraBox.replaceChildren(panels.get({ key: '#extra', type, panel: { bare: true, size: 14, pens: [], ...panel } })); extra.showModal();
    }
    window.openRecordings = id => pop('錄影回放' + (id ? '　' + cameraName(id) : ''), 'player', id ? { camera: id } : {});
    // These only show something, so a click beside the window is enough to close it.
    extra.addEventListener('pointerdown', e => { if (e.target === extra) extra.close() });
    const openAlarms = () => pop('目前的警報', 'alarms', {});
    $('openAlarms').onclick = () => pop('警報與事件', 'alarmlog', {});
    $('openTrend').onclick = () => pop('歷史趨勢', 'history', { minutes: 60 });
    $('openFilms').onclick = () => window.openRecordings();
    $('stripAll').onclick = openAlarms;
    $('stripText').onclick = () => { if (!$('stripAll').hidden) openAlarms() };
    async function store(path, body, problem, version) {
        const response = await fetch('/api/scada/' + path, {
            method: 'POST',
            headers: { Authorization: 'Bearer ' + (window.sessionKey || $('ackToken').value || secret), 'Content-Type': 'application/json', ...(version ? { 'If-Match': version } : {}) },
            body: JSON.stringify(body)
        });
        if (response.status === 412) return null;
        if (response.status === 401 && window.sessionKey) { expired(); throw Error('尚未儲存，請重新登入後再儲存一次') }
        if (!response.ok) throw Error(({ 400: problem, 403: '需要管理員權限或寫入權杖', 413: '內容過大，請減少圖元' })[response.status] || '儲存失敗');
        return response.headers.get('ETag') || 'saved';
    }
    // Saves a list that started as base. When somebody else has saved since, join puts both changes together, or throws to give up.
    async function share(path, problem, base, mine, join, pack = x => x, unpack = x => x) {
        let version = seen[path], done;
        while (!(done = await store(path, pack(mine), problem, version))) {
            const now = await latest(path), theirs = unpack(now.value);
            mine = join(base, mine, theirs); base = theirs; version = now.version;
        }
        seen[path] = done; return mine;
    }
    // The user decides about a style or group that both have changed.
    const shareList = (path, problem, what, base, mine) => share(path, problem, base, mine, (b, m, t) => {
        const { list, both } = window.Join.lists(b, m, t), names = both.map(id => '「' + (t.find(x => x.id === id) || b.find(x => x.id === id)).name + '」').join('、');
        if (both.length && !confirm('你編輯期間，其他人也修改了' + what + names + '。要以你的版本取代嗎？')) throw Error('尚未儲存。重新載入畫面可看到其他人的版本');
        return list;
    });
    // In the order of the settings: 2 comes before 10.
    const listed = () => [...points.keys()].sort((a, b) => a.localeCompare(b, 'en', { numeric: true })).map(id => [id, pointLabel(id)]);
    const panels = window.createPanels({
        request, label: pointLabel, tag: id => pointNames[id]?.tag || id, stamp, clock,
        point: id => points.get(id), events: () => events, online: () => online,
        points: listed, groups: () => groups,
        ack, ackAll, mayAck: () => window.accountRole !== 'viewer'
    });
    const designer = window.createDesigner({
        doc, paint: renderBoard, turn,
        points: listed,
        tag: id => pointNames[id]?.tag || id,
        current: id => { const p = points.get(id); return p ? value(p.value) + (p.quality === 'Good' ? '' : '（' + quality(p.quality) + '）') : '無資料' },
        styles: () => styles,
        cameras: extra => [...new Set([...cameras, ...extra.filter(Boolean)])].map(id => [id, cameraName(id)]),
        plcNames: () => [...new Map([...points.keys()].map(id => [id.split('/')[0], pointNames[id]?.plc || id.split('/')[0]]))],
        plcs: async () => {
            const r = await fetch('/api/devices', { headers: { Authorization: 'Bearer ' + window.sessionKey }, cache: 'no-store' });
            if (r.status === 401) expired();
            if (!r.ok) throw Error('無法讀取點位設定');
            const { plcs, variables, parameters, templates } = await r.json();
            const named = tag => ({ ...tag, templates: tag.templates?.map(u => ({ ...u, name: templates.find(t => t.id === u.id)?.name ?? u.id })) });
            const made = (id, list) => ({ id, tags: list.map(t => ({ ...named(t), internal: true })) });
            return [...plcs.map(p => ({ ...p, tags: p.tags.map(named) })), made('var', variables), made('par', parameters)];
        },
        save: async (mine, base) => {
            let others = [], copies = [];
            const stored = await share('layout', '請檢查圖元屬性', base, mine, (b, m, t) => { const joined = window.Join.pages(b, m, t); others.push(...joined.theirs); copies.push(...joined.copies); return joined.list },
                pages => ({ pages }), layout => normalize(layout).map(({ id, page, items }) => ({ id, page, widgets: items })));
            if (!window.sessionKey) $('ackToken').value = '';
            storedLayout = { pages: stored }; others = [...new Set(others)];
            return { stored, message: !others.length ? '已儲存至資料庫' : '已儲存，並保留其他人修改的頁面：' + others.join('、') + (copies.length ? '。你們都改過的頁面，你的版本另存為：' + copies.join('、') : '') };
        },
        editAction: options => window.Actions.edit({
            ...options, pages: doc.pages, cameras: cameras.map(id => [id, cameraName(id)]),
            programs: async () => {
                const r = await fetch('/api/programs', { headers: { Authorization: 'Bearer ' + window.sessionKey }, cache: 'no-store' });
                if (r.status === 401) expired();
                if (!r.ok) throw Error('以管理員帳號登入後才能選擇後端程式');
                return r.json();
            }
        }),
        groups: () => groups,
        openGroups: done => window.openGroups({
            groups, points: listed(),
            save: async (list, base) => { groups = await shareList('groups', '請檢查群組名稱與點位', '群組', base, list); cache.clear(); done(); return groups }
        }),
        openStyles: (used, done, pictures) => window.openStyles({
            styles, pictures, points: listed(), used,
            save: async (list, base) => { styles = await shareList('styles', '請檢查樣式名稱、條件與比較值', '樣式', base, list); done(); return styles }
        })
    });
    $('designMode').onclick = async () => {
        if (!online) return message('連線恢復後才能進入設計模式', true);
        // The page may have been open for days. Start from what others have saved since.
        try {
            const [layout, looks, sets] = await Promise.all(['layout', 'styles', 'groups'].map(latest));
            styles = looks.value; groups = sets.value; seen.styles = looks.version; seen.groups = sets.version;
            if (layout.version !== seen.layout) { storedLayout = layout.value; seen.layout = layout.version; cache.clear(); restore() }
        } catch (err) { return message(err.message, true) }
        peek = ''; mouse.reset(); designer.enter(); shell();
    };
    $('runMode').onclick = () => {
        if (designer.dirty() && !confirm('圖控有未儲存的變更，切換到執行模式會放棄這些變更。確定切換？')) return;
        designer.leave(); shell();
    };
    window.onbeforeunload = e => { if (designer.dirty()) e.preventDefault() };
    // Details of the graphic that was clicked while running.
    let peek = '';
    function details(w) { peek = w?.id ? w.key : ''; renderPeek() }
    let toastEnd;
    function message(text, bad) {
        const box = $('toast'); box.textContent = text; box.hidden = !text; box.classList.toggle('bad', !!bad);
        clearTimeout(toastEnd); toastEnd = setTimeout(() => { box.hidden = true }, bad ? 12000 : 6000);
    }
    // Parameters belong to the service. They are the only points that a screen can change.
    const mayChange = id => !!pointNames[id]?.parameter && !!window.sessionKey && window.accountRole !== 'viewer';
    async function setParameter(id, next) {
        if (!pointNames[id]?.parameter) throw Error(pointLabel(id) + ' 不是參數，不能修改');
        const r = await fetch('/api/parameters/' + encodeURIComponent(id.split('/')[1]), { method: 'POST', headers: { Authorization: 'Bearer ' + window.sessionKey, 'Content-Type': 'application/json' }, body: JSON.stringify({ value: next }) });
        if (r.status === 401) { expired(); throw Error('登入已到期，參數沒有修改') }
        if (!r.ok) throw Error(r.status === 403 ? '沒有修改參數的權限' : await r.text() || '參數修改失敗');
        message(pointLabel(id) + ' 已改為 ' + value(next));
    }
    function setter(id) {
        const { kind, min, max } = pointNames[id].parameter, now = points.get(id)?.value, form = node('form', ''), apply = node('button', '設定');
        const input = kind === 'bool' ? document.createElement('select') : Object.assign(document.createElement('input'), kind === 'number' ? { type: 'number', step: 'any', required: true, min: min ?? '', max: max ?? '' } : { type: 'text', maxLength: 250 });
        if (kind === 'bool') input.append(new Option('0', 'false'), new Option('1', 'true'));
        input.value = now ?? ''; input.title = input.ariaLabel = '新的 ' + pointLabel(id) + (min == null && max == null ? '' : '，範圍 ' + (min ?? '') + ' ～ ' + (max ?? ''));
        form.append(input, apply);
        form.onsubmit = async e => {
            e.preventDefault(); apply.disabled = true;
            try { await setParameter(id, kind === 'number' ? input.valueAsNumber : kind === 'bool' ? input.value === 'true' : input.value) } catch (err) { message(err.message, true) } finally { apply.disabled = false }
        };
        return form;
    }
    // The menu has no button of its own, so tell about it until it was opened once.
    const hint = () => { if (!localStorage.getItem('menuSeen') && doc.pages.some(p => p.items.length)) message('按滑鼠右鍵開啟選單：切換頁面、警報、歷史趨勢與錄影') };
    const shown = w => pointsOf(w).map(id => ({ id, name: pointLabel(id), value: points.get(id)?.value ?? null, quality: points.get(id)?.quality || 'Bad' }));
    const go = by => { if (doc.pages[doc.at + by]) turn(doc.at + by) };
    const COMMANDS = {
        page: (w, target) => openPage(target), home: () => openPage(doc.pages[0].id), previous: () => go(-1), next: () => go(1), details,
        trend: w => pop('歷史趨勢　' + (w.name || w.key).split('\n')[0].slice(0, 40), 'history', { pens: pointsOf(w).slice(0, 8).map(id => ({ id })), minutes: 60 }),
        log: w => pop('警報與事件', 'alarmlog', w?.id ? { find: pointLabel(w.id) } : {}), recordings: (w, target) => window.openRecordings(target),
        ack: async w => {
            const mine = new Set(pointsOf(w)), open = events.filter(a => mine.has(ref(a)) && !a.ack_ms && !a.record);
            if (open.length) await ackAll(open);
            message(open.length ? '已確認 ' + open.length + ' 筆警報' : '沒有待確認的警報');
        },
        fullscreen: () => $('full').click(), theme: () => $('theme').click()
    };
    async function program(w, action) {
        const page = doc.pages[doc.at].id; message(action.program + ' 執行中…');
        const r = await fetch('/api/programs/run', { method: 'POST', headers: { Authorization: 'Bearer ' + window.sessionKey, 'Content-Type': 'application/json' }, body: JSON.stringify({ page, key: w.key, action }) });
        if (r.status === 401) { expired(); throw Error('登入已到期，程式沒有執行') }
        if (!r.ok) throw Error(r.status === 403 ? '沒有執行程式的權限' : await r.text() || '程式執行失敗');
        const { code, output } = await r.json();
        message(action.program + (code ? ' 結束，代碼 ' + code : ' 已完成') + (output ? '\n' + output.slice(0, 600) : ''), code !== 0);
    }
    const running = new Set();
    async function perform(w, action, event) {
        // The same action does not start again before it has ended.
        const id = doc.pages[doc.at].id + '/' + w.key + '/' + action.on;
        if (running.has(id)) return;
        running.add(id);
        try {
            if (action.confirm && !confirm(action.confirm)) return;
            if (action.do === 'command') await COMMANDS[action.command]?.(w, action.target);
            else if (action.do === 'program') await program(w, action);
            else await window.Actions.compile(action.code)(event, structuredClone(w), shown(w), { open: openPage, message, value: id => points.get(id)?.quality === 'Good' ? points.get(id).value : null, command: (name, target) => COMMANDS[name]?.(w, target), set: setParameter });
        } catch (err) { message((action.do === 'script' ? w.key + ' 的函式錯誤：' : '') + err.message, true) } finally { running.delete(id) }
    }
    const mouse = window.Actions.listen(board, {
        change: key => { const w = doc.items.find(w => w.key === key), s = w?.style && styles.find(s => s.id === w.style); if (s?.hover || s?.press) renderBoard() },
        active: () => !!secret && !designer.active, find: key => doc.items.find(w => w.key === key), run: perform,
        plain: key => { const w = doc.items.find(w => w.key === key); if (!w?.panel) details(w) }
    });
    function renderPeek() {
        const w = !designer?.active && doc.items.find(w => w.key === peek), box = $('peek');
        box.hidden = !w;
        if (!w) { box.dataset.key = ''; return }
        if (box.dataset.key !== peek) {
            box.dataset.key = peek;
            const link = (text, act) => { const b = node('button', text); b.onclick = act; return b }, name = pointLabel(w.id);
            box.replaceChildren(...pointsOf(w).flatMap(id => [node('b', pointLabel(id)), node('strong', ''), node('small', '')]), ...pointsOf(w).filter(mayChange).map(setter), link('歷史趨勢', () => pop('歷史趨勢　' + name, 'history', { pens: pointsOf(w).slice(0, 8).map(id => ({ id })), minutes: 60 })), link('警報與事件', () => pop('警報與事件　' + name, 'alarmlog', { find: name })));
            box.classList.toggle('many', pointsOf(w).length > 1);
        }
        const m = board.getScreenCTM(), o = $('surface').getBoundingClientRect();
        pointsOf(w).forEach((id, i) => {
            const p = points.get(id);
            box.children[i * 3 + 1].textContent = p ? value(p.value) : '無資料'; box.children[i * 3 + 2].textContent = p ? quality(p.quality) + ' · ' + stamp(p.utc_ms) : '';
        });
        const a = area(w), left = m.e + (a.x + a.w) * m.a - o.left + 8, fits = left + box.offsetWidth < o.width;
        box.style.left = Math.max(8, fits ? left : m.e + a.x * m.a - o.left - box.offsetWidth - 8) + 'px';
        box.style.top = Math.max(8, Math.min(o.height - box.offsetHeight - 8, m.f + a.y * m.d - o.top)) + 'px';
    }
    new ResizeObserver(() => renderPeek()).observe(board);
    function credential() {
        const found = window.sessionKey || $('ackToken').value;
        if (!found) { $('ackToken').focus(); throw Error('請輸入 SCADA 確認權杖') }
        $('ackToken').value = ''; return found;
    }
    async function ack(a) { await request('alarms/' + a.id + '/ack', credential()) }
    // Only those that were on the screen. Alarms that come in meanwhile still need a look.
    async function ackAll(list) { await request('alarms/ack', credential(), list.map(a => a.id)) }
})();
