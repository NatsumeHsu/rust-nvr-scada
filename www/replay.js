(() => {
    'use strict';
    const $ = id => document.getElementById(id);
    const { value, level, quality, stamp, draw, show, look, normalize, starter, pointsOf, alarmOf, usePictures, asAddress } = window.Mimic;
    const cache = new Map();
    let page;
    const clock = t => new Date(t).toLocaleTimeString('zh-TW', { hour12: false }) + '.' + Math.floor(t % 1000 / 100);
    const ref = a => a.device + '/' + a.tag;
    const forced = new URLSearchParams(location.search).has('h264');
    const native265 = !forced && !!document.createElement('video').canPlayType('video/mp4; codecs="hvc1.1.6.L93.B0"');
    let key = '', data, clips = [], items = [], points = new Map(), names = {}, cameras = {};
    // t is the UTC time shown by the picture, the values and the mimic alike.
    let t = 0, playing = false, last = 0, delay = 0, opened = 0, refreshing;
    const loaded = new Map();

    async function api(path, body) {
        const headers = { 'Content-Type': 'application/json' };
        if (key) headers.Authorization = 'Bearer ' + key;
        const r = await fetch(path, { headers, method: body ? 'POST' : 'GET', body: body && JSON.stringify(body), cache: 'no-store' });
        if (r.status === 401 && key) { sessionStorage.removeItem('session'); location.reload() }
        if (!r.ok) throw Error(({ 400: '帳號或密碼格式不正確', 401: '帳號或密碼錯誤', 404: '找不到資料', 413: '這段時間的資料過多', 429: '嘗試次數過多，請稍後再試', 503: '資料或轉檔暫時無法使用' })[r.status] || '請求失敗 ' + r.status);
        return r;
    }

    /* Values */
    function sampleAt(p, time) {
        let low = 0, high = p.samples.length;
        while (low < high) { const mid = low + high >> 1; if (p.samples[mid][0] <= time) low = mid + 1; else high = mid }
        return p.samples[low - 1];
    }
    function stateAt(p, time) {
        const s = sampleAt(p, time);
        if (!s || time - s[0] > p.hold_ms) return { quality: '無資料', value: null };
        return s[1] === null ? { quality: 'Bad', value: null } : { quality: 'Good', value: s[1] };
    }
    function drawBoard() {
        const alarms = new Map();
        for (const a of data.alarms) if (!a.record && a.raised_ms <= t && !(a.cleared_ms <= t && a.cleared_ms)) alarms.set(ref(a), alarms.get(ref(a)) || !(a.ack_ms && a.ack_ms <= t));
        const board = $('diagram');
        const state = id => points.has(id) ? stateAt(points.get(id), t) : undefined;
        show(board, page, items, items.map(w => {
            const bound = pointsOf(w);
            return draw(w, bound.map(state), { name: w.type === 'video' ? id => cameras[id] || id || '影像' : '', cache, title: bound.map(id => { const p = points.get(id); return p ? p.plc + ' / ' + p.tag : id }).join('、'), unack: alarmOf(w, alarms), focused: bound.includes($('point').value), look: look(data.styles.find(s => s.id === w.style), w.id, state, id => alarms.has(id)) });
        }));
    }
    function drawChart() {
        const p = points.get($('point').value), x = time => (time - data.from) / (data.to - data.from) * 1000;
        const numbers = p.samples.map(s => s[1]).filter(v => ['number', 'boolean'].includes(typeof v)).map(Number);
        const low = Math.min(...numbers), high = Math.max(...numbers), y = v => high === low ? 65 : 120 - 110 * (Number(v) - low) / (high - low);
        let d = '';
        p.samples.forEach((s, i) => {
            if (!['number', 'boolean'].includes(typeof s[1])) return;
            const next = p.samples[i + 1], limit = Math.min(s[0] + p.hold_ms, data.to, data.now), end = next ? Math.min(next[0], limit) : limit;
            const joined = next && next[0] <= limit && typeof next[1] === typeof s[1];
            d += 'M' + x(Math.max(s[0], data.from)) + ' ' + y(s[1]) + 'H' + x(end) + (joined ? 'V' + y(next[1]) : '');
        });
        $('chart').firstElementChild.setAttribute('d', d);
        $('high').textContent = numbers.length ? value(high) : '沒有可繪製的資料'; $('low').textContent = numbers.length && low !== high ? value(low) : '';
    }

    /* Video */
    const clipAt = time => clips.find(c => c.start_utc_ms <= time && time < c.end_utc_ms);
    function load(c, convert = c.codec === 'h265' && !native265) {
        let m = loaded.get(c.id);
        if (m) return m;
        const video = document.createElement('video');
        m = { video, convert, base: convert ? Math.max(c.start_utc_ms, data.from) : c.start_utc_ms, abort: new AbortController(), state: convert ? '影片轉檔中…' : '載入影片…' };
        loaded.set(c.id, m);
        video.muted = video.playsInline = true; video.preload = 'auto';
        $('screen').prepend(video);
        video.onloadeddata = () => { m.state = ''; place(c, m); render() };
        video.onerror = () => {
            if (loaded.get(c.id) !== m) return;
            if (c.codec === 'h265' && !convert) { unload(c.id); load(c, true) } else m.state = '影片無法播放';
            render();
        };
        const path = convert ? '/api/events/' + data.event.id + '/clips/' + c.id : '/api/recordings/' + c.id;
        fetch(path, { headers: { Authorization: 'Bearer ' + key }, signal: m.abort.signal })
            .then(r => { if (!r.ok) throw Error(r.status); return r.blob() })
            .then(blob => { if (loaded.get(c.id) === m) video.src = m.url = URL.createObjectURL(blob) })
            .catch(() => { if (!m.abort.signal.aborted) { m.state = '影片讀取失敗'; m.failed = true; render() } });
        return m;
    }
    function unload(id) {
        const m = loaded.get(id);
        loaded.delete(id); m.abort.abort(); m.video.onerror = null; m.video.remove();
        if (m.url) URL.revokeObjectURL(m.url);
    }
    function place(c, m) { m.video.currentTime = Math.max(0, (t + delay - m.base) / 1000) }
    // Keep only the clip in use and the one after it.
    function current() {
        const c = clipAt(t + delay), i = clips.indexOf(c), keep = c ? [c, clips[i + 1]].filter(Boolean) : clips.filter(x => x.start_utc_ms > t + delay).slice(0, 1);
        for (const id of [...loaded.keys()]) if (!keep.some(k => k.id === id)) unload(id);
        keep.forEach(k => load(k));
        const m = c && loaded.get(c.id);
        for (const other of loaded.values()) {
            other.video.classList.toggle('shown', other === m);
            if (other !== m) other.video.pause();
        }
        return [c, m];
    }

    /* Clock: the video leads while it can play, a timer carries on through gaps. */
    function tick() {
        const now = performance.now(), passed = Math.min(now - last, 1500); last = now;
        if (!data || !playing) return;
        const [c, m] = current();
        if (m && !m.state) {
            m.video.playbackRate = Number($('rate').value);
            if (m.video.paused && !m.video.ended) { if (!m.started) { m.started = true; place(c, m) } m.video.play().catch(() => { }) }
            const media = m.base + m.video.currentTime * 1000;
            t = m.video.ended || media >= c.end_utc_ms - 5 ? c.end_utc_ms - delay : media - delay;
        } else if (!m || m.failed || m.video.error) t += passed * Number($('rate').value);
        if (t >= Math.min(data.to, data.now)) { t = Math.min(data.to, data.now); run(false) }
        render();
    }
    function run(on) {
        if (on && t >= data.to - 50) seek(data.from);
        playing = on; last = performance.now();
        $('play').textContent = on ? '暫停' : '播放';
        if (!on) for (const m of loaded.values()) { m.video.pause(); m.started = false }
    }
    function seek(time) {
        t = Math.max(data.from, Math.min(data.to, time));
        const [c, m] = current();
        if (m && !m.state) place(c, m);
        render();
    }
    let drawn = 0;
    function render() {
        const [c, m] = current(), percent = (t - data.from) / (data.to - data.from) * 100;
        const waiting = data.pending && !clips.some(x => x.end_utc_ms > t + delay);
        const text = m ? m.state : !data.event.camera_id ? '此事件沒有關聯攝影機' : waiting ? '影片尚未完成，完成後自動載入' : '此時段沒有錄影';
        $('notice').textContent = text; $('notice').hidden = !text;
        $('source').textContent = c ? c.codec.toUpperCase() + (m.convert ? ' 轉為 H.264' : '') : '';
        $('now').textContent = clock(t); $('head-line').style.left = percent + '%';
        $('timeline').setAttribute('aria-valuenow', Math.round(t)); $('timeline').setAttribute('aria-valuetext', clock(t));
        const s = stateAt(points.get($('point').value), t);
        $('reading').textContent = s.quality === 'Good' ? value(s.value) : quality(s.quality);
        const now = performance.now();
        if (!playing || now - drawn > 100) { drawn = now; drawBoard() }
    }

    /* Loading */
    async function open(id, keepTime) {
        const turn = ++opened; clearTimeout(refreshing);
        try {
            const sent = Date.now();
            const [next, video] = await Promise.all([api('/api/scada/alarms/' + id + '/replay').then(r => r.json()), api('/api/events/' + id + '/recordings').then(r => r.json())]);
            if (turn !== opened) return;
            if (!keepTime) { if (data) run(false); [...loaded.keys()].forEach(unload) }
            data = next; clips = video; data.now = data.pending ? sent : data.to;
            points = new Map(data.points.map(p => [p.id, p]));
            const a = data.event, pages = normalize(data.layout), drawn = pages.find(p => p.items.some(w => pointsOf(w).includes(ref(a)))) || pages[0], saved = drawn.items;
            items = saved.length ? saved : starter(data.points.slice(0, 20).map(p => [p.id, p.tag])).map((w, i) => ({ ...w, key: 'text' + (i + 1) }));
            cache.clear();
            // Without a saved mimic, zoom to the few cards there are.
            const rows = Math.ceil(items.length / 5), cols = Math.min(5, items.length);
            page = saved.length ? drawn.page : { width: 35 + cols * 230, height: 30 + rows * 140 };
            $('boardNote').textContent = saved.length ? '使用目前的圖控配置' : '尚無圖控配置，顯示相關點位';
            const choice = keepTime ? $('point').value : ref(a);
            $('point').replaceChildren(...data.points.map(p => new Option(p.plc + ' / ' + p.tag, p.id))); $('point').value = choice;
            $('cameraName').textContent = a.camera_id ? cameras[a.camera_id] || a.camera_id : '影像';
            $('summary').textContent = level(a.level) + ' · 觸發值 ' + value(a.raised_value);
            $('start').textContent = stamp(data.from); $('end').textContent = stamp(data.to);
            const left = time => Math.max(0, Math.min(100, (time - data.from) / (data.to - data.from) * 100)) + '%';
            $('marks').replaceChildren(...[['raised_ms', '觸發', ''], ['ack_ms', '確認', 'ack'], ['cleared_ms', '恢復', 'ok']].filter(([f]) => a[f] >= data.from && a[f] <= data.to).map(([f, text, cls]) => {
                const i = document.createElement('i'), label = document.createElement('span');
                i.className = cls; i.style.left = left(a[f]); label.textContent = text; i.append(label); return i;
            }));
            $('lane').replaceChildren(...clips.map(c => { const i = document.createElement('i'); i.style.left = left(c.start_utc_ms); i.style.right = 'calc(100% - ' + left(c.end_utc_ms) + ')'; return i }));
            $('timeline').setAttribute('aria-valuemin', data.from); $('timeline').setAttribute('aria-valuemax', data.to);
            $('player').hidden = false;
            if (!keepTime) { delay = Number(localStorage.getItem('video-delay-' + a.camera_id)) || 0; $('delay').value = delay }
            drawChart();
            keepTime ? render() : seek(a.raised_ms - 10000);
            if (data.pending) refreshing = setTimeout(() => open(id, true), 3000);
        } catch (e) {
            if (turn !== opened) return;
            $('notice').hidden = false; $('notice').textContent = e.message;
            if (keepTime) refreshing = setTimeout(() => open(id, true), 3000);
        }
    }

    $('play').onclick = () => run(!playing);
    $('back').onclick = () => seek(t - 1000);
    $('next').onclick = () => seek(t + 1000);
    $('jump').onclick = () => seek(data.event.raised_ms);
    $('point').onchange = () => { drawChart(); render() };
    $('event').onchange = () => { history.replaceState(null, '', '?event=' + $('event').value + (forced ? '&h264' : '')); open($('event').value) };
    $('delay').onchange = () => { const at = t; delay = Number($('delay').value) || 0; localStorage.setItem('video-delay-' + data.event.camera_id, delay); seek(at) };
    const line = $('timeline');
    const point = e => { const box = line.getBoundingClientRect(); seek(data.from + (data.to - data.from) * (e.clientX - box.left) / box.width) };
    line.onpointerdown = e => { line.setPointerCapture(e.pointerId); point(e) };
    line.onpointermove = e => { if (line.hasPointerCapture(e.pointerId)) point(e) };
    document.onkeydown = e => {
        if (!data || e.target.matches('input, select, button')) return;
        const act = { ' ': () => run(!playing), ArrowLeft: () => seek(t - 1000), ArrowRight: () => seek(t + 1000), Home: () => seek(data.from), End: () => seek(data.to) }[e.key];
        if (act) { e.preventDefault(); act() }
    };
    const root = document.documentElement, label = () => { $('theme').textContent = root.dataset.theme === 'light' ? '切換為深色' : '切換為淺色' };
    label();
    // Opened from the mimic, the page goes on with the session of that one.
    const shared = () => { try { return JSON.parse(sessionStorage.getItem('session'))?.token } catch { return '' } };
    $('theme').onclick = () => { root.dataset.theme = root.dataset.theme === 'light' ? 'dark' : 'light'; localStorage.setItem('theme', root.dataset.theme); label() };
    $('welcome').oncancel = e => e.preventDefault();
    key = shared() || '';
    if (key) start().catch(err => { $('notice').textContent = err.message }); else $('welcome').showModal();
    $('signIn').onsubmit = async e => {
        e.preventDefault();
        const form = e.target;
        try {
            key = (await (await api('/api/login', { name: form.elements.username.value, password: form.elements.password.value })).json()).token;
            form.reset(); $('welcome').close();
            await start();
        } catch (err) { form.querySelector('output').textContent = err.message }
    };
    async function start() {
            usePictures(async id => asAddress(await (await api('/api/scada/images/' + id)).blob()), () => { if (data) drawBoard() });
            const [events, labels, cams] = await Promise.all(['/api/scada/alarms', '/api/scada/names', '/api/camera-names'].map(p => api(p).then(r => r.json())));
            names = labels; cameras = cams;
            if (!events.length) { $('notice').textContent = '尚無事件'; return }
            events.sort((a, b) => b.id - a.id);
            const wanted = new URLSearchParams(location.search).get('event');
            const list = events.filter((a, i) => i < 200 || String(a.id) === wanted);
            $('event').replaceChildren(...list.map(a => new Option(stamp(a.raised_ms) + '　' + (names[ref(a)] ? names[ref(a)].plc + ' / ' + names[ref(a)].tag : ref(a)) + '　' + level(a.level), a.id)));
            if (list.some(a => String(a.id) === wanted)) $('event').value = wanted;
            $('event').hidden = false;
            open($('event').value);
    }
    setInterval(tick, 40);
    // Lets a test read the three clocks without guessing from pixels.
    window.replayState = () => { const c = clipAt(t + delay), m = c && loaded.get(c.id); return { t, playing, clip: c?.id, video: m && !m.state ? m.base + m.video.currentTime * 1000 - delay : null, duration: m?.video.duration, reading: $('reading').textContent, notice: $('notice').hidden ? '' : $('notice').textContent } };
})();
