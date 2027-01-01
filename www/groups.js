// Editor for the point groups that trend charts share.
(() => {
    'use strict';
    const make = (tag, props = {}, ...children) => { const el = Object.assign(document.createElement(tag), props); el.append(...children); return el };
    const dialog = make('dialog', { className: 'window groups' });
    dialog.innerHTML = `
    <style>
    .groups .content{display:grid;grid-template-columns:190px minmax(0,1fr);gap:18px}
    .groups .names{display:grid;gap:4px;align-content:start}
    .groups .names button{text-align:left;border:0;background:none}
    .groups .names button[aria-pressed=true]{background:var(--tint);color:var(--accent)}
    .groups .names .new{border:1px dashed var(--line);margin-top:6px}
    .groups form{display:grid;gap:12px;min-width:0}
    .groups .lists{display:grid;grid-template-columns:1fr 1fr;gap:12px}
    .groups .lists>div{border:1px solid var(--line);border-radius:12px;padding:8px;height:42vh;overflow:auto}
    .groups .lists p{margin:2px 6px 8px;color:var(--muted);font-size:12px}
    .groups .lists button{display:block;width:100%;min-height:32px;text-align:left;border:0;background:none;font-weight:400;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
    .groups .lists button:hover:not(:disabled){background:var(--raise)}
    .groups .line{display:flex;gap:10px;align-items:center}
    .groups .remove{color:var(--alarm);margin-left:auto}
    @media(max-width:700px){.groups .content,.groups .lists{grid-template-columns:minmax(0,1fr)}}
    </style>
    <div class="caption"><h2>趨勢點位群組</h2><button data-op="close">關閉</button></div>
    <div class="content"><div class="names"></div><form autocomplete="off"></form></div>`;
    document.body.append(dialog);
    const names = dialog.querySelector('.names'), form = dialog.querySelector('form');
    const button = (text, onclick, className = '') => make('button', { type: 'button', textContent: text, onclick, className });
    let context, list = [], current = 0, before = '', search = '';
    function render(message = '') {
        names.replaceChildren(...list.map((g, i) => { const b = button(g.name || '未命名', () => { current = i; render() }); b.setAttribute('aria-pressed', i === current); return b }),
            button('新增群組', () => { const used = new Set(list.map(g => g.id)); let n = 1; while (used.has('g' + n)) n++; list.push({ id: 'g' + n, name: '群組 ' + n, points: [] }); current = list.length - 1; render() }, 'new'));
        const g = list[current], out = make('output', { role: 'status', textContent: message }), save = make('button', { className: 'primary', textContent: '儲存群組' }), foot = make('div', { className: 'line' }, save, out);
        form.onsubmit = async e => {
            e.preventDefault();
            const seen = new Set();
            for (const [i, x] of list.entries()) {
                x.name = x.name.trim();
                const wrong = !x.name || seen.has(x.name) ? '群組名稱不可空白或重複' : !x.points.length ? '「' + x.name + '」至少要有一個點位' : '';
                if (wrong) { current = i; return render(wrong) }
                seen.add(x.name);
            }
            save.disabled = true;
            try { list = structuredClone(await context.save(structuredClone(list), JSON.parse(before))); before = JSON.stringify(list); current = Math.min(current, Math.max(0, list.length - 1)); render('已儲存，使用這些群組的趨勢圖已更新') } catch (err) { out.textContent = err.message } finally { save.disabled = false }
        };
        if (!g) return form.replaceChildren(make('p', { textContent: '建立群組後，可以把整個群組拖到趨勢圖上。' }), foot);
        const name = make('input', { value: g.name, maxLength: 30, oninput: () => { g.name = name.value; names.children[current].textContent = name.value || '未命名' } });
        name.setAttribute('aria-label', '群組名稱');
        const label = new Map(context.points), filter = make('input', { type: 'search', value: search, placeholder: '搜尋點位', oninput: () => { search = filter.value; fill() } });
        const all = make('div'), mine = make('div');
        function fill() {
            all.replaceChildren(make('p', { textContent: '可用點位，按一下加入' }), ...context.points.filter(([id, text]) => !g.points.includes(id) && (id + text).toLowerCase().includes(search.toLowerCase())).map(([id, text]) => { const b = button(text, () => { g.points.push(id); fill() }); b.disabled = g.points.length >= 8; return b }));
            mine.replaceChildren(make('p', { textContent: '群組內的點位（' + g.points.length + ' / 8），按一下移除' }), ...g.points.map((id, i) => button((i + 1) + '. ' + (label.get(id) || id + '（不存在）'), () => { g.points.splice(i, 1); fill() })));
        }
        fill();
        form.replaceChildren(make('div', { className: 'line' }, name, filter, button('刪除群組', () => { if (confirm('刪除群組「' + g.name + '」？使用它的趨勢圖會變成沒有點位。')) { list.splice(current, 1); current = Math.max(0, current - 1); render('按「儲存群組」後生效') } }, 'remove')), make('div', { className: 'lists' }, all, mine), foot);
    }
    const close = () => JSON.stringify(list) === before || confirm('群組有未儲存的變更。確定關閉？');
    dialog.querySelector('[data-op=close]').onclick = () => { if (close()) dialog.close() };
    dialog.oncancel = e => { if (!close()) e.preventDefault() };
    window.openGroups = c => { context = c; list = structuredClone(c.groups); before = JSON.stringify(list); current = Math.min(current, Math.max(0, list.length - 1)); render(); dialog.showModal() };
})();
