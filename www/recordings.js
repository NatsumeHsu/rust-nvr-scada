// Finds and plays recordings of one camera, on the mimic or in a window.
window.createRecordings = (() => {
    'use strict';
    const make = (tag, props = {}, ...children) => { const e = Object.assign(document.createElement(tag), props); e.append(...children); return e };
    const stamp = t => new Date(t).toLocaleString('zh-TW', { hour12: false });
    const local = t => new Date(t - new Date(t).getTimezoneOffset() * 60000).toISOString().slice(0, 16);
    const SPANS = [[1, '1 小時'], [6, '6 小時'], [24, '24 小時']];
    return (root, header, preset) => {
        const camera = make('select', { title: '攝影機' }), start = make('input', { type: 'datetime-local', title: '起始時間' }), span = make('select', { title: '查詢區間' }, ...SPANS.map(([h, t]) => new Option(t, h)));
        const move = (text, title, by) => make('button', { type: 'button', textContent: text, title, onclick: () => { start.value = local(new Date(start.value).getTime() + by * span.value * 3600000); search() } });
        const latest = make('button', { type: 'button', textContent: '最新', onclick: () => { recent(); search() } });
        const video = make('video', { controls: true, muted: true, playsInline: true }), note = make('div', { className: 'none' }), line = make('div', { className: 'track', title: '點選或拖曳到要看的時間，有顏色的部分才有錄影' }), head = make('i', { className: 'head', hidden: true });
        const left = make('small'), now = make('strong'), right = make('small');
        header.append(camera, move('◀', '往前一段', -1), start, span, move('▶', '往後一段', 1), latest);
        root.append(make('div', { className: 'film' }, video, note), line, make('div', { className: 'ends' }, left, now, right));
        let clips = [], from = 0, to = 1, clip, url, turn = 0, query = 0, abort;
        const say = text => { note.textContent = text; note.hidden = !text };
        const recent = () => { start.value = local(Date.now() - span.value * 3600000 + 60000) };
        function fill() {
            const ids = [...new Set([...cameras, ...archived, ...(preset ? [preset] : [])])], keep = camera.value || preset || ids[0] || '';
            camera.replaceChildren(...ids.map(id => new Option(cameraName(id), id))); camera.value = keep;
        }
        function clear() { turn++; abort?.abort(); video.onerror = video.onended = video.onloadedmetadata = video.ontimeupdate = null; video.pause(); video.removeAttribute('src'); video.load(); if (url) URL.revokeObjectURL(url); url = null; clip = null; head.hidden = true; now.textContent = '' }
        const place = t => { head.hidden = false; head.style.left = Math.max(0, Math.min(100, (t - from) / (to - from) * 100)) + '%'; now.textContent = stamp(t) };
        async function search() {
            const n = ++query; clear();
            if (!key) return say('請先連線 NVR');
            if (!camera.value) return say('尚未設定攝影機，也沒有錄影');
            from = new Date(start.value).getTime(); to = from + span.value * 3600000;
            if (!Number.isFinite(from)) return say('請選擇起始時間');
            left.textContent = stamp(from); right.textContent = stamp(to); say('查詢錄影…');
            try {
                const found = await (await api('/api/recordings?from=' + from + '&to=' + to + '&camera=' + encodeURIComponent(camera.value))).json();
                if (n !== query) return;
                clips = found;
                line.replaceChildren(...clips.map(c => { const i = make('i', { title: stamp(c.start_utc_ms) + ' – ' + stamp(c.end_utc_ms) + ' · ' + c.codec.toUpperCase() }); i.style.left = Math.max(0, (c.start_utc_ms - from) / (to - from) * 100) + '%'; i.style.right = Math.max(0, 100 - (c.end_utc_ms - from) / (to - from) * 100) + '%'; return i }), head);
                say(clips.length ? '點選下方時間軸開始播放' : '此時段沒有已完成的錄影');
            } catch (err) { if (n === query) say(err.message) }
        }
        async function play(c, at, convert) {
            clear(); const n = turn; clip = c; place(at); say('載入影片…'); abort = new AbortController();
            convert ??= c.codec === 'h265' && !video.canPlayType('video/mp4; codecs="hvc1.1.6.L93.B0"');
            try {
                const blob = await (await api('/api/recordings/' + c.id + (convert ? '?h264=true' : ''), { signal: abort.signal })).blob();
                if (n !== turn) return;
                video.onloadedmetadata = () => { video.currentTime = Math.max(0, (at - c.start_utc_ms) / 1000); say(''); video.play().catch(() => { }) };
                video.ontimeupdate = () => place(c.start_utc_ms + video.currentTime * 1000);
                video.onerror = () => { if (n !== turn) return; if (c.codec === 'h265' && !convert) play(c, at, true); else say('影片無法播放') };
                video.onended = () => { const next = clips[clips.indexOf(c) + 1]; if (next && next.start_utc_ms - c.end_utc_ms < 1000) play(next, next.start_utc_ms); else say('這一段之後沒有連續的錄影') };
                video.src = url = URL.createObjectURL(blob);
            } catch (err) { if (n === turn) say(err.message) }
        }
        function seek(t) {
            const c = clips.find(c => c.start_utc_ms <= t && t < c.end_utc_ms);
            if (!c) { clear(); place(t); return say('此時間沒有錄影') }
            if (c === clip && url) { say(''); video.currentTime = (t - c.start_utc_ms) / 1000; place(t) } else play(c, t);
        }
        // While dragging only the mark moves; the video follows on release.
        const time = e => { const box = line.getBoundingClientRect(); return from + (to - from) * Math.max(0, Math.min(1, (e.clientX - box.left) / box.width)) };
        line.onpointerdown = e => { line.setPointerCapture(e.pointerId); place(time(e)) };
        line.onpointermove = e => { if (line.hasPointerCapture(e.pointerId)) place(time(e)) };
        line.onpointerup = e => seek(time(e));
        camera.onchange = start.onchange = search; span.onchange = () => { recent(); search() };
        recent(); fill(); setTimeout(search);
        let known = JSON.stringify([cameras, archived]);
        return { close: () => { query++; clear() }, update() { const next = JSON.stringify([cameras, archived]); if (next !== known) { known = next; fill(); search() } } };
    };
})();
