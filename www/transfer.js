// Export and import of every setting as CSV. An import is always shown first.
window.enableTransfer = () => {
    'use strict';
    const SECTIONS = {
        general: '保存與一般設定', cameras: '攝影機', plcs: 'PLC', tags: '點位與門檻警報', variables: '變數', parameters: '參數', events: '事件規則', templates: '事件模板', template_events: '事件模板的事件', uses: '點位套用的事件模板', styles: '共用樣式與套用條件',
        groups: '點位群組', pages: '圖控頁面', widgets: '圖控圖元', images: '圖片庫', users: '帳號'
    };
    const make = (tag, props = {}, ...children) => { const el = Object.assign(document.createElement(tag), props); el.append(...children); return el };
    const open = make('button', { textContent: '匯入／匯出' });
    document.getElementById('adminNav').append(open);
    const dialog = make('dialog', { className: 'window transfer' });
    dialog.innerHTML = `
    <style>
    .transfer{width:min(820px,95vw)}
    .transfer .content{display:grid;gap:14px}
    .transfer section{display:grid;gap:11px}
    .transfer section+section{border-top:1px solid var(--line);padding-top:16px}
    .transfer .picks{display:grid;grid-template-columns:repeat(auto-fill,minmax(190px,1fr));gap:8px}
    .transfer .picks label,.transfer .tick{display:flex;gap:8px;align-items:center;color:var(--ink)}
    .transfer .line{display:flex;flex-wrap:wrap;gap:10px;align-items:center}
    .transfer p{margin:0;color:var(--muted);font-size:13px;line-height:1.6}
    .transfer .result{max-height:38vh;overflow:auto;display:grid;gap:10px}
    .transfer td small{display:block;white-space:normal;max-width:330px}
    .transfer ul{margin:0;padding-left:20px;line-height:1.7}
    .transfer .bad{color:var(--alarm)}
    </style>
    <div class="caption"><h2>設定匯入與匯出（CSV）</h2><button data-op="close">關閉</button></div>
    <div class="content">
    <section><h3>匯出</h3><div class="picks"></div>
    <div class="line"><button data-op="export" class="primary">匯出 CSV</button><button data-op="all">全選</button><button data-op="none">全不選</button></div>
    <p>所選項目會存成同一個檔案，可用 Excel 編輯。檔案不含攝影機密碼與帳號密碼，攝影機網址中的帳密也會移除。</p></section>
    <section><h3>匯入</h3>
    <div class="line"><input type="file" accept=".csv,text/csv" multiple aria-label="選擇 CSV 檔案"></div>
    <label class="tick"><input type="checkbox" data-op="remove">同時刪除檔案中沒有的項目（只影響檔案內有的類別，不刪除帳號）</label>
    <div class="result"></div>
    <div class="line"><button data-op="import" class="primary" hidden>確定匯入</button><output role="status"></output></div></section></div>`;
    document.body.append(dialog);
    const find = name => dialog.querySelector('[data-op=' + name + ']'), picks = dialog.querySelector('.picks'), file = dialog.querySelector('input[type=file]');
    const result = dialog.querySelector('.result'), out = dialog.querySelector('output'), apply = find('import'), remove = find('remove');
    for (const [name, title] of Object.entries(SECTIONS)) picks.append(make('label', {}, make('input', { type: 'checkbox', value: name, checked: name !== 'images' }), title));
    const boxes = [...picks.querySelectorAll('input')];
    find('all').onclick = () => boxes.forEach(b => { b.checked = true });
    find('none').onclick = () => boxes.forEach(b => { b.checked = false });
    let text = '', state = '', reload = false, turn = 0;

    async function api(query, body) {
        const r = await fetch('/api/settings/csv?' + new URLSearchParams(query), { method: body === undefined ? 'GET' : 'POST', body, cache: 'no-store', headers: { Authorization: 'Bearer ' + window.sessionKey, ...(body === undefined ? {} : { 'Content-Type': 'text/plain; charset=utf-8' }) } });
        if (r.status === 401) window.signInAgain('登入已到期，請重新登入');
        if (!r.ok) throw Object.assign(Error(r.status === 413 ? '檔案過大，上限 64 MB' : '處理失敗'), { problems: (await r.json().catch(() => ({}))).problems });
        return r;
    }
    function fail(err) {
        apply.hidden = true; out.textContent = '';
        result.replaceChildren(make('p', { className: 'bad', textContent: '沒有匯入，請修正後再選擇檔案：' }), make('ul', { className: 'bad' }, ...(err.problems || [err.message]).map(t => make('li', { textContent: t }))));
    }
    find('export').onclick = async () => {
        const sections = boxes.filter(b => b.checked).map(b => b.value).join(',');
        if (!sections) { out.textContent = '請至少選擇一個項目'; return }
        try {
            const blob = await (await api({ sections })).blob(), now = new Date(), two = n => String(n).padStart(2, '0');
            const link = make('a', { href: URL.createObjectURL(blob), download: 'nvr-scada-' + now.getFullYear() + two(now.getMonth() + 1) + two(now.getDate()) + '-' + two(now.getHours()) + two(now.getMinutes()) + '.csv' });
            link.click(); setTimeout(() => URL.revokeObjectURL(link.href), 10000); out.textContent = '已匯出';
        } catch (err) { fail(err) }
    };
    // Excel saves as UTF-8, UTF-16 or the local code page, depending on the chosen format.
    async function decode(f) {
        const data = new Uint8Array(await f.arrayBuffer());
        if (data[0] === 0xff && data[1] === 0xfe) return new TextDecoder('utf-16le').decode(data);
        try { return new TextDecoder('utf-8', { fatal: true }).decode(data) } catch { return new TextDecoder('big5').decode(data) }
    }
    const part = p => p.count ? make('td', {}, String(p.count), make('small', { textContent: p.names.slice(0, 8).join('、') + (p.count > 8 ? '…' : '') })) : make('td', { textContent: '—' });
    function show({ saved, sections, notes, devices }) {
        const table = make('table', { className: 'grid' });
        table.append(make('tr', {}, ...['項目', '新增', '修改', '刪除', '不變'].map(t => make('th', { textContent: t }))), ...sections.map(s => make('tr', {}, make('td', { textContent: s.title + (s.moved ? '（順序改變）' : '') + (s.passwords ? '（' + s.passwords + ' 個新密碼）' : '') }), part(s.added), part(s.changed), part(s.removed), make('td', { textContent: s.same }))));
        result.replaceChildren(table, ...(notes.length ? [make('ul', {}, ...notes.map(t => make('li', { textContent: t })))] : []), ...(devices && !saved ? [make('p', { textContent: '設備設定會在匯入後立即套用，只有連線有變更的設備會重新連線。' })] : []));
        return sections.some(s => s.moved || s.passwords || s.added.count || s.changed.count || s.removed.count);
    }
    async function preview() {
        const mine = ++turn;
        apply.hidden = true; result.replaceChildren(); if (!text) return;
        out.textContent = '檢查中…';
        try {
            const plan = await (await api({ remove: remove.checked }, text)).json();
            if (mine !== turn) return;
            state = plan.state; apply.hidden = !show(plan);
            out.textContent = apply.hidden ? '檔案與目前設定相同，不需要匯入' : '以上是預覽，尚未寫入';
            apply.dataset.removes = plan.sections.reduce((n, s) => n + s.removed.count, 0);
        } catch (err) { if (mine === turn) fail(err) }
    }
    file.onchange = async () => {
        try { text = (await Promise.all([...file.files].map(decode))).map(t => t.replace(/^\ufeff/, '')).join('\n') } catch { return fail(Error('無法讀取檔案')) }
        preview();
    };
    remove.onchange = preview;
    apply.onclick = async () => {
        const removes = Number(apply.dataset.removes);
        if (removes && !confirm('會刪除 ' + removes + ' 個項目，無法復原。確定匯入？')) return;
        apply.disabled = true;
        try {
            out.textContent = '正在匯入並套用…';
            const done = await (await api({ remove: remove.checked, state }, text)).json();
            show(done); apply.hidden = true; text = file.value = ''; reload ||= done.reload;
            out.textContent = (done.applying ? '已匯入，正在套用設備設定。' : done.problem ? '已匯入，但設備設定無法套用：' + done.problem + '。' : done.devices ? '已匯入並套用。' : '已匯入。') + (!done.reload ? '' : window.unsavedWork() ? '你還有未儲存的圖控變更，儲存時會與匯入的內容合併。' : '關閉視窗後會重新載入畫面。');
        } catch (err) { fail(err) } finally { apply.disabled = false }
    };
    open.onclick = () => { text = file.value = ''; out.textContent = ''; result.replaceChildren(); apply.hidden = true; dialog.showModal() };
    find('close').onclick = () => dialog.close();
    // Unsaved drawings stay on the page. Saving them joins both.
    dialog.onclose = () => { if (reload && !window.unsavedWork()) location.reload() };
};
