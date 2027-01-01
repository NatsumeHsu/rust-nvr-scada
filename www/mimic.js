// Mimic graphics shared by the live view and the event replay.
window.Mimic = (() => {
    'use strict';
    const red = 'var(--alarm)', gray = 'var(--muted)', blue = 'var(--accent)';
    const svg = (name, attrs = {}, text) => {
        const el = document.createElementNS('http://www.w3.org/2000/svg', name);
        for (const [k, x] of Object.entries(attrs)) el.setAttribute(k, x);
        if (text !== undefined) el.textContent = text;
        return el;
    };
    const value = x => x == null ? '—' : typeof x === 'number' ? String(Number(x.toPrecision(7))) : typeof x === 'boolean' ? x ? 'ON' : 'OFF' : String(x);
    // The limits are stored under short names. People read these, and the server finds them by these too.
    const LEVELS = { HIHI: '高高限', HI: '高限', LO: '低限', LOLO: '低低限', DISCRETE: '狀態異常' };
    const level = name => LEVELS[name] || name;
    const QUALITY = { Good: '正常', Bad: '讀取失敗', Stale: '資料過時' };
    const quality = name => QUALITY[name] || name;
    // The year only matters when it is another one.
    const two = n => String(n).padStart(2, '0');
    const stamp = t => { const d = new Date(t), y = d.getFullYear(); return (y === new Date().getFullYear() ? '' : y + '/') + (d.getMonth() + 1) + '/' + d.getDate() + ' ' + two(d.getHours()) + ':' + two(d.getMinutes()) + ':' + two(d.getSeconds()) };

    /* Colours: theme names follow the dark and light theme, #rrggbb stays as it is. */
    const COLOURS = { ink: '主要文字', muted: '次要文字', surface: '面板', line: '線條', blue: '藍', cyan: '青', green: '綠', yellow: '黃', orange: '橙', red: '紅', purple: '紫', gray: '灰' };
    const OWN = { ink: '--ink', muted: '--muted', surface: '--card', line: '--line' };
    const paint = name => !name ? '' : name in COLOURS ? 'var(' + (OWN[name] || '--c-' + name) + ')' : /^#[0-9a-f]{6}$/i.test(name) ? name : '';

    /* Pictures need a signed-in request, so they are fetched once and kept. */
    const pictures = new Map();
    let source = async () => { throw Error() }, arrived = () => { };
    function picture(id) {
        if (!id) return '';
        if (!pictures.has(id)) {
            pictures.set(id, '');
            source(id).then(url => { pictures.set(id, url); arrived() }, () => setTimeout(() => pictures.delete(id), 10000));
        }
        return pictures.get(id);
    }
    function usePictures(load, done) { source = load; arrived = done; pictures.clear() }
    // A data address cannot be opened as a page, unlike a blob address.
    const asAddress = blob => new Promise((resolve, reject) => { const r = new FileReader(); r.onload = () => resolve(r.result); r.onerror = reject; r.readAsDataURL(blob) });

    /* Conditions of shared styles */
    function one(c, p, alarmed) {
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
    const holds = (e, test) => { const all = [e, ...(e.more || [])]; return e.any ? all.some(test) : all.every(test) };
    // The mouse changes the normal look, and the first event whose conditions hold goes on top, so that it cannot be missed.
    function look(style, id, point, alarmed, mouse = {}) {
        if (!style) return {};
        const c = style.conditions.find(e => holds(e, t => one(t, point(t.point || id), alarmed(t.point || id)))), result = {};
        // Another animation does not inherit the speed of the one before.
        for (const part of [style.look, mouse.hover && style.hover, mouse.press && style.press, c?.look]) if (part) { if (part.animation) delete result.seconds; Object.assign(result, part) }
        return { ...result, chosen: c && [c, ...(c.more || [])].some(t => t.when === 'alarm') ? 'alarm' : c?.when };
    }

    /* Page and graphics */
    const TYPES = { label: { name: '文字', group: '基本', w: 200, h: 60 }, pipe: { name: '管線', w: 0, h: 0 }, video: { name: '即時影像', group: 'NVR', w: 480, h: 300 }, player: { name: '錄影回放', group: 'NVR', w: 640, h: 420, panel: {} },
        trend: { name: '即時趨勢圖', group: '趨勢與警報', w: 520, h: 280, panel: { pens: [], minutes: 5 } }, history: { name: '歷史趨勢圖', group: '趨勢與警報', w: 640, h: 320, panel: { pens: [], minutes: 480 } },
        alarms: { name: '即時警報', group: '趨勢與警報', w: 640, h: 240, panel: {} }, alarmlog: { name: '歷史警報', group: '趨勢與警報', w: 760, h: 320, panel: {} }
    };
    const SHAPES = { straight: '直線', poly: '折線', ortho: '直角線', curve: '曲線' };
    const CARD = { back: 'surface', border: 'line', border_width: 1, radius: 12, padding: 12 };
    function create(type, key) {
        const { w, h, panel } = TYPES[type];
        return { key, type, id: '', name: type === 'label' ? '文字' : '', x: 0, y: 0, w, h, ...(type === 'video' ? { video: { camera: '' } } : type === 'pipe' ? { pipe: { shape: 'poly', points: [] } } : panel ? { panel: structuredClone(panel) } : {}) };
    }
    const freeKey = (type, taken) => { const base = type === 'label' ? 'text' : type; let n = 1; while (taken.has(base + n)) n++; taken.add(base + n); return base + n };
    // Text cards for the first points, used until a mimic is saved.
    const starter = points => points.map(([id, name], i) => ({ ...create('label'), id, name: name + '\n{}', x: 30 + i % 5 * 230, y: 30 + Math.floor(i / 5) * 140, w: 205, h: 112, design: { ...CARD } }));
    // Earlier formats had a plain list on a 1200 x 600 page and a graphic for each kind of device. Those become text.
    function onePage(saved) {
        const old = Array.isArray(saved), list = (old ? saved : saved?.widgets) || [], taken = new Set(list.map(w => w.key).filter(Boolean));
        const page = { title: '', width: old ? 1200 : 1280, height: old ? 600 : 720, fit: 'meet', ...(old ? {} : saved?.page) };
        // A video graphic once held several pictures. Each becomes a graphic of its own in the same place.
        const parts = w => {
            if (w.type !== 'video' || w.video) return [w];
            const { split = 1, cameras = [], ...rest } = w, cols = { 2: w.w >= w.h ? 2 : 1, 4: 2, 6: w.w >= w.h ? 3 : 2, 9: 3 }[split] || 1, rows = split / cols;
            return Array.from({ length: split }, (_, i) => ({ ...rest, ...(i ? { key: '', links: [] } : {}), x: Math.round(w.x + i % cols * w.w / cols), y: Math.round(w.y + Math.floor(i / cols) * w.h / rows), w: Math.round(w.w / cols), h: Math.round(w.h / rows), video: { camera: cameras[i] || '' } }));
        };
        const items = (old ? list : list.flatMap(parts)).map(w => {
            const type = w.type in TYPES ? w.type : 'label', item = { ...create(type), ...structuredClone(w), type, key: w.key || freeKey(type, taken) };
            if (w.type !== type) Object.assign(item, { name: [w.name, w.id && '{}'].filter(Boolean).join('\n'), w: w.w || 205, h: w.h || 112, design: { ...CARD } });
            if (type === 'label' && (w.size || w.align)) item.design = { ...item.design, ...(w.size && { size: w.size }), ...(w.align && { align: w.align }) };
            // Opening a page was once the only thing a click could do.
            if (item.go) item.actions = [...(item.actions || []).filter(a => a.on !== 'click'), { on: 'click', do: 'command', command: 'page', target: item.go }];
            for (const gone of ['max', 'size', 'align', 'go']) delete item[gone];
            return item;
        });
        for (const w of items) if (w.links) w.links = w.links.map(k => typeof k === 'number' ? items[k]?.key : k).filter(Boolean);
        return { page, items };
    }
    // All pages as { id, page, items }. Formats from before there were several become the first one.
    function normalize(saved) {
        const list = saved?.pages?.length ? saved.pages : [{ id: 'p1', ...(Array.isArray(saved) ? { list: saved } : saved) }];
        return list.map((p, i) => { const made = onePage(p.list || p); made.page.title ||= '頁面 ' + (i + 1); return { id: p.id, ...made } });
    }

    // The points of a graphic. {1} in a text is the first one.
    const pointsOf = w => [w.id, ...(w.points || [])].filter(Boolean);
    // The text of a graphic after its points changed. Every {n} goes on showing the same point, or goes with it.
    function relabel(text, before, after, tag) {
        const swapped = before.length === after.length;
        return text.split('\n').flatMap(line => {
            let was = '', now = '';
            const next = line.replace(/\{(\d{0,2})\}/g, (whole, n) => {
                const i = (n || 1) - 1, id = before[i], to = swapped ? i : after.indexOf(id);
                if (!id) return whole;
                was = id; now = after[to] || '';
                // Without any point left, the place is kept for the next one.
                return to < 0 ? after.length ? '' : whole : to === i ? whole : '{' + (to + 1) + '}';
            });
            // A line with only the name and the value of a point belongs to that point.
            if (!was || line.replace(/\s*\{\d{0,2}\}$/, '') !== tag(was)) return [next];
            return now ? [next.replace(tag(was), () => tag(now))] : [];
        }).join('\n');
    }
    // Undefined without an alarm on any point, otherwise whether one still waits.
    const alarmOf = (w, states) => { const on = pointsOf(w).filter(id => states.has(id)); return on.length ? on.some(id => states.get(id)) : undefined };
    /* Turning: x, y, w and h describe the graphic before it is turned around its centre. */
    const centre = w => ({ x: w.x + w.w / 2, y: w.y + w.h / 2 });
    function turned(p, c, angle) {
        const t = (angle || 0) * Math.PI / 180, x = p.x - c.x, y = p.y - c.y;
        return { x: c.x + x * Math.cos(t) - y * Math.sin(t), y: c.y + x * Math.sin(t) + y * Math.cos(t) };
    }
    // The upright rectangle that a graphic takes up.
    function area(w) {
        if (!w.angle) return { x: w.x, y: w.y, w: w.w, h: w.h };
        const c = centre(w), all = [[0, 0], [1, 0], [0, 1], [1, 1]].map(([fx, fy]) => turned({ x: w.x + w.w * fx, y: w.y + w.h * fy }, c, w.angle));
        const x = Math.min(...all.map(p => p.x)), y = Math.min(...all.map(p => p.y));
        return { x, y, w: Math.max(...all.map(p => p.x)) - x, h: Math.max(...all.map(p => p.y)) - y };
    }

    /* Lines and pipes: the points are relative to the position of the graphic. */
    function route({ shape, points, vertical }) {
        const at = p => p[0] + ' ' + p[1];
        let d = 'M' + at(points[0]);
        for (let i = 1; i < points.length; i++) {
            const a = points[i - 1], b = points[i];
            if (shape === 'ortho') d += vertical ? 'V' + b[1] + 'H' + b[0] : 'H' + b[0] + 'V' + b[1];
            else if (shape !== 'curve') d += 'L' + at(b);
            else if (points.length === 2) {
                const level = Math.abs(b[0] - a[0]) >= Math.abs(b[1] - a[1]), x = (a[0] + b[0]) / 2, y = (a[1] + b[1]) / 2;
                d += 'C' + (level ? [x, a[1], x, b[1]] : [a[0], y, b[0], y]).join(' ') + ' ' + at(b);
            } else {
                // A smooth curve through every point.
                const before = points[i - 2] || a, after = points[i + 1] || b;
                d += 'C' + [a[0] + (b[0] - before[0]) / 6, a[1] + (b[1] - before[1]) / 6, b[0] - (after[0] - a[0]) / 6, b[1] - (after[1] - a[1]) / 6].map(v => Number(v.toFixed(2))).join(' ') + ' ' + at(b);
            }
        }
        return d;
    }
    // Moves the origin to the top left point, so that size and alignment work as for other graphics.
    function settle(w) {
        const xs = w.pipe.points.map(p => p[0]), ys = w.pipe.points.map(p => p[1]), x = Math.min(...xs), y = Math.min(...ys);
        w.pipe.points = w.pipe.points.map(p => [p[0] - x, p[1] - y]);
        w.x += x; w.y += y; w.w = Math.max(...xs) - x; w.h = Math.max(...ys) - y;
    }
    function drawPipe(g, w, p, look, alarm, unack, lost) {
        const o = w.pipe, d = route(o), width = o.width || 6, wall = o.wall_width ?? (o.wall ? 2 : 0);
        const plain = alarm && look.chosen !== 'alarm', shade = plain ? red : lost ? gray : paint(look.fill || look.border || look.text || o.color) || 'var(--pipe)';
        const line = { d, fill: 'none', 'stroke-linejoin': 'round', 'stroke-linecap': o.cap || 'round' };
        const dash = { dashed: [width * 3, width * 2], dotted: [.1, width * 2], double: null }[lost ? 'dashed' : o.line];
        const body = svg('g', { opacity: (o.opacity ?? 100) / 100, 'pointer-events': 'none' });
        if (wall) body.append(svg('path', { ...line, stroke: paint(o.wall) || 'var(--muted)', 'stroke-width': width + wall * 2 }));
        body.append(svg('path', { ...line, stroke: shade, 'stroke-width': width, ...(dash ? { 'stroke-dasharray': dash.join(' ') } : {}) }));
        if (o.line === 'double') body.append(svg('path', { ...line, stroke: 'var(--bg)', 'stroke-width': width / 3 }));
        const running = o.flow === 'always' || o.flow === 'on' && p?.quality === 'Good' && Number(p.value) > 0 || o.flow === 'on' && p?.quality === 'Good' && p.value === true;
        if (running && !lost) body.append(svg('path', { ...line, class: 'flow' + (o.flow_reverse ? ' back' : ''), stroke: '#fff', 'stroke-opacity': .65, 'stroke-width': Math.max(1.5, width * .35), 'stroke-dasharray': '10 20' }));
        // Arrows follow the direction in which the line really arrives.
        const meter = svg('path', { d }), length = meter.getTotalLength(), size = Math.max(10, width * 2.2);
        const arrow = (at, from) => { const a = meter.getPointAtLength(at), b = meter.getPointAtLength(from), turn = Math.atan2(a.y - b.y, a.x - b.x) * 180 / Math.PI; body.append(svg('path', { d: 'M' + size * .75 + ' 0L' + -size * .45 + ' ' + size * .7 + 'V' + -size * .7 + 'Z', fill: shade, transform: 'translate(' + a.x + ' ' + a.y + ') rotate(' + turn + ')' })) };
        if (o.arrow_end) arrow(length, Math.max(0, length - 2));
        if (o.arrow_start) arrow(0, Math.min(length, 2));
        // A wide unseen line is easier to hit.
        g.append(svg('path', { ...line, stroke: 'transparent', 'stroke-width': Math.max(14, width + wall * 2), 'pointer-events': 'stroke' }), body);
        animate(body, look);
        if (alarm && unack || look.blink) { body.setAttribute('class', 'unack'); body.setAttribute('style', 'animation-delay:-' + Date.now() % 1400 + 'ms') }
    }

    /* Animations of shared styles, with the usual seconds for one round */
    const MOTIONS = { blink: ['閃爍', 1.4], pulse: ['縮放', 1.4], spin: ['旋轉', 2], shake: ['晃動', .5], float: ['上下浮動', 2], glow: ['發光', 1.6] };
    // Redraws tie the phase to the clock, so that the movement goes on.
    function animate(el, look) {
        const motion = MOTIONS[look.animation]; if (!motion) return;
        const time = look.seconds || motion[1];
        el.classList.add('motion', 'motion-' + look.animation); el.style.animationDuration = time + 's'; el.style.animationDelay = -(Date.now() / 1000 % time) + 's';
    }

    const FONTS = { sans: '無襯線', serif: '襯線（明體）', mono: '等寬', kai: '楷體' };
    const FAMILY = { serif: '"Noto Serif TC",PMingLiU,"Times New Roman",serif', mono: 'Consolas,"Cascadia Mono",monospace', kai: 'DFKai-SB,BiauKai,KaiTi,serif' };
    const FLEX = { left: 'flex-start', top: 'flex-start', center: 'center', middle: 'center', right: 'flex-end', bottom: 'flex-end' };
    const SIZE = { contain: 'contain', cover: 'cover', fill: '100% 100%', tile: 'auto', none: 'auto' };
    const html = (style, ...children) => { const el = document.createElement('div'); Object.assign(el.style, style); el.append(...children); return el };
    const backdrop = (url, fit, opacity) => html({ position: 'absolute', inset: 0, backgroundImage: 'url("' + url + '")', backgroundSize: SIZE[fit], backgroundRepeat: fit === 'tile' ? 'repeat' : 'no-repeat', backgroundPosition: fit === 'tile' ? '0 0' : 'center', opacity: opacity / 100 });
    function shownValue(d, p) {
        if (p?.quality !== 'Good') return '—';
        if (typeof p.value === 'boolean') return p.value ? d.on_text || 'ON' : d.off_text || 'OFF';
        return typeof p.value === 'number' && d.decimals != null ? p.value.toFixed(d.decimals) : value(p.value);
    }
    // {} or {1} stands for the value, {2} for that of the second point. Without any text or picture, the value itself is shown.
    function wording(w, all, look) {
        const text = look.label || w.name || (w.id && !look.image && !w.design?.image ? '{}' : '');
        return text.replace(/\{(\d{0,2})\}/g, (whole, n) => n && !(n >= 1 && n <= Math.max(1, all.length)) ? whole : shownValue(w.design || {}, all[(n || 1) - 1]));
    }
    function box(w, text, look, alarm) {
        const d = w.design || {}, plain = alarm && look.chosen !== 'alarm';
        const back = plain ? 'var(--alarm-bg)' : paint(look.fill || d.back), ink = plain ? red : paint(look.text || d.color) || 'var(--ink)', edge = paint(look.border || d.border);
        const width = d.border_width ?? (edge ? 1 : 0);
        const frame = html({
            position: 'relative', width: '100%', height: '100%', boxSizing: 'border-box', overflow: 'hidden', borderRadius: (d.radius || 0) + 'px',
            border: width ? width + 'px ' + (d.border_style || 'solid') + ' ' + (edge || 'var(--line)') : '0', boxShadow: d.shadow ? '0 4px 14px #0007' : ''
        });
        if (back) frame.append(html({ position: 'absolute', inset: 0, opacity: (d.back_opacity ?? 100) / 100, background: d.back2 && !look.fill && !plain ? 'linear-gradient(' + (d.back_angle ?? 180) + 'deg,' + back + ',' + paint(d.back2) + ')' : back }));
        const wall = picture(look.back_image || d.back_image);
        if (wall) frame.append(backdrop(wall, d.back_fit || 'cover', d.back_image_opacity ?? 100));
        const place = d.place || 'left', column = ['top', 'bottom'].includes(place), url = picture(look.image || d.image);
        const align = d.align || (text ? 'left' : 'center'), valign = d.valign || 'middle';
        const inner = html({
            position: 'absolute', inset: (d.padding ?? 6) + 'px', display: 'flex', gap: (d.gap ?? 8) + 'px',
            flexDirection: { left: 'row', right: 'row-reverse', top: 'column', bottom: 'column-reverse' }[place] || 'row',
            // Reversed directions also reverse what "start" means.
            justifyContent: column ? FLEX[valign] : FLEX[align], alignItems: column ? FLEX[align] : FLEX[valign]
        });
        if (['right', 'bottom'].includes(place)) inner.style.justifyContent = { 'flex-start': 'flex-end', 'flex-end': 'flex-start' }[inner.style.justifyContent] || 'center';
        frame.append(inner);
        if (url) {
            const img = document.createElement('img'), fill = place === 'fill', fit = d.image_fit === 'tile' ? 'none' : d.image_fit || 'contain';
            img.src = url; img.alt = ''; img.draggable = false; img.decoding = 'sync';
            Object.assign(img.style, {
                objectFit: fit, opacity: (d.image_opacity ?? 100) / 100, minWidth: 0, minHeight: 0, maxWidth: '100%', maxHeight: '100%',
                transform: 'rotate(' + (d.rotate || 0) + 'deg) scale(' + (d.flip_x ? -1 : 1) + ',' + (d.flip_y ? -1 : 1) + ')',
                ...(fill ? { position: 'absolute', inset: 0, width: '100%', height: '100%' } : {
                    // Without a size, a picture with text takes half of the space and one alone takes all.
                    width: d.image_w ? d.image_w + 'px' : d.image_h ? 'auto' : text && !column ? '50%' : '100%',
                    height: d.image_h ? d.image_h + 'px' : d.image_w ? 'auto' : text && column ? '50%' : '100%', flex: 'none'
                })
            });
            inner.append(img);
        }
        if (text) {
            const words = html({
                position: 'relative', minWidth: 0, color: ink, fontFamily: FAMILY[d.font] || 'inherit', fontSize: (d.size || 20) + 'px', fontWeight: d.bold ? 700 : 400, fontStyle: d.italic ? 'italic' : 'normal',
                textDecoration: [d.underline && 'underline', d.strike && 'line-through'].filter(Boolean).join(' ') || 'none',
                textAlign: align, lineHeight: d.line || 1.3, letterSpacing: (d.spacing || 0) + 'px', whiteSpace: d.nowrap ? 'pre' : 'pre-wrap', overflowWrap: 'anywhere', fontVariantNumeric: 'tabular-nums'
            });
            words.textContent = text; inner.append(words);
        }
        return frame;
    }

    // unack is undefined without an alarm, otherwise whether one still needs acknowledging.
    function draw(w, all, { name, title, unack, focused, look = {}, design, cache, panel }) {
        const p = all[0], bound = pointsOf(w);
        const alarm = unack !== undefined, hide = look.hidden && !alarm, video = w.type === 'video', pipe = w.type === 'pipe', board = !!w.panel;
        const text = video || pipe || board ? '' : wording(w, all, look), lost = !video && bound.length && bound.some((_, i) => all[i]?.quality !== 'Good') && look.chosen !== 'bad';
        const camera = video ? name(w.video.camera) : '';
        // An unchanged graphic keeps its element, so pictures do not flicker.
        const sign = JSON.stringify([w, pipe && w.pipe.flow === 'on' && p?.value, text, look, unack, focused, design, lost, title, camera, [look.image || w.design?.image, look.back_image || w.design?.back_image].map(id => picture(id).length)]);
        const kept = cache?.get(w.key);
        if (kept?.sign === sign) return kept.g;
        const g = svg('g', { transform: 'translate(' + w.x + ' ' + w.y + ')' + (w.angle ? ' rotate(' + w.angle + ' ' + w.w / 2 + ' ' + w.h / 2 + ')' : ''), 'data-key': w.key, ...(!hide ? {} : design ? { opacity: .35 } : { display: 'none' }) });
        cache?.set(w.key, { sign, g });
        if (board) {
            const body = panel?.(w), size = { width: w.w, height: w.h };
            g.append(svg('rect', { ...size, rx: 12, fill: paint(w.panel.back) || 'var(--card)', stroke: 'var(--line)' }));
            if (!body) g.append(svg('text', { x: w.w / 2, y: w.h / 2, fill: gray, 'font-size': 16, 'text-anchor': 'middle' }, w.panel.title || TYPES[w.type].name));
            else { const holder = svg('foreignObject', { ...size, style: 'pointer-events:' + (design ? 'none' : 'auto') }); holder.append(body); g.append(holder) }
            return g;
        }
        if (video) {
            g.append(svg('rect', { width: w.w, height: w.h, rx: w.video.radius ?? 8, fill: '#05080d', stroke: 'var(--line)' }),
                svg('text', { x: w.w / 2, y: w.h / 2, fill: '#93a1b8', 'font-size': Math.max(9, Math.min(18, w.w / 10)), 'text-anchor': 'middle', 'dominant-baseline': 'central' }, camera));
            return g;
        }
        if (pipe) { g.append(svg('title', {}, title + (bound.length ? ' · ' + bound.map((_, i) => all[i] ? all[i].quality : '未連結').join('、') : ''))); drawPipe(g, w, p, look, alarm, unack, lost); return g }
        const d = w.design || {}, edge = { x: 1, y: 1, width: w.w - 2, height: w.h - 2, rx: Math.max(0, (d.radius || 4) - 1), fill: 'none' };
        g.append(svg('title', {}, title + (bound.length ? ' · ' + bound.map((_, i) => all[i] ? all[i].quality : '未連結').join('、') : '')), svg('rect', { width: w.w, height: w.h, fill: 'transparent' }));
        const empty = design && !text && !(look.image || d.image || look.back_image || d.back_image || look.fill || d.back);
        const holder = svg('foreignObject', { width: w.w, height: w.h, style: 'overflow:visible;pointer-events:none' });
        const face = box(w, empty ? '（空白）' : text, look, alarm); animate(face, look); holder.append(face); g.append(holder);
        // Redraws happen on every packet, so tie the phase to the clock.
        const phase = { class: 'unack', style: 'animation-delay:-' + Date.now() % 1400 + 'ms' };
        if (alarm) g.append(svg('rect', { ...edge, stroke: red, 'stroke-width': 2, ...(unack ? phase : {}) }));
        else if (look.blink) g.append(svg('rect', { ...edge, stroke: paint(look.border || look.text || look.fill) || blue, 'stroke-width': 2.5, ...phase }));
        // Without valid data the graphic must not pass for a normal one.
        else if (lost) g.append(svg('rect', { ...edge, stroke: gray, 'stroke-width': 1.5, 'stroke-dasharray': '5 4' }));
        else if (focused) g.append(svg('rect', { ...edge, stroke: blue, 'stroke-width': 2 }));
        return g;
    }
    // Shows the page on an SVG element and replaces only what changed.
    function show(board, page, items, graphics) {
        board.setAttribute('viewBox', '0 0 ' + page.width + ' ' + page.height);
        board.setAttribute('preserveAspectRatio', page.fit === 'fill' ? 'none' : 'xMidYMid meet');
        board.parentElement.style.background = paint(page.background);
        for (const el of [...board.children]) if (!graphics.includes(el)) el.remove();
        graphics.forEach((g, i) => { if (board.children[i] !== g) board.insertBefore(g, board.children[i] || null) });
        const find = new Map(items.map(w => [w.key, w]));
        for (const a of items) for (const key of a.links || []) {
            const b = find.get(key);
            if (!b || a === b) continue;
            const x = a.x + a.w / 2, y = a.y + a.h / 2, xx = b.x + b.w / 2, yy = b.y + b.h / 2;
            const d = Math.abs(x - xx) > Math.abs(y - yy) ?
                'M' + x + ' ' + y + ' H' + (x + xx) / 2 + ' V' + yy + ' H' + xx :
                'M' + x + ' ' + y + ' V' + (y + yy) / 2 + ' H' + xx + ' V' + yy;
            board.prepend(svg('path', { d, class: 'pipe', stroke: 'var(--pipe)', 'stroke-width': 5, 'stroke-linecap': 'round', fill: 'none', 'stroke-linejoin': 'round' }));
        }
        const url = picture(page.image);
        if (url) {
            const holder = svg('foreignObject', { id: 'pageImage', width: page.width, height: page.height, style: 'pointer-events:none' });
            holder.append(html({ position: 'relative', width: '100%', height: '100%' }, backdrop(url, page.image_fit || 'contain', 100)));
            board.prepend(holder);
        }
    }
    return { svg, value, level, LEVELS, quality, stamp, draw, show, look, normalize, starter, create, freeKey, pointsOf, relabel, alarmOf, centre, turned, area, paint, picture, usePictures, asAddress, route, settle, TYPES, SHAPES, COLOURS, FONTS, MOTIONS };
})();
