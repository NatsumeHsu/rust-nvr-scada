// What a mouse event on a graphic does: a command of the mimic, a function of
// the browser, or a program in the program folder of the server.
window.Actions = (() => {
    'use strict';
    const EVENTS = { click: '點選', dblclick: '雙擊', down: '按下', up: '放開', enter: '移入', leave: '移出' };
    const COMMANDS = {
        page: '前往頁面', home: '回到首頁', previous: '上一頁', next: '下一頁', details: '顯示點位資訊', trend: '開啟歷史趨勢', log: '開啟警報與事件',
        recordings: '開啟錄影回放', ack: '確認點位的警報', fullscreen: '切換全螢幕', theme: '切換深色與淺色'
    };
    const KINDS = { '': '（無）', command: '圖控命令', script: '自訂前端函式', program: '後端程式' };
    const make = (tag, props = {}, ...children) => { const el = Object.assign(document.createElement(tag), props); el.append(...children); return el };
    const Code = Object.getPrototypeOf(async () => { }).constructor;
    const compile = code => new Code('event', 'widget', 'points', 'app', code);

    function describe(action, pages) {
        if (!action) return '';
        if (action.do === 'script') return '前端函式';
        if (action.do === 'program') return '程式：' + action.program;
        return COMMANDS[action.command] + (action.command === 'page' ? '：' + (pages.find(p => p.id === action.target)?.page.title || '（不存在）') : '');
    }

    const dialog = make('dialog', { className: 'window actions' });
    dialog.innerHTML = `
    <style>
    .actions{width:min(640px,94vw)}
    .actions form{display:grid;gap:12px}
    .actions label{display:grid;gap:5px}
    .actions textarea{width:100%;box-sizing:border-box;padding:9px 11px;border:1px solid var(--line);border-radius:9px;background:var(--raise);color:var(--ink);font:13px/1.5 Consolas,monospace;resize:vertical}
    .actions p{margin:0;color:var(--muted);font-size:13px;line-height:1.6;white-space:pre-line}
    .actions code{color:var(--ink)}
    .actions .line{display:flex;gap:10px;align-items:center}
    </style>
    <div class="caption"><h2></h2><button data-op="close">關閉</button></div><div class="content"><form autocomplete="off"></form></div>`;
    document.body.append(dialog);
    const form = dialog.querySelector('form'), heading = dialog.querySelector('h2');
    dialog.querySelector('[data-op=close]').onclick = () => dialog.close();
    const field = (title, control) => make('label', {}, title, control);
    const select = (pairs, value) => { const el = make('select', {}, ...pairs.map(([v, t]) => new Option(t, v))); el.value = value ?? ''; if (el.selectedIndex < 0) el.selectedIndex = 0; return el };

    // programs asks the server, because only it knows its folder.
    function edit({ title, on, action, pages, cameras, programs, save }) {
        heading.textContent = EVENTS[on] + '　' + title;
        const kind = select(Object.entries(KINDS), action?.do), box = make('div', { className: 'parts', style: 'display:grid;gap:12px' }), out = make('output', { role: 'status' });
        let collect = () => null;
        const question = () => make('input', { value: action?.confirm || '', maxLength: 200, placeholder: '留空不詢問' });
        const asked = el => el.value.trim() ? { confirm: el.value.trim() } : {};
        const PARTS = {
            '': () => { box.replaceChildren(); collect = () => null },
            command() {
                const command = select(Object.entries(COMMANDS), action?.command), place = make('div'), ask = question(); let target;
                command.onchange = () => {
                    const list = command.value === 'page' ? pages.map(p => [p.id, p.page.title]) : command.value === 'recordings' ? cameras : null;
                    target = list && select(list, action?.target); place.replaceChildren(...(list ? [field(command.value === 'page' ? '頁面' : '攝影機', target)] : []));
                };
                command.onchange(); box.replaceChildren(field('命令', command), place, field('執行前詢問', ask));
                collect = () => {
                    if (target && !target.value) throw Error('請選擇目標');
                    return { do: 'command', command: command.value, ...(target ? { target: target.value } : {}), ...asked(ask) };
                };
            },
            script() {
                const code = make('textarea', { value: action?.code || '', rows: 10, maxLength: 10000, spellcheck: false, placeholder: "app.message('目前值 ' + points[0].value)" }), ask = question();
                box.replaceChildren(field('函式內容（JavaScript）', code), make('p', { textContent: '可使用的參數：\nevent 滑鼠事件　widget 圖元設定　points 綁定的點位，每筆有 id、name、value、quality\napp.open(頁面 ID)　app.value(\'PLC/點位\')　app.command(命令, 目標)　app.message(文字)\napp.set(\'par/參數 ID\', 值) 修改參數，需要操作員權限\n函式在檢視者的瀏覽器執行，使用檢視者的權限。' }), field('執行前詢問', ask));
                collect = () => {
                    if (!code.value.trim()) throw Error('請輸入函式內容');
                    try { compile(code.value) } catch (err) { throw Error('語法錯誤：' + err.message) }
                    return { do: 'script', code: code.value, ...asked(ask) };
                };
            },
            program() {
                const file = select(action?.program ? [[action.program, action.program]] : [], action?.program), args = make('textarea', { value: (action?.args || []).join('\n'), rows: 4, spellcheck: false, placeholder: '每行一個參數，可留空' }), where = make('p', { textContent: '載入中…' }), ask = question();
                box.replaceChildren(field('程式', file), field('參數', args), field('執行前詢問', ask), where);
                programs().then(({ folder, files }) => {
                    const wanted = file.value || action?.program, all = [...files.map(f => [f, f]), ...(wanted && !files.includes(wanted) ? [[wanted, wanted + '（不存在）']] : [])];
                    file.replaceChildren(...all.map(([v, t]) => new Option(t, v))); if (wanted) file.value = wanted;
                    where.textContent = (files.length ? '' : '資料夾內沒有可執行的程式。\n') + '程式資料夾：' + folder + '\n可使用 exe、bat、cmd、ps1。程式在主機上以服務的帳號執行，最長 60 秒；管理員與操作員可以觸發，每次執行都會留下紀錄。';
                }, err => { where.textContent = err.message });
                collect = () => {
                    if (!file.value) throw Error('請選擇程式');
                    const list = args.value.split('\n').map(a => a.trim()).filter(Boolean);
                    if (list.length > 20) throw Error('參數最多 20 個');
                    return { do: 'program', program: file.value, ...(list.length ? { args: list } : {}), ...asked(ask) };
                };
            }
        };
        kind.onchange = () => { out.textContent = ''; PARTS[kind.value]() };
        form.replaceChildren(field('執行', kind), box, make('div', { className: 'line' }, make('button', { className: 'primary', textContent: '確定' }), out));
        form.onsubmit = e => {
            e.preventDefault();
            try { const next = collect(); save(next && { on, ...next }); dialog.close() } catch (err) { out.textContent = err.message }
        };
        kind.onchange(); dialog.showModal();
    }

    // Runs the actions of the graphics on a board. app knows the page and its data.
    function listen(board, { active, find, run, plain, change }) {
        const key = e => e.target.closest?.('[data-key]')?.dataset.key || '';
        let held = '', last = {}, over = '', single, settle;
        const fire = (name, k, e) => { const w = k && find(k), action = w?.actions?.find(a => a.on === name); if (action) run(w, action, e); return !!action };
        // A graphic may be drawn again between pressing and releasing, so the key counts and not the element.
        board.addEventListener('pointerdown', e => { if (!active() || e.button) return; held = key(e); change(held); fire('down', held, e) });
        board.addEventListener('pointerup', e => {
            if (!active() || e.button) return;
            const k = key(e), was = held, same = k === was; held = ''; change(was);
            fire('up', k, e);
            if (!same) return;
            const click = () => { if (active() && !fire('click', k, e)) plain(k) }, two = k && find(k)?.actions?.some(a => a.on === 'dblclick');
            if (!two) return click();
            // With a double click of its own, a single one waits until it is clear that no second follows.
            clearTimeout(single);
            if (last.k === k && e.timeStamp - last.at < 400) { last = {}; fire('dblclick', k, e) } else { last = { k, at: e.timeStamp }; single = setTimeout(click, 400) }
        });
        board.addEventListener('pointercancel', () => { const was = held; held = ''; change(was) });
        const enter = (k, e) => { if (k === over) return; const old = over; over = k; if (!k) held = ''; change(old); change(k); fire('leave', old, e); fire('enter', k, e) };
        // Drawing a graphic again moves the mouse out and in, so look again once it is in place.
        const later = e => { clearTimeout(settle); settle = setTimeout(() => { const at = document.elementFromPoint(e.clientX, e.clientY); if (active()) enter(board.contains(at) && at.closest('[data-key]')?.dataset.key || '', e) }, 30) };
        board.addEventListener('pointerover', e => { if (active()) later(e) });
        board.addEventListener('pointerleave', e => { if (active()) later(e) });
        return { reset() { clearTimeout(single); clearTimeout(settle); held = over = ''; last = {} }, on: k => !!k && k === over, pressed: k => !!k && k === held && k === over };
    }
    return { EVENTS, describe, edit, listen, compile };
})();
