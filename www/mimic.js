// Mimic graphics shared by the live view and the event replay.
window.Mimic = (() => {
    'use strict';
    const ink = 'var(--ink)', line = 'var(--line)', run = 'var(--run)', halt = 'var(--halt)', red = 'var(--alarm)', gray = 'var(--muted)', blue = 'var(--accent)';
    const svg = (name, attrs = {}, text) => {
        const el = document.createElementNS('http://www.w3.org/2000/svg', name);
        for (const [k, x] of Object.entries(attrs)) el.setAttribute(k, x);
        if (text !== undefined) el.textContent = text;
        return el;
    };
    const value = x => x == null ? '—' : typeof x === 'number' ? String(Number(x.toPrecision(7))) : String(x);
    // Theme colours offered by shared styles.
    const COLOURS = { blue: '藍', cyan: '青', green: '綠', yellow: '黃', orange: '橙', red: '紅', purple: '紫', gray: '灰' };
    const colour = name => name in COLOURS ? 'var(--c-' + name + ')' : null;
    function holds(c, p, alarmed) {
        const good = p?.quality === 'Good';
        if (c.when === 'alarm') return alarmed;
        if (c.when === 'bad') return !good;
        if (!good) return false;
        // A register can carry a switch, so 1 and true are the same.
        const a = typeof p.value === 'string' ? NaN : Number(p.value), b = typeof c.value === 'string' ? NaN : Number(c.value);
        const numeric = !Number.isNaN(a) && !Number.isNaN(b);
        if (c.when === 'ge') return numeric && a >= b;
        if (c.when === 'le') return numeric && a <= b;
        const same = numeric ? Math.abs(a - b) <= 1e-9 * Math.max(1, Math.abs(a), Math.abs(b)) : String(p.value) === String(c.value);
        return same === (c.when === 'eq');
    }
    // The first condition that holds goes on top of the basic look.
    function look(style, id, point, alarmed) {
        if (!style) return {};
        const c = style.conditions.find(c => holds(c, point(c.point || id), alarmed(c.point || id)));
        return { ...style.look, ...c?.look };
    }
    const TYPES = {
        label: { name: '文字', group: '基本', w: 220, h: 40 }, panel: { name: '面板', group: '基本', w: 320, h: 220 },
        meter: { name: '數值表', group: '數值' }, gauge: { name: '指針儀表', group: '數值' }, bar: { name: '橫條圖', group: '數值' },
        tank: { name: '液位槽', group: '設備' }, pump: { name: '幫浦', group: '設備' }, valve: { name: '閥門', group: '設備' }, lamp: { name: '指示燈', group: '設備' },
        video: { name: '影像', group: 'NVR', w: 480, h: 300 }
    };
    const CARD = { w: 205, h: 112 };
    function create(type, key) {
        const { w = CARD.w, h = CARD.h } = TYPES[type];
        return { key, type, id: '', name: type === 'label' ? '文字' : '', x: 0, y: 0, w, h, max: 100, ...(type === 'video' ? { split: 1, cameras: [] } : {}) };
    }
    const freeKey = (type, taken) => { let n = 1; while (taken.has(type + n)) n++; taken.add(type + n); return type + n };
    // Earlier versions stored a plain list on a 1200 x 600 page, linked by position.
    function normalize(saved) {
        const old = Array.isArray(saved), list = (old ? saved : saved?.widgets) || [], taken = new Set(list.map(w => w.key).filter(Boolean));
        const page = { title: '', width: old ? 1200 : 1280, height: old ? 600 : 720, fit: 'meet', ...(old ? {} : saved?.page) };
        const items = list.map(w => { const type = w.type in TYPES ? w.type : 'meter'; return { ...create(type, w.key || freeKey(type, taken)), ...structuredClone(w), type } });
        for (const w of items) if (w.links) w.links = w.links.map(k => typeof k === 'number' ? items[k]?.key : k).filter(Boolean);
        return { page, items };
    }
    function pipes(board, items) {
        board.querySelectorAll('path.pipe').forEach(el => el.remove());
        const find = new Map(items.map(w => [w.key, w]));
        items.forEach(a => {
            for (const j of a.links || []) {
                const b = find.get(j);
                if (!b || a === b) continue;
                const x = a.x + a.w / 2, y = a.y + a.h / 2, xx = b.x + b.w / 2, yy = b.y + b.h / 2;
                const d = Math.abs(x - xx) > Math.abs(y - yy) ?
                    'M' + x + ' ' + y + ' H' + (x + xx) / 2 + ' V' + yy + ' H' + xx :
                    'M' + x + ' ' + y + ' V' + (y + yy) / 2 + ' H' + xx + ' V' + yy;
                board.prepend(svg('path', { d, class: 'pipe', stroke: 'var(--pipe)', 'stroke-width': 5, 'stroke-linecap': 'round', fill: 'none', 'stroke-linejoin': 'round' }))
            }
        })
    }
    // CJK glyphs take about twice the width of Latin ones.
    function clip(text, units) {
        let out = '';
        for (const c of text) {
            units -= c.charCodeAt(0) > 0x2e7f ? 2 : 1;
            if (units < 0) return out + '…';
            out += c;
        }
        return out;
    }
    // Each graphic is a 205 x 112 card: text on the left, symbol in the right-hand 60 units.
    function symbol(g, w, p, good, alarm, track = [], look = {}) {
        const add = (name, attrs, text) => g.append(svg(name, attrs, text));
        const binary = good && typeof p.value === 'boolean', on = good && !!p.value;
        const own = colour(look.color), tint = !good ? halt : alarm ? red : own || blue, body = good && own || (on ? run : halt);
        const level = good ? Math.max(0, Math.min(1, Number(p.value) / w.max || 0)) : 0;
        const device = ['pump', 'valve', 'lamp'].includes(w.type);
        const shown = !good ? '—' : binary ? p.value ? 'ON' : 'OFF' : value(p.value).slice(0, 12);
        add('text', { x: 15, y: 67, fill: good ? colour(look.text) || ink : gray, 'font-size': shown.length > 9 ? 15 : shown.length > 6 ? 20 : 27, 'font-weight': 650 }, shown);
        const state = !p ? '未連結' : !good ? p.quality : alarm ? '警報中' : look.label ? look.label : ['valve', 'lamp'].includes(w.type) ? on ? '開啟' : '關閉' : device ? on ? '運轉' : '停止' : '正常';
        const mark = !good ? halt : alarm ? red : device ? body : own || run;
        if (w.type === 'bar') {
            add('circle', { cx: 186, cy: 20, r: 4, fill: mark });
            add('rect', { x: 15, y: 86, width: 175, height: 8, rx: 4, fill: line });
            if (level) add('rect', { x: 15, y: 86, width: Math.max(8, 175 * level), height: 8, rx: 4, fill: tint });
            return;
        }
        add('circle', { cx: 19, cy: 91, r: 4, fill: mark });
        add('text', { x: 29, y: 95, fill: good && !alarm ? gray : good ? red : gray, 'font-size': 12 }, state);
        const off = good ? {} : { 'stroke-dasharray': '4 4' };
        if (w.type === 'tank') {
            add('rect', { x: 146, y: 34, width: 42, height: 62, rx: 10, fill: 'none', stroke: good ? gray : halt, 'stroke-width': 2, ...off });
            if (level) add('rect', { x: 150, y: 92 - 54 * level, width: 34, height: 54 * level, rx: Math.min(7, 27 * level), fill: tint });
        } else if (w.type === 'gauge') {
            const arc = { d: 'M143.7 85.3A28 28 0 1 1 180.3 85.3', fill: 'none', 'stroke-width': 7, 'stroke-linecap': 'round', pathLength: 100 };
            add('path', { ...arc, stroke: line });
            if (level) add('path', { ...arc, stroke: tint, 'stroke-dasharray': 100 * level + ' 200' });
            add('text', { x: 162, y: 69, fill: gray, 'font-size': 12, 'text-anchor': 'middle' }, good ? Math.round(level * 100) + '%' : '—');
        } else if (w.type === 'pump') {
            add('circle', { cx: 162, cy: 65, r: 27, fill: body, opacity: .18 });
            add('circle', { cx: 162, cy: 65, r: 27, fill: 'none', stroke: body, 'stroke-width': 2.5, ...off });
            add('path', { d: 'M155 52.5V77.5L176 65Z', fill: body, stroke: body, 'stroke-width': 3, 'stroke-linejoin': 'round' });
        } else if (w.type === 'valve') {
            add('path', { d: 'M162 69V47M150 45h24', stroke: body, 'stroke-width': 4, 'stroke-linecap': 'round' });
            add('path', { d: 'M136 54V84L188 54V84Z', fill: body, 'fill-opacity': on ? 1 : .25, stroke: body, 'stroke-width': 3, 'stroke-linejoin': 'round', ...off });
        } else if (w.type === 'lamp') {
            add('circle', { cx: 162, cy: 65, r: 27, fill: body, opacity: on ? .22 : .12 });
            add('circle', { cx: 162, cy: 65, r: 15, fill: on ? body : 'none', stroke: body, 'stroke-width': 2.5, ...off });
        } else {
            const low = Math.min(...track), span = Math.max(...track) - low;
            if (track.length > 1) add('polyline', { points: track.map((v, i) => (132 + 58 * i / (track.length - 1)).toFixed(1) + ',' + (span ? 92 - 40 * (v - low) / span : 72).toFixed(1)).join(' '), fill: 'none', stroke: tint, 'stroke-width': 2.5, 'stroke-linejoin': 'round', 'stroke-linecap': 'round' });
        }
    }
    // unack is undefined without an alarm, otherwise whether one still needs acknowledging.
    function draw(w, p, { name, title, unack, focused, track, look = {}, design }) {
        const good = p?.quality === 'Good', alarm = unack !== undefined;
        // An alarm always shows, whatever the style says.
        const hide = look.hidden && !alarm;
        const g = svg('g', { transform: 'translate(' + w.x + ' ' + w.y + ')', 'data-key': w.key, ...(!hide ? {} : design ? { opacity: .35 } : { display: 'none' }) });
        const fill = colour(look.fill);
        const back = attrs => g.append(svg('rect', { width: w.w, height: w.h, ...attrs }));
        if (w.type === 'label') {
            // {} stands for the value of the point.
            const size = w.size || 20, at = { left: 0, center: w.w / 2, right: w.w }[w.align || 'left'];
            back({ rx: 6, fill: alarm ? 'var(--alarm-bg)' : fill ? 'color-mix(in srgb, ' + fill + ' 24%, transparent)' : 'transparent' });
            const shown = look.label || w.name.replaceAll('{}', good ? value(p.value) : '—') || (design ? '（空白）' : '');
            g.append(svg('text', { x: at, y: w.h / 2, 'dominant-baseline': 'central', 'text-anchor': { left: 'start', center: 'middle', right: 'end' }[w.align || 'left'], 'font-size': size, 'font-weight': 600, fill: alarm ? red : colour(look.text) || colour(look.color) || ink }, shown));
            return g;
        }
        if (w.type === 'panel') {
            back({ rx: 14, fill: alarm ? 'var(--alarm-bg)' : fill ? 'color-mix(in srgb, ' + fill + ' 14%, var(--panel))' : 'var(--panel)', stroke: alarm ? red : colour(look.color) || line });
            if (w.name) g.append(svg('text', { x: 16, y: 28, fill: colour(look.text) || gray, 'font-size': w.size || 15, 'font-weight': 600 }, clip(w.name, Math.max(4, (w.w - 32) / (w.size || 15) * 2))));
            return g;
        }
        if (w.type === 'video') {
            back({ rx: 8, fill: '#05080d', stroke: line });
            const cols = { 1: 1, 2: w.w >= w.h ? 2 : 1, 4: 2, 6: w.w >= w.h ? 3 : 2, 9: 3 }[w.split], rows = w.split / cols;
            for (let i = 0; i < w.split; i++) {
                const cw = w.w / cols, ch = w.h / rows, cx = i % cols * cw, cy = Math.floor(i / cols) * ch;
                if (w.split > 1) g.append(svg('rect', { x: cx + 3, y: cy + 3, width: cw - 6, height: ch - 6, rx: 5, fill: 'none', stroke: '#26324a' }));
                g.append(svg('text', { x: cx + cw / 2, y: cy + ch / 2, fill: '#93a1b8', 'font-size': Math.min(16, cw / 9), 'text-anchor': 'middle', 'dominant-baseline': 'central' }, typeof name === 'function' ? name(w.cameras[i]) : w.cameras[i] || '影像'));
            }
            return g;
        }
        g.append(svg('title', {}, title + ' · ' + (p ? p.quality : '未連結')));
        back({ rx: 14, fill: alarm ? 'var(--alarm-bg)' : fill ? 'color-mix(in srgb, ' + fill + ' 24%, var(--card))' : 'var(--card)', stroke: focused ? blue : line, 'stroke-width': focused ? 2 : 1, ...(p && !good ? { 'stroke-dasharray': '5 4' } : {}) });
        // The drawing keeps its shape when the card is resized.
        const s = Math.min(w.w / CARD.w, w.h / CARD.h);
        const inner = svg('g', { transform: 'translate(' + (w.w - CARD.w * s) / 2 + ' ' + (w.h - CARD.h * s) / 2 + ') scale(' + s + ')' });
        g.append(inner);
        inner.append(svg('text', { x: 15, y: 25, fill: gray, 'font-size': 13 }, clip(w.name || (typeof name === 'string' ? name : ''), 24)));
        symbol(inner, w, p, good, alarm, track, look);
        // Redraws happen on every packet, so tie the phase to the clock.
        const phase = { class: 'unack', style: 'animation-delay:-' + Date.now() % 1400 + 'ms' };
        if (alarm) {
            const pulse = unack ? phase : {};
            g.append(svg('rect', { x: 1, y: 1, width: w.w - 2, height: w.h - 2, rx: 13, fill: 'none', stroke: red, 'stroke-width': 2, ...pulse }));
        } else if (look.blink) {
            g.append(svg('rect', { x: 1, y: 1, width: w.w - 2, height: w.h - 2, rx: 13, fill: 'none', stroke: colour(look.color) || fill || colour(look.text) || blue, 'stroke-width': 2.5, ...phase }));
        }
        return g;
    }
    // Lays the page out on an SVG element and colours the area around it.
    function setPage(board, page) {
        board.setAttribute('viewBox', '0 0 ' + page.width + ' ' + page.height);
        board.setAttribute('preserveAspectRatio', page.fit === 'fill' ? 'none' : 'xMidYMid meet');
        board.parentElement.style.background = page.background ? 'color-mix(in srgb, ' + colour(page.background) + ' 12%, var(--bg))' : '';
    }
    return { svg, value, draw, pipes, look, normalize, create, freeKey, setPage, TYPES, COLOURS };
})();
