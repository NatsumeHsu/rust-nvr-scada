// Live pictures for the video graphics of the running mimic.
window.videoLayer = (() => {
    'use strict';
    const layer = $('videoLayer'), board = $('diagram'), boxes = new Map();
    let want = [];
    function start(tile, w, group, wait = 3000) {
        const id = w.video.camera, label = tile.querySelector('span');
        connect(id, tile.querySelector('video'), group, text => {
            const live = text === '即時';
            label.textContent = cameraName(id) + (live ? '' : ' · ' + text);
            label.hidden = live && !!w.video.bare;
            if (live) wait = 3000;
        }, () => setTimeout(() => { if (!group.closed) start(tile, w, group, Math.min(wait * 2, 30000)) }, wait));
    }
    function build(w) {
        const tile = document.createElement('div'), group = viewers(), id = w.video.camera;
        const video = document.createElement('video'), label = document.createElement('span');
        tile.className = 'videoBox tile'; tile.style.borderRadius = (w.video.radius ?? 8) + 'px';
        video.muted = video.autoplay = video.playsInline = true; video.style.objectFit = w.video.fit || 'contain';
        tile.append(video, label); layer.append(tile);
        if (!id) { label.textContent = '未選擇攝影機'; return { box: tile, group } }
        if (!cameras.includes(id)) { label.textContent = cameraName(id) + ' · 攝影機不存在'; return { box: tile, group } }
        const bar = document.createElement('div'), large = document.createElement('button'), record = document.createElement('button');
        bar.className = 'tools'; large.textContent = '放大'; record.textContent = '錄影';
        large.onclick = () => document.fullscreenElement === tile ? document.exitFullscreen() : tile.requestFullscreen();
        record.onclick = () => window.openRecordings(id);
        tile.ondblclick = large.onclick;
        bar.append(large, record); tile.append(bar);
        start(tile, w, group);
        return { box: tile, group };
    }
    // Follow the page wherever the SVG puts it.
    function arrange() {
        const m = board.getScreenCTM(), o = layer.getBoundingClientRect();
        if (!m) return;
        for (const w of want) Object.assign(boxes.get(w.key).box.style, {
            left: m.e - o.left + w.x * m.a + 'px', top: m.f - o.top + w.y * m.d + 'px', width: w.w * m.a + 'px', height: w.h * m.d + 'px', transform: w.angle ? 'rotate(' + w.angle + 'deg)' : ''
        });
    }
    new ResizeObserver(() => arrange()).observe(board);
    // Streams only run while they can be seen; unchanged ones stay connected.
    function sync(items, run) {
        want = run && key ? items.filter(w => w.type === 'video') : [];
        const signs = new Map(want.map(w => [w.key, JSON.stringify([w.video, cameras.includes(w.video.camera)])]));
        for (const [k, b] of boxes) if (signs.get(k) !== b.sign) { hangUp(b.group); b.box.remove(); boxes.delete(k) }
        for (const w of want) if (!boxes.has(w.key)) boxes.set(w.key, { ...build(w), sign: signs.get(w.key) });
        arrange();
    }
    return { sync };
})();
