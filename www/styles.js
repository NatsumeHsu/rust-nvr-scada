// Editor for the styles that mimic graphics share.
(() => {
    'use strict';
    const { draw, create, look, COLOURS, TYPES } = window.Mimic;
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
    .styles .remove{color:var(--alarm)}
    .styles svg{width:230px;height:126px;flex:none}
    .styles input[type=text]{width:130px}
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

    function lookFields(l, basic) {
        const colour = (text, name) => field(text, select([['', basic ? '預設' : '不變'], ...Object.entries(COLOURS)], l[name] || '', v => put(l, name, v)));
        const label = make('input', { type: 'text', maxLength: 12, value: l.label || '', placeholder: basic ? '預設' : '不變', oninput: () => put(l, 'label', label.value.trim()) });
        const tick = (text, name) => { const el = make('input', { type: 'checkbox', checked: !!l[name], onchange: () => put(l, name, el.checked) }); const wrap = make('label', { className: 'tick' }, el, text); return wrap };
        return make('div', { className: 'look' }, colour('圖形', 'color'), colour('數值', 'text'), colour('底色', 'fill'), field('狀態文字', label), tick('閃爍', 'blink'), tick('隱藏', 'hidden'));
    }
    // Typed text becomes the kind of value that the PLC reports.
    const parse = (text, numeric) => numeric ? Number(text) : /^(true|on)$/i.test(text) ? true : /^(false|off)$/i.test(text) ? false : text.trim() !== '' && Number.isFinite(Number(text)) ? Number(text) : text;
    function condition(style, c, i) {
        const first = make('div', { className: 'look' });
        const points = [['', '圖元本身的點位'], ...context.points];
        if (c.point && !points.some(([id]) => id === c.point)) points.push([c.point, c.point + '（不存在）']);
        first.append(field('依據', select(points, c.point || '', v => put(c, 'point', v))));
        first.append(field('條件', select(Object.entries(WHEN), c.when, v => { c.when = v; if (['alarm', 'bad'].includes(v)) delete c.value; else if (['ge', 'le'].includes(v)) c.value = Number(c.value) || 0; else c.value ??= 0; render() })));
        if (!['alarm', 'bad'].includes(c.when)) {
            const numeric = ['ge', 'le'].includes(c.when);
            const value = make('input', { type: numeric ? 'number' : 'text', step: 'any', required: true, value: String(c.value), placeholder: '數值、true 或文字', oninput: () => { if (value.value !== '') { c.value = parse(value.value, numeric); preview() } } });
            first.append(field('比較值', value));
        }
        const move = (to) => { style.conditions.splice(to, 0, style.conditions.splice(i, 1)[0]); render() };
        const up = button('上移', () => move(i - 1)), down = button('下移', () => move(i + 1));
        up.disabled = !i; down.disabled = i === style.conditions.length - 1;
        first.append(make('div', { className: 'push' }, up, down, button('移除', () => { style.conditions.splice(i, 1); render() }, 'remove')));
        return make('div', { className: 'condition' }, first, lookFields(c.look, false));
    }
    let sample = '50', type = 'gauge', state = 'good';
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
            try { await context.save(structuredClone(list)); before = JSON.stringify(list); render(); form.querySelector('output').textContent = '已儲存，引用這些樣式的圖元已更新' }
            catch (err) { out.textContent = err.message }
            finally { save.disabled = false }
        };
        if (!style) { preview = () => { }; form.replaceChildren(make('p', { textContent: '建立樣式後，可讓多個圖元共用相同外觀與條件。' }), actions); return }
        const name = make('input', { type: 'text', maxLength: 30, required: true, value: style.name, oninput: () => { style.name = name.value; names.children[current].textContent = name.value || '未命名' } });
        name.style.width = '220px';
        const used = context.used(style.id);
        const head = make('div', { className: 'look' }, field('樣式名稱', name), make('small', { textContent: used ? used + ' 個圖元使用中' : '尚未使用' }),
            make('div', { className: 'push' }, button('刪除樣式', () => { if (!used || confirm('有 ' + used + ' 個圖元使用此樣式，刪除後會恢復預設外觀。確定刪除？')) { list.splice(current, 1); current = Math.max(0, current - 1); render() } }, 'remove')));
        const more = button('新增條件', () => { style.conditions.push({ when: 'ge', value: 80, look: { color: 'orange' } }); render() });
        more.disabled = style.conditions.length >= 20;
        const picture = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        picture.setAttribute('viewBox', '-6 -6 217 124');
        const input = make('input', { type: 'text', value: sample, oninput: () => { sample = input.value; preview() } });
        const shapes = Object.entries(TYPES).filter(([k]) => k !== 'video').map(([k, v]) => [k, v.name]);
        const test = make('div', { className: 'test' }, picture, field('試算值', input), field('圖元', select(shapes, type, v => { type = v; preview() })),
            field('狀態', select([['good', '正常'], ['alarm', '警報中'], ['bad', '資料無效']], state, v => { state = v; preview() })));
        preview = () => {
            const p = state === 'bad' ? { quality: 'Bad', value: null } : { quality: 'Good', value: parse(sample, false) };
            // Conditions on other points are tried against the same value.
            const shown = look(style, '', () => p, () => state === 'alarm');
            picture.replaceChildren(draw({ ...create(type, 'preview'), name: type === 'label' ? '{}' : '預覽', w: 205, h: 112 }, p, { name: '', title: '預覽', unack: state === 'alarm' ? false : undefined, look: shown, design: true, track: [1, 3, 2, 5, 4] }));
        };
        form.replaceChildren(head, make('h3', { textContent: '基本外觀' }), lookFields(style.look, true), make('h3', { textContent: '套用條件' }),
            make('small', { textContent: '由上往下判斷，只套用第一個成立的條件。警報中的圖元一律以紅色顯示。' }),
            ...style.conditions.map((c, i) => condition(style, c, i)), make('div', {}, more), make('h3', { textContent: '預覽' }), test, actions);
        preview();
    }
    const close = () => !changed() || confirm('樣式有未儲存的變更。確定關閉？');
    dialog.querySelector('[data-op=close]').onclick = () => { if (close()) dialog.close() };
    dialog.oncancel = e => { if (!close()) e.preventDefault() };
    window.openStyles = c => {
        context = c; list = structuredClone(c.styles); before = JSON.stringify(list); current = Math.min(current, Math.max(0, list.length - 1));
        render(); dialog.showModal();
    };
})();
