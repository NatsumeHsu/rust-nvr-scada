// Colour and picture controls shared by the property window and the style editor.
window.Pickers = (() => {
    'use strict';
    const { paint, picture, asAddress, usePictures, COLOURS } = window.Mimic;
    const make = (tag, props = {}, ...children) => { const el = Object.assign(document.createElement(tag), props); el.append(...children); return el };

    // Gives a theme colour, #rrggbb, or '' for the default.
    function colour(current, none, change) {
        const own = current.startsWith('#'), list = make('select', {}, new Option(none, ''), ...Object.entries(COLOURS).map(([k, v]) => new Option(v, k)), new Option('自訂…', '#'));
        const free = make('input', { type: 'color', value: own ? current : '#3b82f6', hidden: !own, title: '自訂顏色' }), dot = make('i');
        list.value = own ? '#' : current;
        dot.style.background = paint(current) || 'transparent';
        list.onchange = () => { free.hidden = list.value !== '#'; dot.style.background = paint(list.value === '#' ? free.value : list.value) || 'transparent'; change(list.value === '#' ? free.value : list.value) };
        free.onchange = () => { dot.style.background = free.value; change(free.value) };
        return make('div', { className: 'paint' }, dot, list, free);
    }

    /* Picture library */
    let call, library = [], settle;
    const dialog = make('dialog', { className: 'window images' });
    dialog.innerHTML = `
    <style>
    .images .grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(130px,1fr));gap:10px;max-height:56vh;overflow:auto;padding:2px}
    .images figure{position:relative;margin:0;border:1px solid var(--line);border-radius:12px;overflow:hidden;background:var(--raise)}
    .images figure>button{display:block;width:100%;height:96px;padding:8px;border:0;border-radius:0;background:repeating-conic-gradient(#8883 0 25%,transparent 0 50%) 0/16px 16px}
    .images figure.on{border-color:var(--accent);box-shadow:0 0 0 1px var(--accent)}
    .images img{width:100%;height:100%;object-fit:contain}
    .images figcaption{display:flex;align-items:center;gap:4px;padding:4px 4px 4px 10px;font-size:12px}
    .images figcaption span{flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
    .images figcaption button{min-height:26px;padding:0 8px;font-size:12px;border:0;background:none;color:var(--alarm)}
    .images footer{display:flex;flex-wrap:wrap;gap:10px;align-items:center;margin-top:14px;color:var(--muted);font-size:12px}
    </style>
    <div class="caption"><h2>圖片庫</h2><button data-op="none">不使用圖片</button><button data-op="add" class="primary">上傳圖片</button><button data-op="close">取消</button></div>
    <div class="content"><div class="grid"></div><footer><output role="status"></output><span>PNG、JPG、GIF、WebP 或 SVG，每張最多 2 MB，共 200 張</span></footer></div>
    <input type="file" accept="image/png,image/jpeg,image/gif,image/webp,image/svg+xml" multiple hidden>`;
    document.body.append(dialog);
    const grid = dialog.querySelector('.grid'), file = dialog.querySelector('[type=file]'), note = text => { dialog.querySelector('output').textContent = text };
    const finish = result => { dialog.close(); settle?.(result); settle = null };
    async function load() { library = await (await call('images')).json(); return library }
    function render(current, used) {
        grid.replaceChildren(...library.map(item => {
            const img = make('img', { alt: item.name }), choose = make('button', { type: 'button', title: '使用 ' + item.name, onclick: () => finish(item.id) }, img);
            const wait = () => { const url = picture(item.id); if (url) img.src = url; else if (dialog.open) setTimeout(wait, 200) };
            wait();
            const remove = make('button', { type: 'button', textContent: '刪除', onclick: async () => {
                const n = used(item.id);
                if (!confirm('刪除「' + item.name + '」？' + (n ? '目前有 ' + n + ' 處使用這張圖片，刪除後會消失。' : '') + '無法復原。')) return;
                try { await call('images/' + item.id, { method: 'DELETE' }); await load(); render(current, used); note('已刪除') } catch (err) { note(err.message) }
            } });
            return make('figure', { className: item.id === current ? 'on' : '' }, choose, make('figcaption', {}, make('span', { textContent: item.name, title: item.name }), remove));
        }));
        if (!library.length) grid.append(make('small', { textContent: '尚無圖片，請先上傳' }));
    }
    // Resolves to a picture number, '' for none, or undefined when cancelled.
    async function choose(current, used = () => 0) {
        note(''); dialog.showModal();
        const done = new Promise(r => { settle = r });
        file.onchange = async () => {
            const files = [...file.files]; file.value = '';
            let last;
            for (const f of files) {
                try {
                    if (f.size > 2 * 1024 * 1024) throw Error('超過 2 MB');
                    note('上傳中：' + f.name);
                    last = (await (await call('images?name=' + encodeURIComponent(f.name.slice(0, 100)), { method: 'POST', body: f })).json()).id;
                    note('已上傳 ' + f.name);
                } catch (err) { await load().catch(() => { }); render(current, used); return note(f.name + '：' + err.message) }
            }
            await load(); render(current, used);
            if (files.length === 1 && last) finish(last);
        };
        try { await load(); render(current, used) } catch (err) { note(err.message) }
        return done;
    }
    dialog.querySelector('[data-op=add]').onclick = () => file.click();
    dialog.querySelector('[data-op=none]').onclick = () => finish('');
    dialog.querySelector('[data-op=close]').onclick = () => finish();
    dialog.oncancel = e => { e.preventDefault(); finish() };
    function image(current, used, change) {
        const label = () => current ? library.find(i => i.id === current)?.name || '圖片 ' + current : '（無）';
        const b = make('button', { type: 'button', className: 'pick', textContent: label(), title: '選擇或上傳圖片' });
        b.onclick = async () => { const r = await choose(current, used); if (r !== undefined) { current = r; b.textContent = label(); change(r) } };
        return b;
    }
    // request(path, options) is a signed-in call below /api/scada/.
    function connect(request, repaint) {
        call = async (path, options) => {
            const r = await request(path, options);
            if (!r.ok) throw Error(({ 400: '檔名不正確', 403: '需要管理員權限', 404: '圖片不存在', 409: '圖片庫已滿', 413: '超過 2 MB', 415: '不支援的圖片格式' })[r.status] || '圖片處理失敗');
            return r;
        };
        usePictures(async id => asAddress(await (await call('images/' + id)).blob()), repaint);
        load().catch(() => { });
    }
    return { colour, image, connect };
})();
