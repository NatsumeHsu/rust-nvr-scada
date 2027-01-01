// Form-designer style editor: toolbox, canvas and property window.
window.createDesigner = ctx => {
    'use strict';
    const { svg, TYPES, SHAPES, FONTS, route, settle, create, freeKey, normalize, pointsOf, relabel, centre, turned, area } = window.Mimic, Pickers = window.Pickers;
    const el = id => document.getElementById(id);
    const board = el('diagram'), grid = el('propGrid'), doc = ctx.doc;
    const GRID = 10, SIZES = [[0, 0], [.5, 0], [1, 0], [1, .5], [1, 1], [.5, 1], [0, 1], [0, .5]];
    const CURSORS = ['nwse', 'ns', 'nesw', 'ew', 'nwse', 'ns', 'nesw', 'ew'];
    let on = false, chosen = [], tool = '', act = null, clipboard = '', saved = '', past = [], future = [], now = '';
    let order = 'group', tab = 'props', closed = new Set(), plcs = null;
    const make = (tag, props = {}, ...children) => { const e = Object.assign(document.createElement(tag), props); e.append(...children); return e };
    const pack = pages => JSON.stringify({ pages: pages.map(({ id, page, items }) => ({ id, page, widgets: items })) }), text = () => pack(doc.pages);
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
        // Undoing shows the page on which something changes.
        const next = normalize(JSON.parse(state)), flat = p => JSON.stringify([p?.id, p?.page, p?.items]), here = doc.pages[doc.at].id;
        let at = next.findIndex((p, i) => flat(p) !== flat(doc.pages[i]));
        if (at < 0 || next.length !== doc.pages.length) at = next.findIndex(p => p.id === here);
        doc.pages = next; now = state; ctx.turn(Math.max(0, at));
        chosen = chosen.filter(k => doc.items.some(w => w.key === k));
        refresh();
    }
    const undo = () => { if (past.length) { future.push(now); load(past.pop()) } };
    const redo = () => { if (future.length) { past.push(now); load(future.pop()) } };

    /* Commands */
    const bounds = list => {
        const all = list.map(area), x = Math.min(...all.map(a => a.x)), y = Math.min(...all.map(a => a.y));
        return { x, y, r: Math.max(...all.map(a => a.x + a.w)), b: Math.max(...all.map(a => a.y + a.h)) };
    };
    // A pipe grows by moving its points apart.
    function resize(w, width, height) {
        if (w.type !== 'pipe') { w.w = width; w.h = height; return }
        const fx = w.w ? width / w.w : 1, fy = w.h ? height / w.h : 1;
        w.pipe = { ...w.pipe, points: w.pipe.points.map(([x, y]) => [Math.round(x * fx), Math.round(y * fy)]) }; settle(w);
    }
    function keep(w) {
        if (w.type !== 'pipe') { w.w = clamp(w.w, 10, 7680); w.h = clamp(w.h, 10, 7680) }
        // What counts is the place that it takes up after turning.
        const a = area(w), x = clamp(a.x, 0, Math.max(0, doc.page.width - a.w)), y = clamp(a.y, 0, Math.max(0, doc.page.height - a.h));
        if (x !== a.x) w.x = w.angle ? Math.round(w.x + x - a.x) : x; if (y !== a.y) w.y = w.angle ? Math.round(w.y + y - a.y) : y;
    }
    // After a change in the frame of a turned graphic, the centre has moved. This puts it where the frame showed it.
    function reseat(w, c, angle) {
        if (!angle) return;
        const now = centre(w), to = turned(now, c, angle);
        w.x = Math.round((w.x + to.x - now.x) * 10) / 10; w.y = Math.round((w.y + to.y - now.y) * 10) / 10;
    }
    function add(type, x, y, point, w, h) {
        if (doc.items.length >= 200) return note('每頁最多 200 個圖元');
        const item = create(type, freeKey(type, new Set(doc.items.map(i => i.key))));
        if (w > 15 && h > 15) Object.assign(item, { w, h });
        item.x = snap(x); item.y = snap(y); item.id = point || ''; keep(item);
        if (point) item.name = ctx.tag(point) + ' {}';
        doc.items.push(item);
        chosen = [item.key]; commit();
    }
    // A chart takes a further curve, other graphics change their point.
    function linkPoint(w, id) {
        if (['trend', 'history'].includes(w.type)) {
            // Adding a point to a group chart starts from the points of the group.
            if (w.panel.group) { const { group, ...rest } = w.panel; w.panel = { ...rest, pens: (ctx.groups().find(g => g.id === group)?.points || []).map(id => ({ id })) } }
            if (w.panel.pens.length >= 8 || w.panel.pens.some(p => p.id === id)) return false;
            w.panel = { ...w.panel, pens: [...w.panel.pens, { id }] }; return true;
        }
        if (!['label', 'pipe'].includes(w.type)) return false;
        const list = pointsOf(w);
        if (list.includes(id) || list.length >= 20) return false;
        bind(w, [...list, id]); return true;
    }
    // A text that shows values also gets those of further points.
    function bind(w, list) {
        const old = pointsOf(w);
        if (w.type === 'label') {
            if (list.length <= old.length) w.name = relabel(w.name, old, list, ctx.tag);
            else if (old.length) w.name = (w.name || '{}') + '\n' + ctx.tag(list.at(-1)) + ' {' + list.length + '}';
        }
        w.id = list[0] || ''; if (list.length > 1) w.points = list.slice(1); else delete w.points;
    }
    function dropGroup(w, id, x, y) {
        if (w && ['trend', 'history'].includes(w.type)) { w.panel = { ...w.panel, group: id }; chosen = [w.key]; return commit() }
        add('history', x, y); const made = doc.items.find(i => i.key === chosen[0]);
        made.panel = { ...made.panel, group: id }; now = past.pop(); commit();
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
        const list = JSON.parse(clipboard), taken = new Set(doc.items.map(w => w.key)), names = new Map(), groups = new Map(), used = new Set(doc.items.map(w => w.group));
        for (const w of list) if (w.group) { if (!groups.has(w.group)) { let n = 1; while (used.has('group' + n)) n++; used.add('group' + n); groups.set(w.group, 'group' + n) } w.group = groups.get(w.group) }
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
        const alone = list.length < 2 ? { x: 0, y: 0, w: doc.page.width, h: doc.page.height } : area(main);
        for (const w of list) {
            if (w === main && list.length > 1 || w.locked) continue;
            const a = area(w);
            if (how === 'left') w.x += alone.x - a.x;
            if (how === 'center') w.x = Math.round(w.x - a.x + alone.x + (alone.w - a.w) / 2);
            if (how === 'right') w.x += alone.x + alone.w - a.w - a.x;
            if (how === 'top') w.y += alone.y - a.y;
            if (how === 'middle') w.y = Math.round(w.y - a.y + alone.y + (alone.h - a.h) / 2);
            if (how === 'bottom') w.y += alone.y + alone.h - a.h - a.y;
            if (how === 'width' && list.length > 1) resize(w, main.w, w.h);
            if (how === 'height' && list.length > 1) resize(w, w.w, main.h);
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
        // A second save at the same time would take the first one for somebody else's.
        if (el('save').disabled) return;
        const state = text(), sent = JSON.parse(state).pages;
        el('save').disabled = true;
        try {
            const { stored, message } = await ctx.save(sent, JSON.parse(saved).pages);
            if (stored === sent) saved = state; else adopt(stored, sent);
            refresh(); note(message);
        }
        catch (err) { note(err.message) }
        finally { el('save').disabled = false }
    }
    // Takes in what others have saved, and keeps what changed here in the meantime.
    function adopt(stored, sent) {
        const here = doc.pages[doc.at].id;
        doc.pages = normalize({ pages: window.Join.pages(sent, JSON.parse(text()).pages, stored).list });
        // Undoing would bring back their old pages.
        past = []; future = []; now = text(); saved = pack(normalize({ pages: stored }));
        ctx.turn(Math.max(0, doc.pages.findIndex(p => p.id === here))); chosen = chosen.filter(k => doc.items.some(w => w.key === k));
    }
    const everything = () => doc.pages.flatMap(p => p.items);
    const usedInPage = id => doc.pages.filter(p => p.page.image === id).length + everything().reduce((n, w) => n + (w.design?.image === id) + (w.design?.back_image === id), 0);
    const usedAnywhere = id => usedInPage(id) + ctx.styles().reduce((n, s) => n + [s.look, s.hover, s.press, ...s.conditions.map(c => c.look)].filter(l => l && (l.image === id || l.back_image === id)).length, 0);
    // The graphics that belong together with one of these.
    const mates = keys => { const groups = new Set(doc.items.filter(w => w.group && keys.includes(w.key)).map(w => w.group)); return doc.items.filter(w => keys.includes(w.key) || groups.has(w.group)).map(w => w.key) };
    function group(join) {
        if (join && chosen.length < 2) return note('先選取兩個以上的圖元');
        const used = new Set(doc.items.map(w => w.group)); let n = 1; while (used.has('group' + n)) n++;
        for (const w of picked()) if (join) w.group = 'group' + n; else delete w.group;
        commit();
    }
    const COMMANDS = {
        group: () => group(true), ungroup: () => group(false), undo, redo, copy, paste, remove, link, front: () => stack(true), back: () => stack(false),
        styles: () => ctx.openStyles(id => everything().filter(w => w.style === id).length, refresh, usedInPage)
    };
    for (const b of el('designBar').querySelectorAll('[data-do]')) b.onclick = () => COMMANDS[b.dataset.do]();
    for (const b of el('designBar').querySelectorAll('[data-align]')) b.onclick = () => align(b.dataset.align);
    el('save').onclick = save;
    el('snap').onchange = () => ctx.paint();

    /* Pages */
    function open(at) { chosen = []; arm(''); ctx.turn(at); refresh() }
    const newId = () => { const used = new Set(doc.pages.map(p => p.id)); let n = 1; while (used.has('p' + n)) n++; return 'p' + n };
    const newTitle = base => { const used = new Set(doc.pages.map(p => p.page.title)); let n = 1; while (used.has(base + ' ' + n)) n++; return base + ' ' + n };
    function insert(sheet) {
        if (doc.pages.length >= 50) return note('最多 50 頁');
        doc.pages.splice(doc.at + 1, 0, sheet); ctx.turn(doc.at + 1); chosen = []; arm(''); commit();
    }
    const PAGES = {
        add: () => insert({ id: newId(), page: { title: newTitle('頁面'), width: doc.page.width, height: doc.page.height, fit: doc.page.fit, ...(doc.page.background ? { background: doc.page.background } : {}) }, items: [] }),
        copy: () => insert({ id: newId(), page: { ...doc.page, title: newTitle(doc.page.title.slice(0, 50) + ' 複本') }, items: structuredClone(doc.items) }),
        remove: () => {
            if (doc.pages.length < 2) return note('至少要保留一頁');
            const { id, page, items } = doc.pages[doc.at], opens = a => a.command === 'page' && a.target === id, links = everything().filter(w => w.actions?.some(opens) && !items.includes(w)).length;
            if ((items.length || links) && !confirm('刪除頁面「' + page.title + '」及其 ' + items.length + ' 個圖元？' + (links ? '另有 ' + links + ' 個圖元會連到這一頁，連結會一併取消。' : ''))) return;
            doc.pages.splice(doc.at, 1); for (const w of everything()) if (w.actions) w.actions = w.actions.filter(a => !opens(a));
            ctx.turn(Math.min(doc.at, doc.pages.length - 1)); chosen = []; commit();
        },
        left: () => shift(-1), right: () => shift(1)
    };
    function shift(by) { const to = doc.at + by; if (to < 0 || to >= doc.pages.length) return; const [p] = doc.pages.splice(doc.at, 1); doc.pages.splice(to, 0, p); ctx.turn(to); commit() }
    for (const b of el('sheets').querySelectorAll('[data-page]')) b.onclick = () => PAGES[b.dataset.page]();
    function renderSheets() {
        el('sheetTabs').replaceChildren(...doc.pages.map((p, i) => { const b = make('button', { type: 'button', textContent: (i ? '' : '⌂ ') + p.page.title, title: i ? '按兩下修改名稱' : '首頁，登入後先顯示。按兩下修改名稱', onclick: () => { if (i !== doc.at || chosen.length) open(i) }, ondblclick: () => { open(i); tab = 'props'; renderProps(); grid.querySelector('input')?.select() } }); b.setAttribute('aria-pressed', i === doc.at); return b }));
        const q = name => el('sheets').querySelector('[data-page=' + name + ']');
        q('remove').disabled = doc.pages.length < 2; q('left').disabled = !doc.at; q('right').disabled = doc.at === doc.pages.length - 1;
    }

    /* Canvas */
    function place(e) { return new DOMPoint(e.clientX, e.clientY).matrixTransform(board.getScreenCTM().inverse()) }
    function overlay() {
        const unit = doc.page.width / board.getBoundingClientRect().width || 1;
        const all = svg('g', { id: 'adorners' });
        if (el('snap').checked) {
            const dots = svg('pattern', { id: 'dots', width: GRID * 2, height: GRID * 2, patternUnits: 'userSpaceOnUse' });
            dots.append(svg('circle', { cx: 0, cy: 0, r: 1.5, fill: 'var(--pipe)' }));
            const layer = [dots, svg('rect', { width: doc.page.width, height: doc.page.height, fill: 'url(#dots)', 'pointer-events': 'none' })], floor = board.querySelector('#pageImage');
            floor ? floor.after(...layer) : board.prepend(...layer);
        }
        all.append(svg('rect', { width: doc.page.width, height: doc.page.height, fill: 'none', stroke: 'var(--line)', 'stroke-width': unit, 'pointer-events': 'none' }));
        for (const w of picked()) {
            // The handles turn with their graphic.
            const c = centre(w), top = svg('g', w.angle ? { transform: 'rotate(' + w.angle + ' ' + c.x + ' ' + c.y + ')' } : {}); all.append(top);
            const main = w.key === chosen.at(-1);
            top.append(svg('rect', { x: w.x, y: w.y, width: w.w, height: w.h, fill: 'none', stroke: 'var(--accent)', 'stroke-width': (main ? 2 : 1) * unit, 'stroke-dasharray': w.locked ? 4 * unit : 'none', 'pointer-events': 'none' }));
            if (!w.locked && main) {
                // Below the graphic if there is no room above it.
                const up = area(w).y > 34 * unit || w.angle, y = up ? w.y - 26 * unit : w.y + w.h + 26 * unit;
                top.append(svg('line', { x1: c.x, x2: c.x, y1: up ? w.y : w.y + w.h, y2: y, stroke: 'var(--accent)', 'stroke-width': unit, 'pointer-events': 'none' }),
                    svg('circle', { cx: c.x, cy: y, r: 5.5 * unit, fill: 'var(--accent)', stroke: 'var(--panel)', 'stroke-width': 1.5 * unit, 'data-turn': up ? 90 : -90, style: 'cursor:grab' }));
            }
            if (w.type === 'pipe') {
                if (w.locked || !main) continue;
                const dot = (p, r, data, fill) => top.append(svg('circle', { cx: w.x + p[0], cy: w.y + p[1], r: r * unit, fill, stroke: 'var(--accent)', 'stroke-width': 1.5 * unit, ...data, style: 'cursor:move' }));
                const points = w.pipe.points;
                if (w.pipe.shape !== 'straight' && points.length < 100) points.slice(1).forEach((p, i) => dot(w.pipe.shape === 'ortho' ? w.pipe.vertical ? [points[i][0], p[1]] : [p[0], points[i][1]] : [(p[0] + points[i][0]) / 2, (p[1] + points[i][1]) / 2], 3.5, { 'data-middle': i + 1 }, 'var(--accent)'));
                points.forEach((p, i) => dot(p, 5.5, { 'data-vertex': i }, 'var(--panel)'));
                continue;
            }
            if (!w.locked && main) SIZES.forEach(([fx, fy], i) => top.append(svg('rect', {
                x: w.x + w.w * fx - 4.5 * unit, y: w.y + w.h * fy - 4.5 * unit, width: 9 * unit, height: 9 * unit, rx: 2 * unit,
                fill: 'var(--panel)', stroke: 'var(--accent)', 'stroke-width': 1.5 * unit, 'data-handle': i, style: 'cursor:' + CURSORS[i] + '-resize'
            })));
        }
        if (act?.kind === 'route') all.append(svg('path', { d: route({ shape: act.shape, points: [...act.points, act.cursor] }), fill: 'none', stroke: 'var(--accent)', 'stroke-width': 3 * unit, 'stroke-linejoin': 'round', 'pointer-events': 'none' }));
        if (act?.box) all.append(svg('rect', { ...act.box, fill: 'var(--tint)', stroke: 'var(--accent)', 'stroke-width': unit }));
        board.append(all);
    }
    function arm(type) {
        if (act?.kind === 'route') { act = null; ctx.paint() }
        tool = type;
        for (const b of el('tools').querySelectorAll('button')) b.setAttribute('aria-pressed', b.dataset.tool === type);
        board.style.cursor = type ? 'crosshair' : '';
    }
    // Clicks place the points of a line; a double click, Enter or the right button ends it.
    const step = (p, from, straight) => {
        const q = [clamp(snap(p.x), 0, doc.page.width), clamp(snap(p.y), 0, doc.page.height)];
        if (straight && from) Math.abs(q[0] - from[0]) >= Math.abs(q[1] - from[1]) ? q[1] = from[1] : q[0] = from[0];
        return q;
    };
    function finishRoute() {
        const points = act.points.filter((p, i, all) => !i || p[0] !== all[i - 1][0] || p[1] !== all[i - 1][1]), shape = act.shape;
        act = null; arm('');
        if (points.length < 2) return refresh();
        if (doc.items.length >= 200) return note('最多 200 個圖元');
        const item = create('pipe', freeKey('pipe', new Set(doc.items.map(i => i.key))));
        item.pipe = { shape, points }; settle(item);
        doc.items.push(item); chosen = [item.key]; commit();
    }
    board.addEventListener('dblclick', () => {
        if (!on) return;
        if (act?.kind === 'route') finishRoute();
    });
    // Each press redraws the handles, so a double press is told by its place and time.
    let pressed = {};
    board.addEventListener('contextmenu', e => { if (on) { e.preventDefault(); if (act?.kind === 'route') finishRoute() } });
    board.addEventListener('pointerdown', e => {
        if (!on || e.button) return;
        document.activeElement?.blur();
        const at = place(e), handle = e.target.dataset?.handle, g = e.target.closest('[data-key]');
        e.preventDefault(); board.setPointerCapture(e.pointerId);
        const vertex = e.target.dataset?.vertex, middle = e.target.dataset?.middle;
        if (tool.startsWith('pipe:')) {
            if (act?.kind !== 'route') { const p = step(at); act = { kind: 'route', shape: tool.slice(5), points: [p], cursor: p } }
            else { act.points.push(step(at, act.points.at(-1), e.shiftKey)); if (act.shape === 'straight') return finishRoute() }
            return ctx.paint();
        }
        if (e.target.dataset?.turn) { const w = doc.items.find(w => w.key === chosen.at(-1)); act = { kind: 'turn', at, w, c: centre(w), add: Number(e.target.dataset.turn) } }
        else if (vertex !== undefined || middle !== undefined) {
            const w = doc.items.find(w => w.key === chosen.at(-1)), points = w.pipe.points.map(p => [p[0] + w.x, p[1] + w.y]);
            const i = Number(vertex ?? middle), again = vertex !== undefined && pressed.key === w.key && pressed.i === i && e.timeStamp - pressed.at < 400;
            pressed = vertex === undefined ? {} : { key: w.key, i, at: e.timeStamp };
            if (again && points.length > 2) { pressed = {}; w.pipe = { ...w.pipe, points: w.pipe.points.filter((_, n) => n !== i) }; settle(w); return commit() }
            act = { kind: 'vertex', at, w, i, points, c: centre(w), extra: vertex === undefined };
        } else if (tool) act = { kind: 'draw', at };
        else if (handle !== undefined) { const w = doc.items.find(w => w.key === chosen.at(-1)); act = { kind: 'size', at, w, from: { ...w }, c: centre(w), side: SIZES[handle] } }
        else if (g) {
            // Alt picks a single graphic out of its group.
            const key = g.dataset.key, many = e.ctrlKey || e.metaKey || e.shiftKey, set = e.altKey ? [key] : mates([key]), rest = chosen.filter(k => !set.includes(k));
            if (many) chosen = chosen.includes(key) ? rest : [...rest, ...set.filter(k => k !== key), key];
            else chosen = chosen.includes(key) && !e.altKey ? [...chosen.filter(k => k !== key), key] : [...set.filter(k => k !== key), key];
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
        if (act.kind === 'route') { act.cursor = step(p, act.points.at(-1), e.shiftKey); return ctx.paint() }
        let dx = p.x - act.at.x, dy = p.y - act.at.y;
        if (act.kind === 'turn') {
            const raw = Math.atan2(p.y - act.c.y, p.x - act.c.x) * 180 / Math.PI + act.add, unit = e.shiftKey ? 15 : 1, angle = ((Math.round(raw / unit) * unit) % 360 + 360) % 360;
            if (angle) act.w.angle = angle; else delete act.w.angle;
        }
        if (act.kind === 'vertex') {
            if (act.extra) { act.points.splice(act.i, 0, [0, 0]); act.extra = false }
            const near = act.points[act.i - 1] || act.points[act.i + 1];
            act.points[act.i] = step(turned(p, act.c, -(act.w.angle || 0)), near, e.shiftKey);
            Object.assign(act.w, { x: 0, y: 0, pipe: { ...act.w.pipe, points: act.points } }); settle(act.w); reseat(act.w, act.c, act.w.angle);
        }
        if (act.kind === 'move' && act.box0) {
            // Move the whole selection by the snapped offset of the graphic under the pointer.
            const mx = clamp(snap(act.start.x + dx) - act.start.x, -act.box0.x, Math.max(-act.box0.x, doc.page.width - act.box0.r));
            const my = clamp(snap(act.start.y + dy) - act.start.y, -act.box0.y, Math.max(-act.box0.y, doc.page.height - act.box0.b));
            for (const [w, x, y] of act.list) { w.x = x + mx; w.y = y + my }
        } else if (act.kind === 'size') {
            const { w, from, side: [sx, sy] } = act, free = w.angle ? 1e5 : 0;
            if (w.angle) { const d = turned({ x: dx, y: dy }, { x: 0, y: 0 }, -w.angle); dx = d.x; dy = d.y }
            let l = from.x, t = from.y, r = from.x + from.w, b = from.y + from.h;
            if (sx === 0) l = clamp(snap(l + dx), -free, r - 20); if (sx === 1) r = clamp(snap(r + dx), l + 20, doc.page.width + free);
            if (sy === 0) t = clamp(snap(t + dy), -free, b - 20); if (sy === 1) b = clamp(snap(b + dy), t + 20, doc.page.height + free);
            Object.assign(w, { x: l, y: t, w: r - l, h: b - t }); reseat(w, act.c, w.angle);
        } else if (act.kind === 'pick' || act.kind === 'draw') {
            const box = act.box = { x: Math.min(p.x, act.at.x), y: Math.min(p.y, act.at.y), width: Math.abs(dx), height: Math.abs(dy) };
            if (act.kind === 'pick') {
                const hit = doc.items.filter(w => { const a = area(w); return a.x < box.x + box.width && a.x + a.w > box.x && a.y < box.y + box.height && a.y + a.h > box.y });
                chosen = [...new Set([...act.before, ...mates(hit.map(w => w.key))])];
            }
        }
        ctx.paint(); liveFields();
    });
    board.addEventListener('pointerup', e => {
        if (!on || !act) return;
        if (act.kind === 'route') {
            // Dragging draws the first section at once.
            const from = act.points[0], p = step(place(e), from, e.shiftKey);
            if (act.points.length === 1 && Math.hypot(p[0] - from[0], p[1] - from[1]) > 15) { act.points.push(p); if (act.shape === 'straight') finishRoute(); else ctx.paint() }
            return;
        }
        const { kind, at, box } = act; act = null;
        if (kind === 'draw') { const type = tool; arm(''); add(type, box?.x ?? at.x, box?.y ?? at.y, '', snap(box?.width || 0), snap(box?.height || 0)) }
        else commit();
    });
    board.addEventListener('pointercancel', () => { if (act) { act = null; load(now) } });
    const surface = el('surface');
    // 0 fits the page into the window; otherwise a page unit takes so many pixels.
    function zoom(to, e) {
        const before = e && place(e);
        el('zoom').value = to; if (el('zoom').selectedIndex < 0) el('zoom').value = 0;
        size();
        if (before && to) { const m = board.getScreenCTM(); surface.scrollLeft += before.x * m.a + m.e - e.clientX; surface.scrollTop += before.y * m.d + m.f - e.clientY }
        ctx.paint();
    }
    function size() {
        const by = on ? Number(el('zoom').value) : 0;
        surface.classList.toggle('zoomed', by > 0);
        board.style.width = by ? doc.page.width * by + 'px' : ''; board.style.height = by ? doc.page.height * by + 'px' : '';
    }
    el('zoom').onchange = () => zoom(el('zoom').value);
    surface.addEventListener('wheel', e => {
        if (!on || !e.ctrlKey && !e.metaKey) return;
        e.preventDefault();
        const steps = [...el('zoom').options].map(o => Number(o.value)).slice(1), now = Number(el('zoom').value) || board.getScreenCTM().a;
        const next = e.deltaY < 0 ? steps.find(s => s > now + .01) : steps.findLast(s => s < now - .01);
        if (next) zoom(next, e);
    }, { passive: false });
    surface.ondragover = e => { if (on) e.preventDefault() };
    surface.ondrop = e => {
        if (!on) return;
        e.preventDefault();
        const type = e.dataTransfer.getData('text/tool'), point = e.dataTransfer.getData('text/point'), p = place(e);
        if (type in TYPES) return add(type, p.x, p.y);
        const set = e.dataTransfer.getData('text/group');
        if (!point && !set) return;
        const g = document.elementFromPoint(e.clientX, e.clientY)?.closest('[data-key]');
        const w = g && doc.items.find(w => w.key === g.dataset.key);
        if (set) return dropGroup(w, set, p.x, p.y);
        if (w && linkPoint(w, point)) { chosen = [w.key]; commit() } else add('label', p.x, p.y, point);
    };

    /* Toolbox */
    const pipes = Object.entries(SHAPES).map(([k, name]) => ['pipe:' + k, { name, group: '線段／管線' }]);
    const tools = [['label', TYPES.label], ...pipes, ...Object.entries(TYPES).filter(([k]) => !['label', 'pipe'].includes(k))];
    for (const group of new Set(tools.map(([, t]) => t.group))) {
        el('tools').append(make('h3', { textContent: group }), ...tools.filter(([, t]) => t.group === group).map(([type, t]) => {
            const pipe = type.startsWith('pipe:');
            const b = make('button', { type: 'button', textContent: t.name, draggable: !pipe, title: pipe ? '在畫布上依序點出端點與轉折點，按兩下、Enter 或右鍵結束；按住 Shift 保持水平或垂直' : '點選後在畫布上按一下或拖曳出大小；也可直接拖到畫布，或按兩下加入' });
            b.dataset.tool = type; b.setAttribute('aria-pressed', false);
            b.onclick = () => arm(tool === type ? '' : type);
            if (!pipe) b.ondblclick = () => { arm(''); const n = doc.items.length % 12; add(type, 40 + n * 30, 40 + n * 30) };
            b.ondragstart = e => { arm(''); e.dataTransfer.setData('text/tool', type) };
            return b;
        }));
    }
    function renderPoints() {
        const filter = el('pointFilter').value.toLowerCase();
        const sets = ctx.groups().filter(g => g.name.toLowerCase().includes(filter)).map(g => {
            const b = make('button', { type: 'button', textContent: '▣ ' + g.name + '（' + g.points.length + '）', draggable: true, title: '拖到趨勢圖上顯示整個群組，或拖到空白處建立趨勢圖' });
            b.ondragstart = e => e.dataTransfer.setData('text/group', g.id);
            b.ondblclick = () => dropGroup(picked()[0], g.id, 40, 40);
            return b;
        });
        el('pointList').replaceChildren(...sets, ...ctx.points().filter(([id, name]) => (id + name).toLowerCase().includes(filter)).map(([id, name]) => {
            const b = make('button', { type: 'button', textContent: name, draggable: true, title: '拖到畫布建立文字，或拖到圖元上連結' });
            b.title = name + '\n拖到畫布顯示數值，或拖到圖元上連結'; b.ondragstart = e => e.dataTransfer.setData('text/point', id);
            b.ondblclick = () => { if (picked().filter(w => linkPoint(w, id)).length) commit(); else add('label', 40, 40, id) };
            return b;
        }));
        if (!el('pointList').childElementCount) el('pointList').append(make('small', { textContent: el('pointFilter').value ? '沒有符合的資料點' : '還沒有資料點。到「設備管理」新增後就會出現' }));
    }
    el('pointFilter').oninput = renderPoints;
    el('groups').onclick = () => ctx.openGroups(() => { renderPoints(); refresh() });

    /* Property window */
    const num = (group, key, label, desc, min, max, whole = true) => ({ group, key, label, desc, kind: 'number', min, max, whole });
    const FITS = [['contain', '完整顯示'], ['cover', '填滿並裁切'], ['fill', '拉伸'], ['tile', '並排'], ['none', '原始大小']];
    function describe(list) {
        if (!list.length) return [
            { group: '外觀', key: 'title', label: '頁面名稱', desc: '顯示在頁面切換列與瀏覽器標題。', kind: 'text', max: 60, need: true },
            { group: '外觀', key: 'background', label: '背景色', desc: '頁面底色。主題色會配合深色與淺色主題，自訂色則固定不變。', kind: 'paint', none: '預設', clear: true },
            { group: '外觀', key: 'image', label: '背景圖片', desc: '鋪在所有圖元下方，例如廠區平面圖。', kind: 'image', clear: true },
            { group: '外觀', key: 'image_fit', label: '圖片縮放', desc: '背景圖片如何放進頁面。', kind: 'select', options: FITS, fallback: 'contain' },
            num('版面配置', 'width', '寬度', '頁面的設計寬度。執行時會自動縮放到整個畫面。', 320, 7680), num('版面配置', 'height', '高度', '頁面的設計高度。', 240, 4320),
            { group: '版面配置', key: 'fit', label: '縮放方式', desc: '等比例會保留圖形比例；填滿會拉伸到整個畫面。', kind: 'select', options: [['meet', '等比例'], ['fill', '填滿']] }
        ];
        const types = new Set(list.map(w => w.type)), all = (...t) => [...types].every(x => t.includes(x)), none = (...t) => ![...types].some(x => t.includes(x));
        const points = [['', '（無）'], ...ctx.points()];
        for (const id of list.flatMap(pointsOf)) if (!points.some(p => p[0] === id)) points.push([id, id + '（不存在）']);
        const rows = [];
        if (list.length === 1) rows.push({ group: '設計', key: 'key', label: '識別名稱', desc: '(Name)　圖元在這一頁的代號，只能使用英數字、底線、連字號與點，不可重複。', kind: 'key' });
        rows.push({ group: '設計', key: 'locked', label: '鎖定', desc: '鎖定後不能以滑鼠移動或縮放。', kind: 'bool' });
        if (list.length === 1) rows.push({ group: '設計', label: '類型', desc: '圖元類型。', kind: 'read', text: TYPES[list[0].type].name });
        const own = (group, rest, at = 'design') => rows.push(...rest.map(([key, label, desc, kind, extra]) => ({ group, key, label, desc, kind, at, clear: true, ...extra })));
        const size = (min, max, usual, extra) => ({ min, max, whole: true, hint: usual, ...extra }), percent = size(0, 100, '100');
        if (all('label', 'pipe')) {
            if (list.length > 1) rows.push({ group: '資料', key: 'id', label: '資料點 1', desc: '第一個連結的 PLC 點位。要設定更多點位，請只選取一個圖元。', kind: 'select', options: points });
            else {
                const w = list[0], bound = pointsOf(w);
                for (let i = 0; i < Math.min(20, bound.length + 1); i++) rows.push({
                    group: '資料', label: '資料點 ' + (i + 1), desc: (i ? '更多點位。' : '連結的 PLC 點位。') + '文字內容中以 {' + (i + 1) + '} 顯示它的值。也可把左側的資料點拖到圖元上。樣式條件與流動效果以第一個點位判斷，任何一點有警報都會顯示警報。', kind: 'select',
                    options: [['', bound[i] ? '（移除）' : '（新增）'], ...points.slice(1)], get: () => bound[i] || '',
                    set: id => { if (id && bound.some((b, n) => b === id && n !== i)) return note('這個點位已經綁定'); bind(w, id ? bound[i] ? bound.map((b, n) => n === i ? id : b) : [...bound, id] : bound.filter((_, n) => n !== i)) }
                });
            }
            if (list.length === 1) rows.push({ group: '資料', label: '目前值', desc: '目前讀到的值與品質。', kind: 'live' });
            if (all('label')) own('資料', [
                ['decimals', '小數位數', '數值固定顯示幾位小數，留空則自動。', 'number', size(0, 10, '自動')],
                ['on_text', '開啟時文字', '布林點位為 true 時顯示的文字。', 'text', { max: 100, hint: 'ON' }],
                ['off_text', '關閉時文字', '布林點位為 false 時顯示的文字。', 'text', { max: 100, hint: 'OFF' }]]);
            rows.push({ group: '樣式', key: 'style', label: '共用樣式', desc: '依條件改變顏色、圖片與文字。按上方「共用樣式」新增或修改。', kind: 'select', options: [['', '不使用'], ...ctx.styles().map(s => [s.id, s.name])], clear: true });
            if (all('pipe')) {
                own('線條', [
                    ['shape', '形狀', '直線只有兩個端點。其他形狀可拖曳中間的小圓點增加轉折點，在轉折點上按兩下可刪除。', 'select', { options: Object.entries(SHAPES), clear: false }],
                    ['width', '寬度', '線條或管線的粗細。', 'number', { min: 1, max: 300, hint: '6' }],
                    ['color', '顏色', '線條或管內的顏色。', 'paint', { none: '預設' }],
                    ['line', '線型', '線條的樣式。', 'select', { options: [['solid', '實線'], ['dashed', '虛線'], ['dotted', '點線'], ['double', '雙線']], fallback: 'solid' }],
                    ['cap', '端點', '兩端的形狀。', 'select', { options: [['round', '圓頭'], ['butt', '平頭'], ['square', '方頭']], fallback: 'round' }],
                    ['opacity', '不透明度 %', '0 為完全透明。', 'number', percent],
                    ['arrow_start', '起點箭頭', '在起點畫箭頭。', 'bool'], ['arrow_end', '終點箭頭', '在終點畫箭頭。', 'bool'],
                    ['vertical', '先垂直再水平', '直角線每一段先走垂直方向。', 'bool']], 'pipe');
                own('管線', [
                    ['wall', '管壁顏色', '設定後在兩側畫出管壁。', 'paint', { none: '無管壁' }], ['wall_width', '管壁寬度', '每一側管壁的粗細。', 'number', { min: 0, max: 100, hint: '自動' }],
                    ['flow', '流動效果', '以移動的線段表示流動。「點位開啟時」在連結的點位為 true 或大於 0 時才流動。', 'select', { options: [['', '無'], ['always', '持續'], ['on', '點位開啟時']] }],
                    ['flow_reverse', '反向流動', '由終點流向起點。', 'bool']], 'pipe');
            }
            for (const [on, label] of Object.entries(window.Actions.EVENTS)) rows.push({ group: '動作（滑鼠事件）', label, desc: '執行模式中' + label + '圖元時，執行圖控命令、自訂前端函式或後端程式。' + (on === 'click' ? '沒有設定時顯示點位資訊。' : ''), kind: 'action', on });
            if (all('label')) {
            rows.push({ group: '文字', key: 'name', label: '內容', desc: '顯示的文字，可換行。{} 或 {1} 會換成第一個資料點的值，{2} 為第二個，例如「溫度 {1} °C」。留空且沒有圖片時直接顯示數值。', kind: 'area', max: 1000 });
            own('文字', [
                ['font', '字型', '文字的字型。', 'select', { options: Object.entries(FONTS), fallback: 'sans' }],
                ['size', '字級', '文字大小。', 'number', size(6, 500, '20')],
                ['color', '顏色', '文字顏色。主題色會配合深色與淺色主題。', 'paint', { none: '預設' }],
                ['bold', '粗體', '以粗體顯示。', 'bool'], ['italic', '斜體', '以斜體顯示。', 'bool'], ['underline', '底線', '加上底線。', 'bool'], ['strike', '刪除線', '加上刪除線。', 'bool'],
                ['align', '水平對齊', '文字與圖片的水平位置。', 'select', { options: [['', '自動'], ['left', '靠左'], ['center', '置中'], ['right', '靠右']] }],
                ['valign', '垂直對齊', '文字與圖片的垂直位置。', 'select', { options: [['top', '靠上'], ['middle', '置中'], ['bottom', '靠下']], fallback: 'middle' }],
                ['line', '行高', '行與行的距離，為字級的倍數。', 'number', { min: .5, max: 5, hint: '1.3' }],
                ['spacing', '字距', '字與字之間的額外距離。', 'number', { min: -20, max: 100, hint: '0' }],
                ['nowrap', '不自動換行', '只在輸入的換行處換行。', 'bool']]);
            own('圖片', [
                ['image', '圖片', '從圖片庫選擇或上傳。', 'image'],
                ['place', '位置', '圖片相對於文字的位置。「填滿」會鋪在文字後面。', 'select', { options: [['left', '文字左側'], ['right', '文字右側'], ['top', '文字上方'], ['bottom', '文字下方'], ['fill', '填滿']], fallback: 'left' }],
                ['image_fit', '縮放方式', '圖片如何放進它的範圍。', 'select', { options: FITS.filter(([k]) => k !== 'tile'), fallback: 'contain' }],
                ['image_w', '圖片寬度', '留空時依可用空間調整。', 'number', size(1, 7680, '自動')], ['image_h', '圖片高度', '留空時依可用空間調整。', 'number', size(1, 7680, '自動')],
                ['gap', '與文字間距', '圖片和文字之間的距離。', 'number', size(0, 1000, '8')],
                ['image_opacity', '不透明度 %', '0 為完全透明。', 'number', percent],
                ['rotate', '圖片旋轉角度', '只旋轉圖片，順時針的度數。要旋轉整個圖元，請用「版面配置」的旋轉角度。', 'number', size(-360, 360, '0')],
                ['flip_x', '左右翻轉', '水平鏡射圖片。', 'bool'], ['flip_y', '上下翻轉', '垂直鏡射圖片。', 'bool']]);
            own('背景', [
                ['back', '背景色', '元件底色。', 'paint', { none: '透明' }], ['back_opacity', '不透明度 %', '背景色的不透明度。', 'number', percent],
                ['back2', '漸層結束色', '設定後，背景從背景色漸變到此顏色。', 'paint', { none: '無漸層' }], ['back_angle', '漸層角度', '180 為由上往下，90 為由左往右。', 'number', size(-360, 360, '180')],
                ['back_image', '背景圖片', '鋪滿整個元件，位於文字與圖片後面。', 'image'],
                ['back_fit', '背景圖片縮放', '背景圖片如何放進元件。', 'select', { options: FITS, fallback: 'cover' }],
                ['back_image_opacity', '圖片不透明度 %', '背景圖片的不透明度。', 'number', percent]]);
            own('邊框', [
                ['border', '邊框色', '設定顏色後顯示邊框。', 'paint', { none: '預設' }], ['border_width', '邊框寬度', '0 為沒有邊框。', 'number', size(0, 100, '自動')],
                ['border_style', '邊框樣式', '邊框線條的樣式。', 'select', { options: [['solid', '實線'], ['dashed', '虛線'], ['dotted', '點線'], ['double', '雙線']], fallback: 'solid' }],
                ['radius', '圓角', '四個角的圓角半徑。', 'number', size(0, 1000, '0')], ['padding', '內距', '內容與邊框的距離。', 'number', size(0, 1000, '6')],
                ['shadow', '陰影', '在元件下方加上陰影。', 'bool']]);
            }
        }
        if (all('trend', 'history', 'alarms', 'alarmlog', 'player')) own('外觀', [
            ['title', '標題', '留空時使用圖元類型的名稱。', 'text', { max: 60, hint: TYPES[list[0].type].name }],
            ['bare', '隱藏標題', '不顯示標題，留更多空間給內容。', 'bool'],
            ['size', '字級', '文字大小。', 'number', size(8, 60, '13')], ['back', '背景色', '圖元底色。', 'paint', { none: '預設' }]], 'panel');
        if (all('trend', 'history')) {
            own('時間', [['minutes', all('trend') ? '時間範圍（分）' : '預設範圍（分）', all('trend') ? '圖上顯示最近幾分鐘。' : '開啟畫面時的時間範圍，執行時可以切換。', 'number', { ...size(1, 527040, ''), clear: false }]], 'panel');
            own('數值軸', [['low', '最小值', '留空時依資料自動調整。', 'number', { min: -1e12, max: 1e12, hint: '自動' }], ['high', '最大值', '留空時依資料自動調整。', 'number', { min: -1e12, max: 1e12, hint: '自動' }]], 'panel');
            const groups = ctx.groups().map(g => [g.id, g.name]);
            for (const w of list) if (w.panel.group && !groups.some(([id]) => id === w.panel.group)) groups.push([w.panel.group, '（已刪除的群組）']);
            own('曲線', [['group', '點位群組', '顯示共用的點位群組，群組修改後會一起更新。選「自訂點位」則個別指定。', 'select', { options: [['', '自訂點位'], ...groups] }]], 'panel');
            if (list.length === 1 && !list[0].panel.group) {
                const w = list[0], pens = w.panel.pens, set = next => { w.panel = { ...w.panel, pens: next } };
                for (let i = 0; i < Math.min(8, pens.length + 1); i++) {
                    const pen = pens[i], known = points.slice(1);
                    if (pen && !known.some(([id]) => id === pen.id)) known.push([pen.id, pen.id + '（不存在）']);
                    rows.push({ group: '曲線', label: '曲線 ' + (i + 1), desc: '選擇要畫出的點位，也可把資料點拖到圖上。最多 8 條，共用同一個數值軸。', kind: 'select', options: [['', pen ? '（移除）' : '（新增）'], ...known],
                        get: () => pen?.id || '', set: id => { if (id && pens.some((p, n) => p.id === id && n !== i)) return note('這個點位已經在圖上'); set(id ? pen ? pens.map((p, n) => n === i ? { ...p, id } : p) : [...pens, { id }] : pens.filter((_, n) => n !== i)) } });
                    if (pen) rows.push({ group: '曲線', label: '顏色 ' + (i + 1), desc: '曲線的顏色，預設依順序使用容易分辨的顏色。', kind: 'paint', none: '自動', get: () => pen.color || '', set: color => set(pens.map((p, n) => n !== i ? p : color ? { ...p, color } : { id: p.id })) });
                }
            }
        }
        if (all('alarms', 'alarmlog')) own('資料', [
            ['plc', 'PLC', '只顯示一台 PLC 的警報。', 'select', { options: [['', '全部'], ...ctx.plcNames()] }],
            ['plain', '隱藏查詢列', '不顯示事件名稱、點位名稱與時間的查詢欄位。', 'bool'],
            ...(all('alarms') ? [['records', '包含事件紀錄', '也列出仍在進行中的「僅紀錄」事件。', 'bool']] : [])], 'panel');
        if (all('player')) own('影像', [['camera', '預設攝影機', '開啟畫面時選取的攝影機，執行時可以切換。', 'select', { options: [['', '第一台'], ...ctx.cameras(list.map(w => w.panel.camera))] }]], 'panel');
        if (all('video')) own('影像', [
            ['camera', '攝影機', '顯示哪一台攝影機的即時影像。', 'select', { options: [['', '（無）'], ...ctx.cameras(list.map(w => w.video.camera))], clear: false }],
            ['fit', '畫面縮放', '影像比例與圖元不同時如何顯示。', 'select', { options: [['contain', '完整顯示'], ['cover', '填滿並裁切'], ['fill', '拉伸']], fallback: 'contain' }],
            ['bare', '隱藏名稱', '連線正常時不顯示攝影機名稱，斷線時仍會顯示狀態。', 'bool'],
            ['radius', '圓角', '四個角的圓角半徑。', 'number', size(0, 1000, '8')]], 'video');
        rows.push(num('版面配置', 'x', 'X', '左邊界位置。', 0, 7680), num('版面配置', 'y', 'Y', '上邊界位置。', 0, 7680), num('版面配置', 'w', '寬度', '圖元寬度。', all('pipe') ? 0 : 10, 7680), num('版面配置', 'h', '高度', '圖元高度。', all('pipe') ? 0 : 10, 7680), { group: '版面配置', key: 'angle', label: '旋轉角度', desc: '整個圖元以中心順時針旋轉的度數。也可拖曳選取框外的圓點，按住 Shift 每次轉 15 度。', kind: 'number', min: -360, max: 360, hint: '0', clear: true });
        for (const r of rows) if (['x', 'y'].includes(r.key) && list.some(w => w.angle)) r.min = -7680;
        return rows;
    }
    const read = (target, row) => row.get ? row.get() : (row.at ? target[row.at] : target)?.[row.key] ?? row.fallback ?? '';
    function write(targets, row, value) {
        if (row.set) { row.set(value); return commit() }
        for (const t of targets) {
            if (row.key === 'key') { for (const w of doc.items) if (w.links) w.links = w.links.map(k => k === t.key ? value : k); t.key = value; chosen = [value] }
            else if (row.key === 'id') { const rest = t.points || []; if (!rest.includes(value)) bind(t, value ? [value, ...rest] : rest) }
            else if (row.key === 'w' || row.key === 'h') resize(t, row.key === 'w' ? value : t.w, row.key === 'h' ? value : t.h);
            else if (row.key === 'shape') { const all = t.pipe.points; t.pipe = { ...t.pipe, shape: value, points: value === 'straight' ? [all[0], all.at(-1)] : all }; settle(t) }
            else {
                // Only what differs from the default is stored.
                const holder = row.at ? t[row.at] = { ...t[row.at] } : t;
                if (row.clear && (value === '' || row.key === 'angle' && !value || value === false || value === row.fallback)) delete holder[row.key]; else holder[row.key] = value;
                if (row.at === 'design' && !Object.keys(holder).length) delete t.design;
            }
            if (t !== doc.page) keep(t);
        }
        if (targets[0] === doc.page) doc.items.forEach(keep);
        commit();
    }
    function field(row, targets) {
        if (row.kind === 'read') return make('span', { textContent: row.text });
        if (row.kind === 'live') return make('span', { id: 'liveValue' });
        if (row.kind === 'action') {
            const found = targets.map(t => t.actions?.find(a => a.on === row.on)), mixed = found.some(a => JSON.stringify(a) !== JSON.stringify(found[0])), b = make('button', { type: 'button', className: 'event', textContent: mixed ? '（多個值）' : window.Actions.describe(found[0], doc.pages) || '—' });
            b.onclick = () => ctx.editAction({ title: targets.length > 1 ? targets.length + ' 個圖元' : targets[0].key, on: row.on, action: mixed ? null : found[0], save: action => {
                for (const t of targets) { t.actions = [...(t.actions || []).filter(a => a.on !== row.on), ...(action ? [structuredClone(action)] : [])]; if (!t.actions.length) delete t.actions }
                commit();
            } });
            return b;
        }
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
        if (row.kind === 'paint') return Pickers.colour(mixed ? '' : value, mixed ? '（多個值）' : row.none, v => write(targets, row, v));
        if (row.kind === 'image') return Pickers.image(mixed ? '' : value, usedAnywhere, v => write(targets, row, v));
        if (row.kind === 'area') {
            e = make('textarea', { value, rows: 3, maxLength: row.max, placeholder: mixed ? '（多個值）' : '' });
            e.onchange = () => write(targets, row, e.value);
            e.onkeydown = ev => { if (ev.key === 'Escape') { e.value = value; e.blur() } if (ev.key === 'Enter' && ev.ctrlKey) e.blur() };
            return e;
        }
        e = make('input', { type: row.kind === 'number' ? 'number' : 'text', value, placeholder: mixed ? '（多個值）' : row.hint || '' });
        if (row.kind === 'number') { e.min = row.min; e.max = row.max; e.step = row.whole ? 1 : 'any' } else if (row.max) e.maxLength = row.max;
        e.onchange = () => {
            let v = e.value;
            if (row.kind === 'number') {
                if (v === '' && row.clear) return write(targets, row, '');
                v = e.valueAsNumber;
                if (!Number.isFinite(v) || v < row.min || v > row.max) { refresh(); return note(row.label + ' 必須介於 ' + row.min + ' 與 ' + row.max) }
                if (row.whole) v = Math.round(v);
            }
            if (row.kind === 'key' && v !== value && (!/^[A-Za-z0-9_.\-]{1,64}$/.test(v) || doc.items.some(w => w.key === v))) { refresh(); return note('(Name) 格式不正確或已被使用') }
            if (row.need && !v.trim()) { refresh(); return note(row.label + '不可空白') }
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
    const WHEN = { ge: '≥', le: '≤', eq: '=', ne: '≠', rise: '0 變 1', fall: '1 變 0', change: '改變', bad: '讀取失敗' };
    function renderEvents(list) {
        const id = list.length === 1 && ['label', 'pipe'].includes(list[0].type) ? list[0].id : '';
        if (!id) return grid.replaceChildren(make('p', { textContent: list.length > 1 ? '請只選取一個圖元' : list.length ? '此圖元沒有連結資料點' : '選取圖元以檢視點位事件' }));
        if (!window.editPointEvents) return grid.replaceChildren(make('p', { textContent: '以管理員帳號登入後才能設定事件' }));
        if (!plcs) { grid.replaceChildren(make('p', { textContent: '載入中…' })); return loadEvents() }
        const [plc, tag] = id.split('/'), item = plcs.find(p => p.id === plc)?.tags.find(t => t.id === tag);
        if (!item) return grid.replaceChildren(make('p', { textContent: '設定中找不到這個點位' }));
        const a = item.alarm || {}, open = () => window.editPointEvents(plc, tag);
        const line = (name, value) => { const b = make('button', { type: 'button', className: 'event', textContent: value || '—' }); b.onclick = open; return rowOf(name, b, name, value ? '按一下修改。' : '尚未設定，按一下新增。') };
        const limits = item.kind === 'bool' && !item.internal ? [['觸發值', a.discrete == null ? '' : '= ' + a.discrete]] : item.kind === 'string' || item.internal ? [] : [['HIHI', 'hihi', '≥'], ['HI', 'hi', '≥'], ['LO', 'lo', '≤'], ['LOLO', 'lolo', '≤']].map(([n, k, s]) => [n, a[k] == null ? '' : s + ' ' + a[k]]);
        const rules = (item.events || []).map(r => line(r.name, WHEN[r.when] + (r.value == null ? '' : ' ' + String(r.value).replace(/^\{(.+\/.+)\}$/, (all, other) => ctx.tag(other))) + (r.record ? '，僅紀錄' : '，警報'))).concat((item.templates || []).map(u => line('模板', u.name)));
        const more = make('button', { type: 'button', textContent: '編輯事件…', onclick: open });
        grid.replaceChildren(...(limits.length ? section('門檻警報', limits.map(([n, v]) => line(n, v))) : []), ...section('事件規則', rules.length ? rules : [make('p', { textContent: '尚未設定' })]), more, make('p', { textContent: '事件屬於點位，連結相同點位的圖元共用。重新啟動服務後生效。' }));
    }
    async function loadEvents() {
        try { plcs = await ctx.plcs() } catch (err) { grid.replaceChildren(make('p', { textContent: err.message })); return }
        if (on && tab === 'events') renderProps();
    }
    window.addEventListener('devices-closed', () => { plcs = null; if (on && tab === 'events') renderProps() });
    function liveValue() { const e = el('liveValue'), w = picked()[0]; if (e && w) e.textContent = e.title = pointsOf(w).map(ctx.current).join('、') || '未連結' }
    // While dragging, only the numbers change.
    function liveFields() { if (['move', 'size', 'vertex', 'turn'].includes(act?.kind)) { const w = act.w || act.main; note(w.key + '　X ' + w.x + '　Y ' + w.y + '　寬 ' + w.w + '　高 ' + w.h + (w.angle ? '　旋轉 ' + w.angle + '°' : '')) } }
    el('propObject').onchange = () => { const v = el('propObject').value; if (v !== '*') { chosen = v ? [v.slice(1)] : []; refresh() } };
    el('propGroup').onclick = () => { order = 'group'; renderProps() };
    el('propSort').onclick = () => { order = 'name'; renderProps() };
    el('propTab').onclick = () => { tab = 'props'; renderProps() };
    el('eventTab').onclick = () => { tab = 'events'; renderProps() };

    function refresh() {
        if (!on) return;
        size(); ctx.paint(); renderProps(); renderSheets();
        const n = chosen.length, changed = dirty();
        for (const b of el('designBar').querySelectorAll('[data-do]')) b.disabled = { undo: !past.length, redo: !future.length, paste: !clipboard, styles: false, link: n !== 2, group: n < 2, ungroup: !picked().some(w => w.group) }[b.dataset.do] ?? !n;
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
        const run = command ? { z: e.shiftKey ? redo : undo, y: redo, c: copy, v: paste, x: () => { copy(); remove() }, d: () => { copy(); paste() }, g: () => group(!e.shiftKey), a: () => { chosen = doc.items.map(w => w.key); refresh() } }[key]
            : key === 'enter' && act?.kind === 'route' ? finishRoute : key === 'delete' ? remove : key === 'escape' ? () => { arm(''); if (act) { act = null; load(now) } else { chosen = []; refresh() } }
                : step && chosen.length ? () => {
                    const size = e.shiftKey ? 1 : GRID;
                    for (const w of picked()) if (!w.locked) { w.x += step[0] * size; w.y += step[1] * size; keep(w) }
                    commit();
                } : null;
        if (run) { e.preventDefault(); run() }
    });
    return {
        get active() { return on }, dirty, overlay, tick: liveValue, points: renderPoints,
        get busy() { return !!act && act.kind !== 'route' },
        enter() { on = true; saved = now = text(); past = []; future = []; chosen = []; plcs = null; arm(''); renderPoints(); refresh() },
        // Leaves without saving: the page returns to its last saved state.
        leave() { if (!on) return; const state = saved; arm(''); act = null; load(state); on = false; size() }
    };
};
