// Form-designer style editor: toolbox, canvas and property window.
window.createDesigner = ctx => {
    'use strict';
    const { svg, TYPES, COLOURS, create, freeKey, normalize } = window.Mimic;
    const el = id => document.getElementById(id);
    const board = el('diagram'), grid = el('propGrid'), doc = ctx.doc;
    const GRID = 10, SIZES = [[0, 0], [.5, 0], [1, 0], [1, .5], [1, 1], [.5, 1], [0, 1], [0, .5]];
    const CURSORS = ['nwse', 'ns', 'nesw', 'ew', 'nwse', 'ns', 'nesw', 'ew'];
    let on = false, chosen = [], tool = '', act = null, clipboard = '', saved = '', past = [], future = [], now = '';
    let order = 'group', tab = 'props', closed = new Set(), plcs = null;
    const make = (tag, props = {}, ...children) => { const e = Object.assign(document.createElement(tag), props); e.append(...children); return e };
    const text = () => JSON.stringify({ page: doc.page, widgets: doc.items });
    const picked = () => doc.items.filter(w => chosen.includes(w.key));
    const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
    const snap = v => el('snap').checked ? Math.round(v / GRID) * GRID : Math.round(v);
    const dirty = () => on && text() !== saved;
    const note = message => { el('diagramNote').textContent = message };

    /* History */
    function commit() {
        const next = text();
        if (next !== now) { past.push(now); past = past.slice(-100); future = []; now = next }
        refresh();
    }
    function load(state) {
        const next = normalize(JSON.parse(state));
        doc.page = next.page; doc.items = next.items; now = state;
        chosen = chosen.filter(k => doc.items.some(w => w.key === k));
        refresh();
    }
    const undo = () => { if (past.length) { future.push(now); load(past.pop()) } };
    const redo = () => { if (future.length) { past.push(now); load(future.pop()) } };

    /* Commands */
    const bounds = list => {
        const x = Math.min(...list.map(w => w.x)), y = Math.min(...list.map(w => w.y));
        return { x, y, r: Math.max(...list.map(w => w.x + w.w)), b: Math.max(...list.map(w => w.y + w.h)) };
    };
    function keep(w) {
        w.w = clamp(w.w, 10, 7680); w.h = clamp(w.h, 10, 7680);
        w.x = clamp(w.x, 0, Math.max(0, doc.page.width - w.w)); w.y = clamp(w.y, 0, Math.max(0, doc.page.height - w.h));
    }
    function add(type, x, y, point, w, h) {
        if (doc.items.length >= 200) return note('最多 200 個圖元');
        const item = create(type, freeKey(type, new Set(doc.items.map(i => i.key))));
        if (w > 15 && h > 15) Object.assign(item, { w, h });
        item.x = snap(x); item.y = snap(y); item.id = point || ''; keep(item);
        // Backgrounds belong behind what is already there.
        type === 'panel' ? doc.items.unshift(item) : doc.items.push(item);
        chosen = [item.key]; commit();
    }
    function remove() {
        if (!chosen.length) return;
        doc.items = doc.items.filter(w => !chosen.includes(w.key));
        for (const w of doc.items) if (w.links) w.links = w.links.filter(k => !chosen.includes(k));
        chosen = []; commit();
    }
    const copy = () => { if (chosen.length) clipboard = JSON.stringify(picked()) };
    function paste() {
        if (!clipboard) return;
        const list = JSON.parse(clipboard), taken = new Set(doc.items.map(w => w.key)), names = new Map();
        if (doc.items.length + list.length > 200) return note('最多 200 個圖元');
        for (const w of list) { const k = freeKey(w.type, taken); names.set(w.key, k); w.key = k; w.x += 20; w.y += 20; keep(w) }
        for (const w of list) if (w.links) w.links = w.links.map(k => names.get(k)).filter(Boolean);
        clipboard = JSON.stringify(list.map(w => ({ ...w, links: w.links })));
        doc.items.push(...list); chosen = list.map(w => w.key); commit();
    }
    // Like a form designer, the last selected graphic is the reference.
    function align(how) {
        const list = picked(), main = doc.items.find(w => w.key === chosen.at(-1));
        if (!main) return;
        const alone = list.length < 2 ? { x: 0, y: 0, w: doc.page.width, h: doc.page.height } : main;
        for (const w of list) {
            if (w === alone || w.locked) continue;
            if (how === 'left') w.x = alone.x;
            if (how === 'center') w.x = Math.round(alone.x + (alone.w - w.w) / 2);
            if (how === 'right') w.x = alone.x + alone.w - w.w;
            if (how === 'top') w.y = alone.y;
            if (how === 'middle') w.y = Math.round(alone.y + (alone.h - w.h) / 2);
            if (how === 'bottom') w.y = alone.y + alone.h - w.h;
            if (how === 'width' && list.length > 1) w.w = main.w;
            if (how === 'height' && list.length > 1) w.h = main.h;
            keep(w);
        }
        commit();
    }
    function stack(front) {
        const mine = picked(), rest = doc.items.filter(w => !chosen.includes(w.key));
        doc.items = front ? [...rest, ...mine] : [...mine, ...rest]; commit();
    }
    function link() {
        if (chosen.length !== 2) return note('按住 Ctrl 選取兩個圖元，再按連線');
        const [a, b] = chosen.map(k => doc.items.find(w => w.key === k));
        const joined = a.links?.includes(b.key) || b.links?.includes(a.key);
        a.links = (a.links || []).filter(k => k !== b.key); b.links = (b.links || []).filter(k => k !== a.key);
        if (!joined) a.links.push(b.key);
        commit();
    }
    async function save() {
        const state = text();
        el('save').disabled = true;
        try { await ctx.save(JSON.parse(state)); saved = state; refresh(); note('已儲存至資料庫') }
        catch (err) { note(err.message) }
        finally { el('save').disabled = false }
    }
    const COMMANDS = {
        undo, redo, copy, paste, remove, link, front: () => stack(true), back: () => stack(false),
        styles: () => ctx.openStyles(id => doc.items.filter(w => w.style === id).length, refresh)
    };
    for (const b of el('designBar').querySelectorAll('[data-do]')) b.onclick = () => COMMANDS[b.dataset.do]();
    for (const b of el('designBar').querySelectorAll('[data-align]')) b.onclick = () => align(b.dataset.align);
    el('save').onclick = save;
    el('snap').onchange = () => ctx.paint();

    /* Canvas */
    function place(e) { return new DOMPoint(e.clientX, e.clientY).matrixTransform(board.getScreenCTM().inverse()) }
    function overlay() {
        const unit = doc.page.width / board.getBoundingClientRect().width || 1;
        const top = svg('g', { id: 'adorners' });
        if (el('snap').checked) {
            const dots = svg('pattern', { id: 'dots', width: GRID * 2, height: GRID * 2, patternUnits: 'userSpaceOnUse' });
            dots.append(svg('circle', { cx: 0, cy: 0, r: 1.5, fill: 'var(--pipe)' }));
            board.prepend(dots, svg('rect', { width: doc.page.width, height: doc.page.height, fill: 'url(#dots)', 'pointer-events': 'none' }));
        }
        top.append(svg('rect', { width: doc.page.width, height: doc.page.height, fill: 'none', stroke: 'var(--line)', 'stroke-width': unit, 'pointer-events': 'none' }));
        for (const w of picked()) {
            const main = w.key === chosen.at(-1);
            top.append(svg('rect', { x: w.x, y: w.y, width: w.w, height: w.h, fill: 'none', stroke: 'var(--accent)', 'stroke-width': (main ? 2 : 1) * unit, 'stroke-dasharray': w.locked ? 4 * unit : 'none', 'pointer-events': 'none' }));
            if (!w.locked && main) SIZES.forEach(([fx, fy], i) => top.append(svg('rect', {
                x: w.x + w.w * fx - 4.5 * unit, y: w.y + w.h * fy - 4.5 * unit, width: 9 * unit, height: 9 * unit, rx: 2 * unit,
                fill: 'var(--panel)', stroke: 'var(--accent)', 'stroke-width': 1.5 * unit, 'data-handle': i, style: 'cursor:' + CURSORS[i] + '-resize'
            })));
        }
        if (act?.box) top.append(svg('rect', { ...act.box, fill: 'var(--tint)', stroke: 'var(--accent)', 'stroke-width': unit }));
        board.append(top);
    }
    function arm(type) {
        tool = type;
        for (const b of el('tools').querySelectorAll('button')) b.setAttribute('aria-pressed', b.dataset.tool === type);
        board.style.cursor = type ? 'crosshair' : '';
    }
    board.addEventListener('pointerdown', e => {
        if (!on || e.button) return;
        document.activeElement?.blur();
        const at = place(e), handle = e.target.dataset?.handle, g = e.target.closest('[data-key]');
        e.preventDefault(); board.setPointerCapture(e.pointerId);
        if (tool) act = { kind: 'draw', at };
        else if (handle !== undefined) { const w = doc.items.find(w => w.key === chosen.at(-1)); act = { kind: 'size', at, w, from: { ...w }, side: SIZES[handle] } }
        else if (g) {
            const key = g.dataset.key, many = e.ctrlKey || e.metaKey || e.shiftKey;
            if (many) chosen = chosen.includes(key) ? chosen.filter(k => k !== key) : [...chosen, key];
            else chosen = chosen.includes(key) ? [...chosen.filter(k => k !== key), key] : [key];
            const list = picked().filter(w => !w.locked);
            act = { kind: 'move', at, list: list.map(w => [w, w.x, w.y]), box0: list.length ? bounds(list) : null, main: doc.items.find(w => w.key === key) };
            act.start = { x: act.main.x, y: act.main.y };
        } else { act = { kind: 'pick', at, before: e.ctrlKey || e.shiftKey ? chosen : [] }; chosen = act.before }
        refresh();
    });
    board.addEventListener('pointermove', e => {
        if (!on) return;
        const p = place(e);
        el('pointer').textContent = Math.round(p.x) + ', ' + Math.round(p.y);
        if (!act) return;
        const dx = p.x - act.at.x, dy = p.y - act.at.y;
        if (act.kind === 'move' && act.box0) {
            // Move the whole selection by the snapped offset of the graphic under the pointer.
            const mx = clamp(snap(act.start.x + dx) - act.start.x, -act.box0.x, Math.max(-act.box0.x, doc.page.width - act.box0.r));
            const my = clamp(snap(act.start.y + dy) - act.start.y, -act.box0.y, Math.max(-act.box0.y, doc.page.height - act.box0.b));
            for (const [w, x, y] of act.list) { w.x = x + mx; w.y = y + my }
        } else if (act.kind === 'size') {
            const { w, from, side: [sx, sy] } = act;
            let l = from.x, t = from.y, r = from.x + from.w, b = from.y + from.h;
            if (sx === 0) l = clamp(snap(l + dx), 0, r - 20); if (sx === 1) r = clamp(snap(r + dx), l + 20, doc.page.width);
            if (sy === 0) t = clamp(snap(t + dy), 0, b - 20); if (sy === 1) b = clamp(snap(b + dy), t + 20, doc.page.height);
            Object.assign(w, { x: l, y: t, w: r - l, h: b - t });
        } else if (act.kind === 'pick' || act.kind === 'draw') {
            const box = act.box = { x: Math.min(p.x, act.at.x), y: Math.min(p.y, act.at.y), width: Math.abs(dx), height: Math.abs(dy) };
            if (act.kind === 'pick') {
                const hit = doc.items.filter(w => w.x < box.x + box.width && w.x + w.w > box.x && w.y < box.y + box.height && w.y + w.h > box.y);
                chosen = [...new Set([...act.before, ...hit.map(w => w.key)])];
            }
        }
        ctx.paint(); liveFields();
    });
    board.addEventListener('pointerup', () => {
        if (!on || !act) return;
        const { kind, at, box } = act; act = null;
        if (kind === 'draw') { const type = tool; arm(''); add(type, box?.x ?? at.x, box?.y ?? at.y, ctx.selected(type), snap(box?.width || 0), snap(box?.height || 0)) }
        else commit();
    });
    board.addEventListener('pointercancel', () => { if (act) { act = null; load(now) } });
    const surface = el('surface');
    surface.ondragover = e => { if (on) e.preventDefault() };
    surface.ondrop = e => {
        if (!on) return;
        e.preventDefault();
        const type = e.dataTransfer.getData('text/tool'), point = e.dataTransfer.getData('text/point'), p = place(e);
        if (type in TYPES) return add(type, p.x, p.y, ctx.selected(type));
        if (!point) return;
        const g = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-key]');
        const w = g && doc.items.find(w => w.key === g.dataset.key);
        if (w && !['panel', 'video'].includes(w.type)) { w.id = point; chosen = [w.key]; commit() } else add('meter', p.x, p.y, point);
    };

    /* Toolbox */
    for (const group of new Set(Object.values(TYPES).map(t => t.group))) {
        el('tools').append(make('h3', { textContent: group }), ...Object.entries(TYPES).filter(([, t]) => t.group === group).map(([type, t]) => {
            const b = make('button', { type: 'button', textContent: t.name, draggable: true, title: '點選後在畫布上按一下或拖曳出大小；也可直接拖到畫布，或按兩下加入' });
            b.dataset.tool = type; b.setAttribute('aria-pressed', false);
            b.onclick = () => arm(tool === type ? '' : type);
            b.ondblclick = () => { arm(''); const n = doc.items.length % 12; add(type, 40 + n * 30, 40 + n * 30, ctx.selected(type)) };
            b.ondragstart = e => { arm(''); e.dataTransfer.setData('text/tool', type) };
            return b;
        }));
    }
    function renderPoints() {
        const filter = el('pointFilter').value.toLowerCase();
        el('pointList').replaceChildren(...ctx.points().filter(([id, name]) => (id + name).toLowerCase().includes(filter)).map(([id, name]) => {
            const b = make('button', { type: 'button', textContent: name, draggable: true, title: '拖到畫布建立數值表，或拖到圖元上連結' });
            b.ondragstart = e => e.dataTransfer.setData('text/point', id);
            b.ondblclick = () => { const list = picked().filter(w => !['panel', 'video'].includes(w.type)); list.forEach(w => { w.id = id }); if (list.length) commit(); else add('meter', 40, 40, id) };
            return b;
        }));
        if (!el('pointList').childElementCount) el('pointList').append(make('small', { textContent: '沒有符合的資料點' }));
    }
    el('pointFilter').oninput = renderPoints;

    /* Property window */
    const num = (group, key, label, desc, min, max, whole = true) => ({ group, key, label, desc, kind: 'number', min, max, whole });
    function describe(list) {
        if (!list.length) return [
            { group: '外觀', key: 'title', label: '標題', desc: '頁面名稱，顯示在瀏覽器標題。', kind: 'text', max: 60 },
            { group: '外觀', key: 'background', label: '背景色', desc: '頁面底色，會配合深色與淺色主題。', kind: 'select', options: [['', '預設'], ...Object.entries(COLOURS)], clear: true },
            num('版面配置', 'width', '寬度', '頁面的設計寬度。執行時會自動縮放到整個畫面。', 320, 7680), num('版面配置', 'height', '高度', '頁面的設計高度。', 240, 4320),
            { group: '版面配置', key: 'fit', label: '縮放方式', desc: '等比例會保留圖形比例；填滿會拉伸到整個畫面。', kind: 'select', options: [['meet', '等比例'], ['fill', '填滿']] }
        ];
        const types = new Set(list.map(w => w.type)), all = (...t) => [...types].every(x => t.includes(x)), none = (...t) => ![...types].some(x => t.includes(x));
        const points = [['', '（無）'], ...ctx.points()];
        for (const w of list) if (w.id && !points.some(([id]) => id === w.id)) points.push([w.id, w.id + '（不存在）']);
        const rows = [];
        if (list.length === 1) rows.push({ group: '設計', key: 'key', label: '(Name)', desc: '圖元的識別名稱，只能使用英數字、底線、連字號與點，不可重複。', kind: 'key' });
        rows.push({ group: '設計', key: 'locked', label: '鎖定', desc: '鎖定後不能以滑鼠移動或縮放。', kind: 'bool' });
        if (list.length === 1) rows.push({ group: '設計', label: '類型', desc: '圖元類型。', kind: 'read', text: TYPES[list[0].type].name });
        if (none('panel', 'video')) {
            rows.push({ group: '資料', key: 'id', label: '資料點', desc: '顯示哪個 PLC 點位的值。也可從工具箱下方拖曳資料點。', kind: 'select', options: points });
            if (list.length === 1) rows.push({ group: '資料', label: '目前值', desc: '目前讀到的值與品質。', kind: 'live' });
        }
        if (all('gauge', 'bar', 'tank')) rows.push(num('資料', 'max', '量程上限', '對應圖形全滿的數值，下限為 0。', 0, 1e15, false));
        if (none('video')) rows.push({ group: '外觀', key: 'name', label: all('label') ? '文字' : '標題', desc: all('label') ? '顯示的文字。{} 會換成資料點的值，例如「溫度 {} °C」。' : '圖元標題，留空時使用資料點名稱。', kind: 'text', max: 200 });
        if (all('label', 'panel')) rows.push({ ...num('外觀', 'size', '字級', '文字大小，留空使用預設值。', 8, 300), clear: true });
        if (all('label')) rows.push({ group: '外觀', key: 'align', label: '對齊', desc: '文字的水平位置。', kind: 'select', options: [['left', '靠左'], ['center', '置中'], ['right', '靠右']], fallback: 'left' });
        if (none('video')) rows.push({ group: '外觀', key: 'style', label: '共用樣式', desc: '套用共用的外觀與條件。按上方「共用樣式」新增或修改。', kind: 'select', options: [['', '不使用'], ...ctx.styles().map(s => [s.id, s.name])], clear: true });
        if (all('video')) {
            rows.push({ group: '影像', key: 'split', label: '分割', desc: '一個影像圖元內的畫面數。', kind: 'select', options: [[1, '1 分割'], [2, '2 分割'], [4, '4 分割'], [6, '6 分割'], [9, '9 分割']], number: true });
            if (list.length === 1) for (let i = 0; i < list[0].split; i++) rows.push({ group: '影像', key: 'cameras', index: i, label: '攝影機 ' + (i + 1), desc: '第 ' + (i + 1) + ' 格顯示的攝影機。', kind: 'select', options: [['', '（無）'], ...ctx.cameras(list[0].cameras[i])] });
        }
        rows.push(num('版面配置', 'x', 'X', '左邊界位置。', 0, 7680), num('版面配置', 'y', 'Y', '上邊界位置。', 0, 7680), num('版面配置', 'w', '寬度', '圖元寬度。', 10, 7680), num('版面配置', 'h', '高度', '圖元高度。', 10, 7680));
        return rows;
    }
    const read = (target, row) => (row.index === undefined ? target[row.key] : target.cameras[row.index]) ?? row.fallback ?? '';
    function write(targets, row, value) {
        for (const t of targets) {
            if (row.index !== undefined) { while (t.cameras.length <= row.index) t.cameras.push(''); t.cameras[row.index] = value }
            else if (row.key === 'key') { for (const w of doc.items) if (w.links) w.links = w.links.map(k => k === t.key ? value : k); t.key = value; chosen = [value] }
            else if (row.clear && value === '') delete t[row.key];
            else t[row.key] = value;
            if (t !== doc.page) keep(t);
        }
        if (targets[0] === doc.page) doc.items.forEach(keep);
        commit();
    }
    function field(row, targets) {
        if (row.kind === 'read') return make('span', { textContent: row.text });
        if (row.kind === 'live') return make('span', { id: 'liveValue' });
        const values = targets.map(t => read(t, row)), mixed = values.some(v => v !== values[0]), value = mixed ? '' : values[0];
        let e;
        if (row.kind === 'bool') {
            e = make('input', { type: 'checkbox', checked: !!value, indeterminate: mixed });
            e.onchange = () => write(targets, row, e.checked);
            return e;
        }
        if (row.kind === 'select') {
            e = make('select', {}, ...(mixed ? [new Option('（多個值）', '')] : []), ...row.options.map(([v, t]) => new Option(t, v)));
            e.value = String(value);
            e.onchange = () => write(targets, row, row.number ? Number(e.value) : e.value);
            return e;
        }
        e = make('input', { type: row.kind === 'number' ? 'number' : 'text', value, placeholder: mixed ? '（多個值）' : '' });
        if (row.kind === 'number') { e.min = row.min; e.max = row.max; e.step = row.whole ? 1 : 'any' } else if (row.max) e.maxLength = row.max;
        e.onchange = () => {
            let v = e.value;
            if (row.kind === 'number') {
                if (v === '' && row.clear) return write(targets, row, '');
                v = e.valueAsNumber;
                if (!Number.isFinite(v) || v < row.min || v > row.max || row.key === 'max' && v <= 0) { refresh(); return note(row.label + ' 必須介於 ' + row.min + ' 與 ' + row.max) }
                if (row.whole) v = Math.round(v);
            }
            if (row.kind === 'key' && v !== value && (!/^[A-Za-z0-9_.\-]{1,64}$/.test(v) || doc.items.some(w => w.key === v))) { refresh(); return note('(Name) 格式不正確或已被使用') }
            write(targets, row, v);
        };
        e.onkeydown = ev => { if (ev.key === 'Enter') e.blur(); if (ev.key === 'Escape') { e.value = value; e.blur() } };
        return e;
    }
    function section(title, rows) {
        const shut = closed.has(title), head = make('button', { type: 'button', className: 'group', textContent: (shut ? '▸ ' : '▾ ') + title });
        head.setAttribute('aria-expanded', !shut);
        head.onclick = () => { shut ? closed.delete(title) : closed.add(title); renderProps() };
        return [head, ...(shut ? [] : rows)];
    }
    function rowOf(label, control, title, desc) {
        const line = make('label', { className: 'prop' }, make('span', { textContent: label, title: label }), control);
        const help = () => el('propHelp').replaceChildren(make('b', { textContent: title }), desc);
        line.addEventListener('focusin', help); line.addEventListener('pointerenter', help);
        return line;
    }
    function renderProps() {
        const list = picked(), targets = list.length ? list : [doc.page];
        el('propObject').replaceChildren(new Option('頁面', ''), ...(list.length > 1 ? [new Option('已選取 ' + list.length + ' 個圖元', '*')] : []), ...doc.items.map(w => new Option(w.key + '　' + TYPES[w.type].name, '=' + w.key)));
        el('propObject').value = list.length > 1 ? '*' : list.length ? '=' + list[0].key : '';
        for (const [id, active] of [['propGroup', order === 'group'], ['propSort', order === 'name'], ['propTab', tab === 'props'], ['eventTab', tab === 'events']]) el(id).setAttribute('aria-pressed', active);
        const scroll = grid.scrollTop;
        if (tab === 'events') renderEvents(list);
        else {
            const rows = describe(list).map(r => [r, rowOf(r.label, field(r, targets), r.label, r.desc)]);
            if (order === 'name') grid.replaceChildren(...rows.sort((a, b) => a[0].label.localeCompare(b[0].label, 'zh-Hant', { numeric: true })).map(r => r[1]));
            else grid.replaceChildren(...[...new Set(rows.map(([r]) => r.group))].flatMap(g => section(g, rows.filter(([r]) => r.group === g).map(r => r[1]))));
        }
        grid.scrollTop = scroll; liveValue();
    }
    const WHEN = { ge: '≥', le: '≤', eq: '=', ne: '≠', change: '改變', bad: '讀取失敗' };
    function renderEvents(list) {
        const id = list.length === 1 && !['panel', 'video'].includes(list[0].type) ? list[0].id : '';
        if (!id) return grid.replaceChildren(make('p', { textContent: list.length > 1 ? '請只選取一個圖元' : list.length ? '此圖元沒有連結資料點' : '選取圖元以檢視點位事件' }));
        if (!window.editPointEvents) return grid.replaceChildren(make('p', { textContent: '以管理員帳號登入後才能設定事件' }));
        if (!plcs) { grid.replaceChildren(make('p', { textContent: '載入中…' })); return loadEvents() }
        const [plc, tag] = id.split('/'), item = plcs.find(p => p.id === plc)?.tags.find(t => t.id === tag);
        if (!item) return grid.replaceChildren(make('p', { textContent: '設定中找不到這個點位' }));
        const a = item.alarm || {}, open = () => window.editPointEvents(plc, tag);
        const line = (name, value) => { const b = make('button', { type: 'button', className: 'event', textContent: value || '—' }); b.onclick = open; return rowOf(name, b, name, value ? '按一下修改。' : '尚未設定，按一下新增。') };
        const limits = item.kind === 'bool' ? [['觸發值', a.discrete == null ? '' : '= ' + a.discrete]] : item.kind === 'string' ? [] : [['HIHI', 'hihi', '≥'], ['HI', 'hi', '≥'], ['LO', 'lo', '≤'], ['LOLO', 'lolo', '≤']].map(([n, k, s]) => [n, a[k] == null ? '' : s + ' ' + a[k]]);
        const rules = (item.events || []).map(r => line(r.name, WHEN[r.when] + (r.value == null ? '' : ' ' + r.value) + (r.record ? '，僅紀錄' : '，警報')));
        const more = make('button', { type: 'button', textContent: '編輯事件…', onclick: open });
        grid.replaceChildren(...(limits.length ? section('門檻警報', limits.map(([n, v]) => line(n, v))) : []), ...section('事件規則', rules.length ? rules : [make('p', { textContent: '尚未設定' })]), more, make('p', { textContent: '事件屬於點位，連結相同點位的圖元共用。重新啟動服務後生效。' }));
    }
    async function loadEvents() {
        try { plcs = await ctx.plcs() } catch (err) { grid.replaceChildren(make('p', { textContent: err.message })); return }
        if (on && tab === 'events') renderProps();
    }
    window.addEventListener('devices-closed', () => { plcs = null; if (on && tab === 'events') renderProps() });
    function liveValue() { const e = el('liveValue'), w = picked()[0]; if (e && w) e.textContent = w.id ? ctx.current(w.id) : '未連結' }
    // While dragging, only the numbers change.
    function liveFields() { if (act?.kind === 'move' || act?.kind === 'size') { const w = act.w || act.main; note(w.key + '　X ' + w.x + '　Y ' + w.y + '　寬 ' + w.w + '　高 ' + w.h) } }
    el('propObject').onchange = () => { const v = el('propObject').value; if (v !== '*') { chosen = v ? [v.slice(1)] : []; refresh() } };
    el('propGroup').onclick = () => { order = 'group'; renderProps() };
    el('propSort').onclick = () => { order = 'name'; renderProps() };
    el('propTab').onclick = () => { tab = 'props'; renderProps() };
    el('eventTab').onclick = () => { tab = 'events'; renderProps() };

    function refresh() {
        if (!on) return;
        ctx.paint(); renderProps();
        const n = chosen.length, changed = dirty();
        for (const b of el('designBar').querySelectorAll('[data-do]')) b.disabled = { undo: !past.length, redo: !future.length, paste: !clipboard, styles: false, link: n !== 2 }[b.dataset.do] ?? !n;
        for (const b of el('designBar').querySelectorAll('[data-align]')) b.disabled = !n || ['width', 'height'].includes(b.dataset.align) && n < 2;
        el('save').textContent = changed ? '儲存 *' : '儲存';
        note(changed ? '有未儲存的變更' : n ? '已選取 ' + n + ' 個圖元' : '點選圖元以修改屬性，Ctrl 可多選');
    }
    document.addEventListener('keydown', e => {
        if (!on || el('scada').hidden || document.querySelector('dialog[open]')) return;
        const command = e.ctrlKey || e.metaKey, key = e.key.toLowerCase();
        if (command && key === 's') { e.preventDefault(); document.activeElement?.blur(); return save() }
        if (e.target.matches('input, select, textarea')) return;
        const step = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, -1], arrowdown: [0, 1] }[key];
        const run = command ? { z: e.shiftKey ? redo : undo, y: redo, c: copy, v: paste, x: () => { copy(); remove() }, d: () => { copy(); paste() }, a: () => { chosen = doc.items.map(w => w.key); refresh() } }[key]
            : key === 'delete' ? remove : key === 'escape' ? () => { arm(''); if (act) { act = null; load(now) } else { chosen = []; refresh() } }
                : step && chosen.length ? () => {
                    const size = e.shiftKey ? 1 : GRID;
                    for (const w of picked()) if (!w.locked) { w.x += step[0] * size; w.y += step[1] * size; keep(w) }
                    commit();
                } : null;
        if (run) { e.preventDefault(); run() }
    });
    return {
        get active() { return on }, dirty, overlay, tick: liveValue, points: renderPoints,
        get busy() { return !!act },
        enter() { on = true; saved = now = text(); past = []; future = []; chosen = []; plcs = null; arm(''); renderPoints(); refresh() },
        // Leaves without saving: the page returns to its last saved state.
        leave() { if (!on) return; const state = saved; arm(''); act = null; load(state); on = false }
    };
};
