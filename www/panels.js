// Trend charts and event lists that can be placed on the mimic.
window.createPanels = ctx => {
    'use strict';
    const { svg, value, level, quality, paint, TYPES } = window.Mimic;
    const made = new Map();
    const make = (tag, props = {}, ...children) => { const e = Object.assign(document.createElement(tag), props); e.append(...children); return e };
    const colourOf = (pen, i) => paint(pen.color) || 'var(--s' + (i + 1) + ')';
    const number = p => p?.quality === 'Good' && ['number', 'boolean'].includes(typeof p.value) ? Number(p.value) : null;
    const RANGES = [[15, '15 分鐘'], [60, '1 小時'], [480, '8 小時'], [1440, '24 小時'], [10080, '7 天'], [43200, '30 天']];
    const local = t => new Date(t - new Date(t).getTimezoneOffset() * 60000).toISOString().slice(0, 16);

    function frame(w, ...tools) {
        const root = make('div', { className: 'chart' });
        root.style.fontSize = (w.panel.size || 13) + 'px';
        if (!w.panel.bare || tools.length) root.append(make('header', {}, ...(w.panel.bare ? [] : [make('b', { textContent: w.panel.title || TYPES[w.type].name })]), ...tools));
        return root;
    }

    /* Charts. A series is a list of { from, to, min, max, last }; null marks a gap. */
    function chart(w, root) {
        const pens = w.panel.pens, font = w.panel.size || 13;
        const keys = make('div', { className: 'keys' }), plot = make('div', { className: 'plot' }), picture = svg('svg'), tip = make('div', { className: 'tip', hidden: true }), none = make('div', { className: 'none' });
        const now = pens.map((pen, i) => {
            const strong = make('strong'), line = make('i'); line.style.borderColor = colourOf(pen, i);
            const label = document.createTextNode(ctx.tag(pen.id)), key = make('span', { title: ctx.label(pen.id) }, line, label, strong);
            keys.append(key);
            return { strong, renew() { key.title = ctx.label(pen.id); label.data = ctx.tag(pen.id) } };
        });
        plot.append(picture, none, tip); root.append(keys, plot);
        let view, last;
        new ResizeObserver(() => { if (last) draw(...last) }).observe(plot);
        const day = span => span > 86_400_000 ? t => new Date(t).toLocaleString('zh-TW', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false }) : ctx.clock;
        function draw(series, from, to, message = '') {
            last = [series, from, to, message];
            const W = plot.clientWidth, H = plot.clientHeight;
            picture.replaceChildren();
            const found = series.flat().filter(Boolean);
            none.textContent = message || (!pens.length ? '按「選擇點位」或把點位、群組拖到這裡' : found.length ? '' : '此區間沒有有效資料');
            view = null; if (!found.length || W < 40 || H < 40) { tip.hidden = true; return }
            let low = w.panel.low ?? Math.min(...found.map(s => s.min)), high = w.panel.high ?? Math.max(...found.map(s => s.max));
            if (low >= high) { const mid = w.panel.low ?? w.panel.high ?? low; low = w.panel.low ?? mid - 1; high = w.panel.high ?? mid + 1; if (low >= high) high = low + 1 }
            // Lines lie on round numbers, and automatic limits widen to them.
            const rough = (high - low) / Math.max(2, Math.min(6, Math.floor(H / (font * 3)))), ten = 10 ** Math.floor(Math.log10(rough)), step = [1, 2, 5, 10].find(n => n * ten >= rough) * ten;
            if (w.panel.low == null) low = Math.floor(low / step) * step;
            if (w.panel.high == null) high = Math.ceil(high / step) * step;
            const marks = []; for (let v = Math.ceil(low / step - 1e-9); v * step <= high + step * 1e-6; v++) marks.push(Number((v * step).toPrecision(10)));
            const texts = marks.map(value);
            const left = Math.max(...texts.map(t => t.length)) * font * .6 + 8, bottom = H - font * 1.6, top = font * .5, right = W - 6;
            const x = t => left + (right - left) * (t - from) / (to - from), y = v => bottom - (bottom - top) * (Math.max(low, Math.min(high, v)) - low) / (high - low);
            const put = (name, attrs, text) => picture.append(svg(name, attrs, text)), label = { fill: 'var(--muted)', 'font-size': font * .9 };
            texts.forEach((t, i) => { const yy = y(marks[i]); put('line', { x1: left, x2: right, y1: yy, y2: yy, stroke: 'var(--line)' }); put('text', { ...label, x: left - 6, y: yy, 'text-anchor': 'end', 'dominant-baseline': 'central' }, t) });
            const show = day(to - from), steps = Math.max(1, Math.min(6, Math.floor((right - left) / (font * (to - from > 86_400_000 ? 9 : 7)))));
            for (let i = 0; i <= steps; i++) put('text', { ...label, x: left + (right - left) * i / steps, y: H - font * .2, 'text-anchor': i === 0 ? 'start' : i === steps ? 'end' : 'middle' }, show(from + (to - from) * i / steps));
            series.forEach((list, i) => {
                let d = '', open = false, before;
                for (const s of list) {
                    if (!s || s.to < from) { open = false; continue }
                    const a = x(Math.max(from, s.from)), b = x(s.to);
                    // A value holds until the next sample; the vertical part shows the range of a slice.
                    d += open ? 'H' + a.toFixed(1) : 'M' + a.toFixed(1) + ' ' + y(s.first ?? s.last).toFixed(1);
                    if (s.min !== s.max) d += 'V' + y(s.min).toFixed(1) + 'V' + y(s.max).toFixed(1);
                    d += 'V' + y(s.last).toFixed(1) + 'H' + b.toFixed(1); open = true; before = s;
                }
                if (d) put('path', { d, fill: 'none', stroke: colourOf(pens[i], i), 'stroke-width': 2, 'stroke-linejoin': 'round' });
            });
            view = { series, from, to, left, right, top, bottom, x, y, show };
        }
        plot.onpointermove = e => {
            if (!view) return;
            const box = plot.getBoundingClientRect(), px = (e.clientX - box.left) * plot.clientWidth / box.width;
            picture.querySelector('.cross')?.remove();
            if (px < view.left || px > view.right) { tip.hidden = true; return }
            const t = view.from + (view.to - view.from) * (px - view.left) / (view.right - view.left);
            const cross = svg('g', { class: 'cross', 'pointer-events': 'none' }); cross.append(svg('line', { x1: px, x2: px, y1: view.top, y2: view.bottom, stroke: 'var(--muted)' }));
            tip.replaceChildren(make('small', { textContent: ctx.stamp(t) }), ...pens.map((pen, i) => {
                const s = view.series[i].findLast(s => !s || s.from <= t), line = make('i'); line.style.borderColor = colourOf(pen, i);
                if (s) cross.append(svg('circle', { cx: px, cy: view.y(s.last), r: 4, fill: colourOf(pen, i), stroke: 'var(--card)', 'stroke-width': 2 }));
                return make('span', {}, line, make('strong', { textContent: !s ? '—' : s.min !== s.max ? value(s.min) + ' ~ ' + value(s.max) : value(s.last) }), ctx.tag(pen.id));
            }));
            picture.append(cross); tip.hidden = false;
            tip.style.left = Math.max(0, px + 12 + tip.offsetWidth > plot.clientWidth ? px - 12 - tip.offsetWidth : px + 12) + 'px';
        };
        plot.onpointerleave = () => { tip.hidden = true; picture.querySelector('.cross')?.remove() };
        return { draw, renew: () => now.forEach(key => key.renew()), keys: () => now.forEach(({ strong: e }, i) => { const p = ctx.point(pens[i].id); e.textContent = p ? p.quality === 'Good' ? value(p.value) : quality(p.quality) : '—' }) };
    }
    // Adds a gap where the saved samples are further apart than polling allows.
    function series({ hold_ms, slices }, slice) {
        const list = [];
        slices.forEach((s, i) => {
            if (s.last == null && s.min == null) return list.push(null);
            const next = slices[i + 1], limit = s.last_ms + hold_ms + slice, until = next && next.first_ms <= limit ? next.first_ms : Math.min(s.last_ms + hold_ms, next?.first_ms ?? Infinity);
            list.push({ from: s.first_ms, to: until, min: s.min, max: s.max, last: s.last ?? s.max });
            if (s.last == null || next && next.first_ms > limit) list.push(null);
        });
        return list;
    }
    const load = (pen, from, to, points) => { const [device, tag] = pen.id.split('/'); return ctx.request('trend?' + new URLSearchParams({ device, tag, from: Math.round(from), to: Math.round(to), points })).then(d => series(d, (to - from) / points)) };

    function live(w, keep, pick) {
        const root = frame(w, ...(w.panel.bare ? [] : [pick])), view = chart(w, root), span = w.panel.minutes * 60000;
        let data = w.panel.pens.map(() => []), ready = false, seen = w.panel.pens.map(() => 0);
        const start = Date.now();
        Promise.all(w.panel.pens.map(pen => load(pen, start - span, start, 400).catch(() => []))).then(old => {
            // Whatever arrived while loading follows the saved part.
            data = old.map((list, i) => [...list.filter(s => !s || s.from < (data[i][0]?.from ?? Infinity)), ...data[i]]); ready = true; update();
        });
        function update() {
            view.keys();
            const now = Date.now();
            w.panel.pens.forEach((pen, i) => {
                const p = ctx.point(pen.id), list = data[i], last = list.at(-1), v = ctx.online() ? number(p) : null;
                if (v === null) { if (last) { last.to = Math.min(last.to, now); list.push(null) } return }
                if (last && seen[i] && last.last === v) last.to = now;
                else { if (last) last.to = Math.min(last.to, p.utc_ms); list.push({ from: p.utc_ms, to: now, min: v, max: v, last: v }) }
                seen[i] = p.utc_ms;
                while (list.length > 1 && (list[1]?.from ?? (list[2]?.from || 0)) < now - span) list.shift();
            });
            if (ready) view.draw(data.map(l => l.map(s => s && { ...s, to: Math.min(s.to, now) })), now - span, now);
        }
        return { root, renew: view.renew, update };
    }

    function past(w, keep, pick) {
        const range = make('select', { title: '時間範圍' }), end = make('input', { type: 'datetime-local', title: '結束時間' });
        const list = RANGES.some(([m]) => m === w.panel.minutes) ? RANGES : [[w.panel.minutes, w.panel.minutes + ' 分鐘'], ...RANGES];
        range.append(...list.map(([m, t]) => new Option(t, m))); range.value = keep.range || w.panel.minutes; end.value = keep.end || '';
        // Until somebody picks a time, the chart follows the clock.
        let follow = !keep.end;
        const go = (text, title, act) => make('button', { type: 'button', textContent: text, title, onclick: () => { act(); refresh() } });
        const span = () => Number(range.value) * 60000, at = () => follow || !end.value ? Date.now() : new Date(end.value).getTime();
        const move = by => { const t = at() + by * span(); follow = t >= Date.now(); end.value = local(t) };
        const now = go('最新', '跟著目前時間更新', () => { follow = true });
        const root = frame(w, pick, range, make('label', {}, '到', end), go('◀', '往前一段', () => move(-1)), go('▶', '往後一段', () => move(1)), now);
        const view = chart(w, root); let turn = 0, drawn = 0, shown = null;
        async function refresh() {
            if (!end.value) follow = true;
            if (follow) end.value = local(Date.now());
            now.setAttribute('aria-pressed', follow); keep.range = range.value; keep.end = follow ? '' : end.value;
            const n = ++turn, to = at(), from = to - span(); drawn = Date.now(); root.style.opacity = shown ? .7 : 1;
            try { const data = await Promise.all(w.panel.pens.map(pen => load(pen, from, to, 500))); if (n === turn) { shown = [data.map(l => l.map(s => s && { ...s, to: Math.min(s.to, to, Date.now()) })), from, to]; view.draw(...shown) } }
            catch (err) { if (n === turn) { shown = null; view.draw([], from, to, err.message) } }
            finally { if (n === turn) root.style.opacity = 1 }
        }
        range.onchange = refresh; end.onchange = () => { follow = !end.value; refresh() };
        setTimeout(refresh);
        return { root, renew: view.renew, update: () => { view.keys(); if (follow && document.activeElement !== end && Date.now() - drawn > 30000) refresh() } };
    }

    // Lets the reader choose points and groups while running. This changes only what this screen shows.
    function choosable(build, w) {
        const shell = make('div', { className: 'chartShell' }), drawer = make('div', { className: 'chartPick', hidden: true }), keep = {};
        let custom = null, inner;
        const group = id => ctx.groups().find(g => g.id === id)?.points.map(id => ({ id })) || [];
        const pens = () => custom || (w.panel.group ? group(w.panel.group) : w.panel.pens);
        const use = next => { custom = next; restart() };
        const toggle = id => { const now = pens(); if (now.some(p => p.id === id)) use(now.filter(p => p.id !== id)); else if (now.length < 8) use([...now, { id }]) };
        function restart() {
            const pick = make('button', { type: 'button', textContent: '選擇點位', title: '選擇或拖曳要看的點位與群組', onclick: () => { drawer.hidden = !drawer.hidden; fill() } });
            inner = build({ ...w, panel: { ...w.panel, pens: pens() } }, keep, pick);
            shell.replaceChildren(drawer, inner.root); fill(); setTimeout(() => inner.update());
        }
        const search = make('input', { type: 'search', placeholder: '搜尋點位或群組', oninput: () => fill() }), list = make('div', { className: 'rows' });
        const back = make('button', { type: 'button', textContent: '還原預設', onclick: () => use(null) });
        drawer.append(search, list, back);
        function fill() {
            if (drawer.hidden) return;
            const q = search.value.toLowerCase(), now = pens(), has = t => t.toLowerCase().includes(q);
            const item = (text, kind, id, on, act) => { const b = make('button', { type: 'button', textContent: text, title: text, draggable: true, onclick: act }); b.setAttribute('aria-pressed', on); b.ondragstart = e => e.dataTransfer.setData('text/' + kind, id); return b };
            const groups = ctx.groups().filter(g => has(g.name)), points = ctx.points().filter(([id, name]) => has(name));
            list.replaceChildren(...(groups.length ? [make('p', { textContent: '群組（只看這一組）' })] : []), ...groups.map(g => item('▣ ' + g.name, 'group', g.id, g.points.join() === now.map(p => p.id).join(), () => use(group(g.id)))),
                make('p', { textContent: '點位（' + now.length + ' / 8）' }), ...points.map(([id, name]) => { const on = now.some(p => p.id === id), b = item(name, 'point', id, on, () => toggle(id)); b.disabled = !on && now.length >= 8; return b }));
            back.disabled = !custom;
        }
        // Points dropped on the chart are added, a group replaces what is shown.
        shell.ondragover = e => { if ([...e.dataTransfer.types].some(t => t === 'text/point' || t === 'text/group')) { e.preventDefault(); shell.classList.add('drop') } };
        shell.ondragleave = e => { if (!shell.contains(e.relatedTarget)) shell.classList.remove('drop') };
        shell.ondrop = e => {
            shell.classList.remove('drop');
            const id = e.dataTransfer.getData('text/point'), g = e.dataTransfer.getData('text/group');
            if (!id && !g) return;
            e.preventDefault(); e.stopPropagation();
            if (g) use(group(g)); else if (!pens().some(p => p.id === id) && pens().length < 8) use([...pens(), { id }]);
        };
        restart();
        function renew() { inner.renew(); fill() }
        return { root: shell, update: () => inner.update(), renew };
    }

    /* Event lists */
    const state = a => a.record ? a.cleared_ms === a.raised_ms ? '紀錄' : a.cleared_ms ? '紀錄 · 已結束' : '紀錄 · 進行中' : a.cleared_ms ? '已恢復' : '警報中';
    const nameOf = a => ctx.label(a.device + '/' + a.tag);
    function table(columns) {
        const body = make('tbody'), rows = make('div', { className: 'rows' }, make('table', {}, make('thead', {}, make('tr', {}, ...columns.map(c => make('th', { textContent: c })))), body));
        return { rows, body };
    }
    const action = (text, act, out, title = '') => make('button', { type: 'button', textContent: text, title, onclick: async e => { e.target.disabled = true; try { await act() } catch (err) { out(err.message) } finally { e.target.disabled = false } } });
    // Confirmation and, for events with a camera, the picture of that moment.
    function line(a, out, extra) {
        const tr = make('tr', { className: a.record ? '' : (a.cleared_ms ? '' : 'open') + (a.ack_ms ? '' : ' due') });
        for (const text of [ctx.stamp(a.raised_ms), nameOf(a), level(a.level), value(a.raised_value)]) tr.append(make('td', { textContent: text }));
        const sure = make('td', { textContent: a.record ? '—' : a.ack_ms ? '已確認 ' + ctx.clock(a.ack_ms) : ctx.mayAck() ? '' : '未確認', title: a.ack_ms ? ctx.stamp(a.ack_ms) : '' }), film = make('td');
        if (!a.record && !a.ack_ms && ctx.mayAck()) sure.append(action('確認', () => ctx.ack(a), out));
        if (a.camera_id) film.append(action('▶ 播放', () => window.playEvent(a, nameOf(a) + '　' + level(a.level)), out, '播放事件發生時的錄影'));
        tr.append(...extra, sure, film); return tr;
    }
    const field = (placeholder, change) => { let wait; return make('input', { type: 'search', placeholder, title: placeholder, oninput: () => { clearTimeout(wait); wait = setTimeout(change, 300) } }) };
    function open(w) {
        const count = make('span', { className: 'count' }), event = field('搜尋事件', () => render(true)), point = field('搜尋點位', () => render(true)); let list = [];
        const all = action('全部確認', async () => { const due = list.filter(a => !a.record && !a.ack_ms); if (confirm('確認目前列出的 ' + due.length + ' 筆警報？\n確認表示已經知道，還沒恢復的警報會繼續顯示。')) await ctx.ackAll(due) }, t => { count.textContent = t });
        const root = frame(w, ...(w.panel.plain ? [] : [event, point]), count, all), { rows, body } = table(['時間', '點位', '事件', '觸發值', '確認', '影像']), none = make('div', { className: 'none' });
        let sign = ''; root.append(rows);
        const has = (text, input) => text.toLowerCase().includes(input.value.trim().toLowerCase());
        function render(force) {
            const open = ctx.events().filter(a => !a.cleared_ms && (!a.record || w.panel.records) && (!w.panel.plc || a.device === w.panel.plc)), next = JSON.stringify([ctx.online(), ctx.mayAck(), open]);
            if (!force && next === sign) return; sign = next;
            list = open.filter(a => has(level(a.level), event) && has(nameOf(a), point));
            const due = open.filter(a => !a.record && !a.ack_ms).length; all.hidden = !ctx.online() || !ctx.mayAck() || list.filter(a => !a.record && !a.ack_ms).length < 2;
            count.textContent = ctx.online() ? due ? due + ' 筆未確認' : '' : open.length ? '連線中斷，以下為最後狀態' : '';
            body.replaceChildren(...list.map(a => line(a, t => { count.textContent = t }, [])));
            none.textContent = !ctx.online() && !open.length ? '連線中斷，無法得知目前的警報' : open.length ? '沒有符合條件的警報' : '目前沒有作用中的警報'; list.length ? none.remove() : rows.append(none);
        }
        return { root, update: () => render(), renew: () => render(true) };
    }
    const SPANS = [[60, '最近 1 小時'], [480, '最近 8 小時'], [1440, '最近 24 小時'], [10080, '最近 7 天'], [43200, '最近 30 天'], [0, '自訂時間']];
    const STATES = [['all', '警報與紀錄'], ['alarm', '全部警報'], ['open', '警報中'], ['unack', '未確認'], ['cleared', '已恢復'], ['record', '事件紀錄']];
    function log(w) {
        const range = make('select', { title: '事件時間' }, ...SPANS.map(([m, t]) => new Option(t, m))), kind = make('select', { title: '狀態' }, ...STATES.map(([k, t]) => new Option(t, k)));
        const from = make('input', { type: 'datetime-local', title: '起始時間', hidden: true }), to = make('input', { type: 'datetime-local', title: '結束時間', hidden: true });
        const event = field('搜尋事件', () => refresh()), point = field('搜尋點位', () => refresh());
        const note = make('span', { className: 'count' }), more = make('button', { type: 'button', textContent: '載入更多', hidden: true }); range.value = 1440; point.value = w.panel.find || '';
        const tools = w.panel.plain ? [] : [range, from, to, kind, point, event, make('button', { type: 'button', textContent: '重新查詢', onclick: () => refresh() })];
        const root = frame(w, ...tools, note), { rows, body } = table(['時間', '點位', '事件', '觸發值', '狀態', '確認', '影像']);
        root.append(rows); rows.append(more); let turn = 0, offset = 0, span = [], newest = '';
        async function refresh(add) {
            const n = ++turn, own = range.value === '0';
            if (!add) {
                span = own ? [new Date(from.value).getTime(), new Date(to.value).getTime() + 60000] : [Date.now() - range.value * 60000, Date.now() + 1]; offset = 0;
                if (!(span[0] < span[1])) { note.textContent = '結束時間必須晚於起始時間'; return }
            }
            try {
                const q = new URLSearchParams({ from: span[0], to: span[1], offset, state: kind.value, event: event.value, point: point.value }); if (w.panel.plc) q.set('device', w.panel.plc);
                const list = await ctx.request('alarm-log?' + q); if (n !== turn) return;
                const made = list.map(a => line(a, t => { note.textContent = t }, [make('td', { textContent: state(a) + (a.cleared_ms && a.cleared_ms !== a.raised_ms ? ' ' + ctx.clock(a.cleared_ms) : ''), title: a.cleared_ms ? ctx.stamp(a.cleared_ms) : '', className: a.record ? '' : a.cleared_ms ? 'ok' : 'warn' })]));
                add ? body.append(...made) : body.replaceChildren(...made); offset += list.length; more.hidden = list.length < 100;
                note.textContent = offset ? offset + (more.hidden ? ' 筆' : ' 筆以上') : '沒有符合條件的紀錄';
            } catch (err) { if (n === turn) note.textContent = err.message }
        }
        more.onclick = () => refresh(true); kind.onchange = from.onchange = to.onchange = () => refresh();
        range.onchange = () => { const own = range.value === '0'; from.hidden = to.hidden = !own; if (own && !from.value) { from.value = local(Date.now() - 86_400_000); to.value = local(Date.now()) } refresh() };
        setTimeout(refresh);
        // New events appear by themselves unless someone has scrolled down to read or looks at a fixed time.
        return { root, renew: refresh, update() { const next = JSON.stringify(ctx.events().slice(0, 50).map(a => [a.id, a.cleared_ms, a.ack_ms])); if (newest && next !== newest && rows.scrollTop < 5 && offset <= 100 && range.value !== '0') refresh(); newest = next } };
    }

    function player(w) {
        const head = make('header', {}, ...(w.panel.bare ? [] : [make('b', { textContent: w.panel.title || TYPES.player.name })])), root = make('div', { className: 'chart' }, head);
        root.style.fontSize = (w.panel.size || 13) + 'px';
        return { root, ...window.createRecordings(root, head, w.panel.camera) };
    }

    const BUILD = { player, trend: w => choosable(live, w), history: w => choosable(past, w), alarms: open, alarmlog: log };
    return {
        get(w) {
            const sign = JSON.stringify([w.type, w.panel, w.panel.group && ctx.groups().find(g => g.id === w.panel.group)]), old = made.get(w.key);
            if (old?.sign === sign) return old.root;
            const item = { ...BUILD[w.type](w), sign };
            old?.close?.(); made.set(w.key, item); setTimeout(() => item.update()); return item.root;
        },
        renew() { for (const p of made.values()) p.renew?.() },
        update() { for (const p of made.values()) if (p.root.isConnected) p.update() },
        drop: key => { made.get(key)?.close?.(); made.delete(key) }, clear: () => { for (const p of made.values()) p.close?.(); made.clear() }
    };
};
