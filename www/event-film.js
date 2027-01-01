// Plays the recording of an event at the time it happened.
window.playEvent = (() => {
    'use strict';
    const LEAD = 3000, { stamp } = window.Mimic;
    const make = (tag, props = {}, ...children) => { const el = Object.assign(document.createElement(tag), props); el.append(...children); return el };
    const video = make('video', { controls: true, muted: true, playsInline: true }), title = make('h2'), note = make('div', { className: 'note' }), time = make('time');
    const jump = make('button', { textContent: '事件發生時刻' }), before = make('button', { textContent: '上一段' }), after = make('button', { textContent: '下一段' }), close = make('button', { textContent: '關閉' });
    const whole = make('button', { textContent: '連同數值與圖控回放', title: '在新分頁開啟，影像、點位數值和圖控畫面顯示同一個時間', onclick: () => window.open('/replay?event=' + event.id, '_blank') });
    const dialog = make('dialog', { className: 'window', id: 'film' });
    const style = make('style', { textContent: '#film{width:min(1000px,96vw)}#film .stage{position:relative;aspect-ratio:16/9;max-height:70vh;width:100%;background:#05080d;border-radius:12px;overflow:hidden}#film .note{position:absolute;inset:0;display:grid;place-items:center;padding:20px;text-align:center;color:#c5cfdf;background:#05080dd9}#film .line{display:flex;flex-wrap:wrap;gap:8px;align-items:center;margin-top:12px}#film time{margin-left:auto;font-weight:600;font-variant-numeric:tabular-nums}' });
    dialog.append(style, make('div', { className: 'caption' }, title, close), make('div', { className: 'content' }, make('div', { className: 'stage' }, video, note), make('div', { className: 'line' }, jump, before, after, whole, time)));
    dialog.addEventListener('pointerdown', e => { if (e.target === dialog) dialog.close() });
    document.body.append(dialog);
    const say = text => { note.textContent = text; note.hidden = !text };
    let event, clips = [], index = -1, base = 0, url, turn = 0, abort, timer;
    function clear() { turn++; abort?.abort(); clearTimeout(timer); video.pause(); video.onerror = null; video.removeAttribute('src'); video.load(); if (url) URL.revokeObjectURL(url); url = null }
    async function load(i, at, convert) {
        clear(); const n = turn, c = clips[i]; index = i;
        before.disabled = !i; after.disabled = i >= clips.length - 1;
        convert ??= c.codec === 'h265' && !video.canPlayType('video/mp4; codecs="hvc1.1.6.L93.B0"');
        base = convert ? Math.max(c.start_utc_ms, event.video_from_ms) : c.start_utc_ms;
        say(convert ? '影片轉檔中…' : '載入影片…'); abort = new AbortController();
        try {
            const blob = await (await api(convert ? '/api/events/' + event.id + '/clips/' + c.id : '/api/recordings/' + c.id, { signal: abort.signal })).blob();
            if (n !== turn) return;
            video.onerror = () => { if (n !== turn) return; if (c.codec === 'h265' && !convert) load(i, at, true); else say('影片無法播放') };
            video.onloadedmetadata = () => { video.currentTime = Math.max(0, (at - base) / 1000); say(''); video.play().catch(() => { }) };
            video.src = url = URL.createObjectURL(blob);
        } catch (err) { if (n === turn) say(err.message) }
    }
    video.ontimeupdate = () => { if (url) time.textContent = stamp(base + video.currentTime * 1000) };
    video.onended = () => { const c = clips[index], next = clips[index + 1]; if (next && next.start_utc_ms - c.end_utc_ms < 1000) load(index + 1, next.start_utc_ms) };
    function start() {
        const at = event.raised_ms, hold = clips.findIndex(c => c.start_utc_ms <= at && at < c.end_utc_ms);
        if (hold < 0) {
            const near = clips.findIndex(c => c.start_utc_ms > at), i = near < 0 ? clips.length - 1 : near;
            title.textContent += '（發生當下沒有錄影，播放最接近的片段）'; return load(i, near < 0 ? clips[i].end_utc_ms - 5000 : clips[i].start_utc_ms);
        }
        // Begin slightly earlier, so the moment itself is not missed.
        const from = at - LEAD, i = clips[hold].start_utc_ms > from && clips[hold - 1]?.end_utc_ms > from ? hold - 1 : hold;
        load(i, Math.max(from, clips[i].start_utc_ms));
    }
    async function find() {
        const n = turn;
        try {
            clips = (await (await api('/api/events/' + event.id + '/recordings')).json());
            if (n !== turn) return;
            // The clip with the event is complete only when its segment is closed.
            const done = clips.some(c => c.end_utc_ms > event.raised_ms), recent = Date.now() < event.raised_ms + 180_000;
            if (!done && recent) { say('影片仍在錄製中，這一段完成後會自動播放'); timer = setTimeout(find, 3000); return }
            if (!clips.length) return say('這個事件沒有錄影，可能是當時攝影機未連線，或錄影尚未開始');
            start();
        } catch (err) { if (n === turn) say(err.message) }
    }
    jump.onclick = () => clips.length && start();
    before.onclick = () => load(index - 1, clips[index - 1].start_utc_ms); after.onclick = () => load(index + 1, clips[index + 1].start_utc_ms);
    close.onclick = () => dialog.close(); dialog.onclose = clear;
    return (a, name) => {
        if (!key) throw Error('請先連線 NVR');
        clear(); event = a; clips = []; before.disabled = after.disabled = true; time.textContent = '';
        title.textContent = name + '　' + stamp(a.raised_ms); say('查詢錄影…'); dialog.showModal(); find();
    };
})();
