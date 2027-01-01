// Live pictures for the video graphics of the running mimic.
window.videoLayer = (() => {
    'use strict';
    const layer = $('videoLayer'), board = $('diagram'), boxes = new Map();
    let want = [], size = null;
    function start(tile, id, group, wait = 3000) {
        const label = tile.querySelector('span');
        connect(id, tile.querySelector('video'), group, text => {
            label.textContent = cameraName(id) + (text === '即時' ? '' : ' · ' + text);
            tile.classList.toggle('on', text === '即時');
            if (text === '即時') wait = 3000;
        }, () => setTimeout(() => { if (!group.closed) start(tile, id, group, Math.min(wait * 2, 30000)) }, wait));
    }
    function build(w) {
        const box = document.createElement('div'), group = viewers();
        const cols = { 1: 1, 2: w.w >= w.h ? 2 : 1, 4: 2, 6: w.w >= w.h ? 3 : 2, 9: 3 }[w.split];
        box.className = 'videoBox'; box.style.gridTemplateColumns = 'repeat(' + cols + ',minmax(0,1fr))';
        for (let i = 0; i < w.split; i++) {
            const tile = document.createElement('div'), video = document.createElement('video'), label = document.createElement('span'), id = w.cameras[i];
            tile.className = 'tile'; video.muted = video.autoplay = video.playsInline = true;
            tile.append(video, label); box.append(tile);
            if (!id) { label.textContent = '未選擇攝影機'; continue }
            if (!cameras.includes(id)) { label.textContent = cameraName(id) + ' · 攝影機不存在'; continue }
            const bar = document.createElement('div'), large = document.createElement('button'), record = document.createElement('button');
            bar.className = 'tools'; large.textContent = '放大'; record.textContent = '錄影';
            large.onclick = () => document.fullscreenElement === tile ? document.exitFullscreen() : tile.requestFullscreen();
            record.onclick = () => { $('videoTab').click(); $('camera').value = id; $('camera').onchange() };
            tile.ondblclick = large.onclick;
            bar.append(large, record); tile.append(bar);
            start(tile, id, group);
        }
        layer.append(box);
        return { box, group };
    }
    // Follow the page wherever the SVG puts it.
    function arrange() {
        const m = board.getScreenCTM(), o = layer.getBoundingClientRect();
        if (!m) return;
        for (const w of want) Object.assign(boxes.get(w.key).box.style, {
            left: m.e - o.left + w.x * m.a + 'px', top: m.f - o.top + w.y * m.d + 'px', width: w.w * m.a + 'px', height: w.h * m.d + 'px'
        });
    }
    new ResizeObserver(() => arrange()).observe(board);
    // Streams only run while they can be seen; unchanged ones stay connected.
    function sync(items, run) {
        want = run && key ? items.filter(w => w.type === 'video') : [];
        const signs = new Map(want.map(w => [w.key, JSON.stringify([w.split, w.cameras.slice(0, w.split), w.w >= w.h, cameras])]));
        for (const [k, b] of boxes) if (signs.get(k) !== b.sign) { hangUp(b.group); b.box.remove(); boxes.delete(k) }
        for (const w of want) if (!boxes.has(w.key)) boxes.set(w.key, { ...build(w), sign: signs.get(w.key) });
        arrange();
    }
    return { sync };
})();
