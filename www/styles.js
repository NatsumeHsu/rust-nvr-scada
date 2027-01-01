// Editor for the styles that mimic graphics share.
(() => {
    'use strict';
    const { draw, create, look, MOTIONS } = window.Mimic, { colour: colourPick, image: imagePick } = window.Pickers;
    const dialog = document.createElement('dialog');
    dialog.className = 'window styles';
    dialog.innerHTML = `
    <style>
    .styles .content{display:grid;grid-template-columns:200px minmax(0,1fr);gap:18px}
    .styles .names{display:grid;gap:4px;align-content:start}
    .styles .names button{text-align:left;border:0;background:none}
    .styles .names button[aria-pressed=true]{background:var(--tint);color:var(--accent)}
    .styles .names .new{border:1px dashed var(--line);margin-top:6px}
    .styles form{display:grid;gap:14px;min-width:0}
    .styles .look,.styles .test{display:flex;flex-wrap:wrap;gap:8px 12px;align-items:end}
    .styles label{display:grid;gap:3px;font-size:12px}
    .styles label>*{font-size:14px}
    .styles label.tick{display:flex;align-items:center;gap:6px;min-height:36px}
    .styles .condition{display:grid;gap:10px;padding:12px;border:1px solid var(--line);border-radius:12px;background:var(--raise)}
    .styles .condition input:not([type=checkbox]),.styles .condition select{background:var(--panel)}
    .styles .condition .push{display:flex;gap:6px}
    .styles .test1{display:flex;flex-wrap:wrap;gap:8px 12px;align-items:end}
    .styles nav{display:flex;flex-wrap:wrap;gap:3px;padding:4px;border-radius:12px;background:var(--raise)}
    .styles nav button{border:0;background:none;color:var(--muted);min-height:32px}
    .styles nav button[aria-pressed=true]{color:var(--ink);background:var(--panel)}
    .styles .remove{color:var(--alarm)}
    .styles svg{width:230px;height:126px;flex:none}
    .styles input[type=text]{width:130px}
    .styles .paint{width:150px}
    .styles .pick{max-width:150px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
    @media(max-width:700px){.styles .content{grid-template-columns:minmax(0,1fr)}}
    </style>
    <div class="caption"><h2>共用樣式</h2><button data-op="close">關閉</button></div>
    <div class="content"><div class="names"></div><form autocomplete="off"></form></div>`;
    document.body.append(dialog);
    const names = dialog.querySelector('.names'), form = dialog.querySelector('form');
    const WHEN = { ge: '大於等於', le: '小於等於', eq: '等於', ne: '不等於', alarm: '警報中', bad: '資料無效' };
    let context, list = [], current = 0, before = '';
    const make = (tag, props = {}, ...children) => { const el = Object.assign(document.createElement(tag), props); el.append(...children); return el };
    const button = (text, action, className = '') => make('button', { type: 'button', textContent: text, onclick: action, className });
    const select = (pairs, value, change) => { const el = make('select', {}, ...pairs.map(([v, text]) => new Option(text, v))); el.value = value; el.onchange = () => change(el.value); return el };
    const field = (text, el) => make('label', {}, text, el);
    const put = (object, name, value) => { if (value) object[name] = value; else delete object[name]; preview() };
    const changed = () => JSON.stringify(list) !== before;
    let preview = () => { };

    const looks = s => [s.look, s.hover, s.press, ...s.conditions.map(c => c.look)].filter(Boolean);
    function lookFields(l, kind) {
        const same = kind === 'normal' ? '圖元設定' : '不變', colour = (text, name) => field(text, colourPick(l[name] || '', same, v => put(l, name, v)));
        const used = id => list.reduce((n, s) => n + looks(s).filter(x => x.image === id || x.back_image === id).length, 0) + context.pictures(id);
        const image = (text, name) => field(text, imagePick(l[name], used, v => put(l, name, v)));
        const label = make('input', { type: 'text', maxLength: 100, value: l.label || '', placeholder: same, oninput: () => put(l, 'label', label.value.trim()) });
        const time = make('input', { type: 'number', min: .1, max: 60, step: 'any', value: l.seconds ?? '', oninput: () => put(l, 'seconds', time.valueAsNumber) });
        time.style.width = '90px';
        const motion = select([['', kind === 'normal' ? '無' : '不變'], ...(kind === 'normal' ? [] : [['none', '停止動畫']]), ...Object.entries(MOTIONS).map(([k, [text]]) => [k, text])], l.animation || '', v => { put(l, 'animation', v); speed() });
        const speed = () => { const m = MOTIONS[l.animation]; time.disabled = !m; time.placeholder = m ? m[1] : ''; if (!m && l.seconds) { time.value = ''; put(l, 'seconds', 0) } };
        speed();
        const tick = (text, name) => { const el = make('input', { type: 'checkbox', checked: !!l[name], onchange: () => put(l, name, el.checked) }); const wrap = make('label', { className: 'tick' }, el, text); return wrap };
        return make('div', { className: 'look' }, colour('文字色', 'text'), colour('背景色', 'fill'), colour('邊框色', 'border'), image('圖片', 'image'), image('背景圖片', 'back_image'), field('替代文字', label), field('動畫', motion), field('一輪秒數', time), ...(['hover', 'press'].includes(kind) ? [] : [tick('隱藏', 'hidden')]));
    }
    // Typed text becomes the kind of value that the PLC reports.
    const parse = (text, numeric) => numeric ? Number(text) : /^(true|on)$/i.test(text) ? true : /^(false|off)$/i.test(text) ? false : text.trim() !== '' && Number.isFinite(Number(text)) ? Number(text) : text;
    const STATES = { normal: '一般狀態', hover: '滑鼠進入', press: '滑鼠點擊', event: '事件樣式' };
    const HELP = {
        normal: '平常的外觀與動畫。', hover: '滑鼠移到圖元上時，疊加在一般狀態上。', press: '在圖元上按住滑鼠時，疊加在滑鼠進入的樣式上。',
        event: '每個事件樣式是一組條件配一組外觀。由上往下判斷，只套用第一個成立的事件，並優先於滑鼠狀態。警報中的圖元預設以紅色顯示，可用「警報中」條件改變外觀，但紅框一定會保留。'
    };
    // One condition of an event: a point, how to compare, and with what.
    function test(t, ...extra) {
        const points = [['', '圖元本身的點位'], ...context.points];
        if (t.point && !points.some(([id]) => id === t.point)) points.push([t.point, t.point + '（不存在）']);
        const line = make('div', { className: 'test1' }, field('依據', select(points, t.point || '', v => put(t, 'point', v))),
            field('條件', select(Object.entries(WHEN), t.when, v => { t.when = v; if (['alarm', 'bad'].includes(v)) delete t.value; else if (['ge', 'le'].includes(v)) t.value = Number(t.value) || 0; else t.value ??= 0; render() })));
        if (!['alarm', 'bad'].includes(t.when)) {
            const numeric = ['ge', 'le'].includes(t.when);
            const value = make('input', { type: numeric ? 'number' : 'text', step: 'any', required: true, value: String(t.value), placeholder: '數值、true 或文字', oninput: () => { if (value.value !== '') { t.value = parse(value.value, numeric); preview() } } });
            line.append(field('比較值', value));
        }
        line.append(...extra); return line;
    }
    function event(style, c, i) {
        const more = c.more || [], keep = list => { if (list.length) c.more = list; else { delete c.more; delete c.any } render() };
        const move = to => { style.conditions.splice(to, 0, style.conditions.splice(i, 1)[0]); render() };
        const up = button('上移', () => move(i - 1)), down = button('下移', () => move(i + 1)), add = button('加入條件', () => keep([...more, { when: 'ge', value: 0 }]));
        up.disabled = !i; down.disabled = i === style.conditions.length - 1; add.disabled = more.length >= 9;
        // The first condition is part of the event, so removing it moves up the next.
        const first = more.length ? [button('移除條件', () => { const { point, when, value } = more[0]; delete c.point; delete c.value; Object.assign(c, { when }, point && { point }, value !== undefined && { value }); keep(more.slice(1)) }, 'remove')] : [];
        return make('div', { className: 'condition' },
            make('div', { className: 'test1' }, make('b', { textContent: '事件樣式 ' + (i + 1) }), ...(more.length ? [field('條件組合', select([['', '全部成立'], ['any', '任一成立']], c.any ? 'any' : '', v => put(c, 'any', !!v)))] : []), make('div', { className: 'push' }, add, up, down, button('移除', () => { style.conditions.splice(i, 1); render() }, 'remove'))),
            test(c, ...first), ...more.map((t, n) => test(t, button('移除條件', () => keep(more.filter((_, k) => k !== n)), 'remove'))), lookFields(c.look, 'event'));
    }
    let shownState = 'normal';
    let sample = '50', state = 'good';
    function render() {
        names.replaceChildren(...list.map((s, i) => { const b = button(s.name || '未命名', () => { current = i; render() }); b.setAttribute('aria-pressed', i === current); return b }),
            button('新增樣式', () => {
                const used = new Set(list.map(s => s.id)); let n = 1;
                while (used.has('s' + n)) n++;
                list.push({ id: 's' + n, name: '樣式 ' + n, look: {}, conditions: [] }); current = list.length - 1; render();
            }, 'new'));
        names.lastChild.disabled = list.length >= 50;
        const style = list[current], out = make('output', { role: 'status' });
        const save = make('button', { className: 'primary', textContent: '儲存樣式' });
        const actions = make('div', { className: 'row' }, save, out);
        form.onsubmit = async e => {
            e.preventDefault();
            const seen = new Set();
            for (const [i, s] of list.entries()) {
                s.name = s.name.trim();
                if (!s.name || seen.has(s.name)) { current = i; render(); form.querySelector('output').textContent = '樣式名稱不可空白或重複'; return }
                seen.add(s.name);
            }
            save.disabled = true;
            try { list = structuredClone(await context.save(structuredClone(list), JSON.parse(before))); before = JSON.stringify(list); current = Math.min(current, Math.max(0, list.length - 1)); render(); form.querySelector('output').textContent = '已儲存，引用這些樣式的圖元已更新' }
            catch (err) { out.textContent = err.message }
            finally { save.disabled = false }
        };
        if (!style) { preview = () => { }; form.replaceChildren(make('p', { textContent: '建立樣式後，可讓多個圖元共用相同外觀與條件。' }), actions); return }
        const name = make('input', { type: 'text', maxLength: 30, required: true, value: style.name, oninput: () => { style.name = name.value; names.children[current].textContent = name.value || '未命名' } });
        name.style.width = '220px';
        const used = context.used(style.id);
        const head = make('div', { className: 'look' }, field('樣式名稱', name), make('small', { textContent: used ? used + ' 個圖元使用中' : '尚未使用' }),
            make('div', { className: 'push' }, button('刪除樣式', () => { if (!used || confirm('有 ' + used + ' 個圖元使用此樣式，刪除後會恢復預設外觀。確定刪除？')) { list.splice(current, 1); current = Math.max(0, current - 1); render() } }, 'remove')));
        const more = button('新增事件樣式', () => { style.conditions.push({ when: 'ge', value: 80, look: { text: 'orange' } }); render() });
        more.disabled = style.conditions.length >= 20;
        const picture = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        picture.setAttribute('viewBox', '-6 -6 217 124');
        const input = make('input', { type: 'text', value: sample, oninput: () => { sample = input.value; preview() } });
        const trial = make('div', { className: 'test' }, picture, field('試算值', input),
            field('狀態', select([['good', '正常'], ['hover', '滑鼠進入'], ['press', '滑鼠點擊'], ['alarm', '警報中'], ['bad', '資料無效']], state, v => { state = v; preview() })));
        preview = () => {
            const p = state === 'bad' ? { quality: 'Bad', value: null } : { quality: 'Good', value: parse(sample, false) };
            // Conditions on other points are tried against the same value.
            const shown = look(style, '', () => p, () => state === 'alarm', { hover: ['hover', 'press'].includes(state), press: state === 'press' });
            picture.replaceChildren(draw({ ...create('label', 'preview'), id: 'preview', name: '{}', w: 205, h: 112, design: { back: 'surface', border: 'line', radius: 12, size: 30, align: 'center' } }, [p], { title: '預覽', unack: state === 'alarm' ? false : undefined, look: shown, design: true }));
        };
        const tabs = make('nav', {}, ...Object.entries(STATES).map(([k, text]) => {
            const set = k === 'normal' ? Object.keys(style.look).length : k === 'event' ? style.conditions.length : style[k] ? 1 : 0;
            const b = button(text + (k === 'event' ? '（' + set + '）' : set ? ' ●' : ''), () => { shownState = k; if (['hover', 'press'].includes(k)) state = k; else if (['hover', 'press'].includes(state)) state = 'good'; render() });
            b.setAttribute('aria-pressed', k === shownState); return b;
        }));
        let part = [lookFields(style.look, 'normal')];
        if (shownState === 'event') part = [...style.conditions.map((c, i) => event(style, c, i)), make('div', {}, more)];
        else if (shownState !== 'normal') part = style[shownState] ? [lookFields(style[shownState], shownState), make('div', {}, button('不使用此狀態', () => { delete style[shownState]; render() }, 'remove'))]
            : [make('div', {}, button('設定' + STATES[shownState] + '的樣式', () => { style[shownState] = {}; render() }))];
        form.replaceChildren(head, tabs, make('small', { textContent: HELP[shownState] + '替代文字可用 {1}、{2} 代表點位的值。' }), ...part, make('h3', { textContent: '預覽' }), trial, actions);
        preview();
    }
    const close = () => !changed() || confirm('樣式有未儲存的變更。確定關閉？');
    dialog.querySelector('[data-op=close]').onclick = () => { if (close()) dialog.close() };
    dialog.oncancel = e => { if (!close()) e.preventDefault() };
    window.openStyles = c => {
        context = c; list = structuredClone(c.styles);
        // Blinking was once a setting of its own.
        for (const l of list.flatMap(looks)) if (l.blink) { l.animation ||= 'blink'; delete l.blink }
        before = JSON.stringify(list); current = Math.min(current, Math.max(0, list.length - 1));
        render(); dialog.showModal();
    };
})();
