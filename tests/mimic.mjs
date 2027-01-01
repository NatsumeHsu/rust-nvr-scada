// Checks the parts of the mimic that need no browser. Run with: node tests/mimic.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

globalThis.window = {};
const load = name => (0, eval)(readFileSync(new URL('../www/' + name, import.meta.url), 'utf8'));
load('mimic.js');
load('join.js');
const { relabel, look, normalize, pointsOf } = window.Mimic;

/* Texts follow their points: a name never stands beside the value of another point. */
const tag = id => ({ a: 'Level', b: 'Flow', c: 'pH', d: 'Level' })[id] || id;
const text = 'Level {}\nFlow {2}\npH {3}';
assert.equal(relabel(text, ['a', 'b', 'c'], ['b', 'c'], tag), 'Flow {1}\npH {2}');
assert.equal(relabel(text, ['a', 'b', 'c'], ['a', 'c'], tag), 'Level {}\npH {2}');
assert.equal(relabel(text, ['a', 'b', 'c'], ['a', 'b'], tag), 'Level {}\nFlow {2}');
// Own words stay, without the value that is gone.
assert.equal(relabel('In {1} / out {2} m³', ['a', 'b'], ['b'], tag), 'In  / out {1} m³');
assert.equal(relabel('In {} / {1}, out {2}', ['a', 'b'], ['a'], tag), 'In {} / {1}, out ');
// Another point in the same place: a generated name follows, own words do not.
assert.equal(relabel(text, ['a', 'b', 'c'], ['b', 'x', 'c'], tag), 'Flow {}\nx {2}\npH {3}');
assert.equal(relabel('Tank: {} %', ['a'], ['b'], tag), 'Tank: {} %');
// The last point leaves its place in own words.
assert.equal(relabel('Tank: {} %', ['a'], [], tag), 'Tank: {} %');
assert.equal(relabel('Level {}', ['a'], [], tag), '');
// Numbers without a point, and braces that mean something else, are left alone.
assert.equal(relabel('{7} {x} {}', ['a', 'b'], ['b'], tag), '{7} {x} ');
assert.equal(relabel('no values', ['a', 'b'], ['b'], tag), 'no values');

/* An event needs all of its conditions, or one of them, and wins over the mouse. */
const style = {
    look: { text: 'ink', animation: 'pulse', seconds: 3 }, hover: { text: 'blue' }, press: { text: 'green' },
    conditions: [
        { when: 'ge', value: 80, more: [{ point: 'b', when: 'eq', value: true }], look: { text: 'red' } },
        { when: 'ge', value: 80, any: true, more: [{ point: 'b', when: 'eq', value: true }], look: { animation: 'blink' } }
    ]
};
const seen = (a, b, mouse) => look(style, 'a', id => ({ quality: 'Good', value: id === 'a' ? a : b }), () => false, mouse);
assert.equal(seen(10, false).text, 'ink');
assert.equal(seen(10, false, { hover: true }).text, 'blue');
assert.equal(seen(10, false, { hover: true, press: true }).text, 'green');
assert.equal(seen(90, true, { hover: true }).text, 'red');
assert.equal(seen(90, false).animation, 'blink');
assert.equal(seen(90, false).seconds, undefined);
assert.equal(seen(10, false).seconds, 3);

/* Older pages keep working. */
const [page] = normalize({ widgets: [{ key: 't', type: 'label', id: 'a', name: '', x: 0, y: 0, w: 10, h: 10, go: 'p2' }] });
assert.deepEqual(page.items[0].actions, [{ on: 'click', do: 'command', command: 'page', target: 'p2' }]);
assert.deepEqual(pointsOf({ id: 'a', points: ['b'] }), ['a', 'b']);

/* Two people edit at the same time. Nothing that one of them did may disappear. */
const { lists, pages } = window.Join;
const entry = (id, name) => ({ id, name });
const names = list => list.map(x => x.id + ':' + x.name).join(' ');
const base = [entry('s1', 'A'), entry('s2', 'B'), entry('s3', 'C')];
{
    // Different entries: changed, added and removed ones all count.
    const { list, both, theirs } = lists(base, [entry('s1', 'A2'), entry('s2', 'B'), entry('s3', 'C'), entry('s4', 'mine')], [entry('s1', 'A'), entry('s3', 'C2')]);
    assert.equal(names(list), 's1:A2 s3:C2 s4:mine');
    assert.deepEqual([both, theirs], [[], ['s2', 's3']]);
}
{
    // The same new number twice is two entries.
    const { list, both, renamed } = lists(base, [...base, entry('s4', 'mine')], [...base, entry('s4', 'theirs')]);
    assert.equal(names(list), 's1:A s2:B s3:C s5:mine s4:theirs');
    assert.deepEqual([both, renamed.get('s4')], [[], 's5']);
}
{
    const { list, both } = lists(base, [entry('s1', 'mine'), ...base.slice(1)], [entry('s1', 'theirs'), ...base.slice(1)]);
    assert.equal(names(list), 's1:mine s2:B s3:C');
    assert.deepEqual(both, ['s1']);
    // The same change twice is no conflict, whatever the order of the fields.
    assert.deepEqual(lists(base, [{ name: 'x', id: 's1' }, ...base.slice(1)], [entry('s1', 'x'), ...base.slice(1)]).both, []);
}
// A new order stays, and takes in what the other one added.
assert.equal(names(lists(base, [base[2], base[0], base[1]], [base[0], entry('s9', 'new'), base[1], base[2]]).list), 's3:C s1:A s9:new s2:B');

const button = target => ({ key: 'b', actions: [{ on: 'click', do: 'command', command: 'page', target }] });
const sheet = (id, title, ...widgets) => ({ id, page: { title }, widgets });
const shown = list => list.map(p => p.id + ':' + p.page.title).join(' ');
const book = [sheet('p1', 'Home', button('p2')), sheet('p2', 'Tank'), sheet('p3', 'Pump')];
{
    const { list, copies, theirs } = pages(book, [sheet('p1', 'Mine', button('p2')), book[1], book[2]], [book[0], book[1], sheet('p3', 'Theirs')]);
    assert.equal(shown(list), 'p1:Mine p2:Tank p3:Theirs');
    assert.deepEqual([copies, theirs], [[], ['Theirs']]);
}
{
    // The same page: theirs stays, and mine becomes a page behind it.
    const { list, copies } = pages(book, [book[0], sheet('p2', 'Mine'), book[2]], [book[0], sheet('p2', 'Theirs'), book[2]]);
    assert.equal(shown(list), 'p1:Home p2:Theirs p4:Mine（我的版本） p3:Pump');
    assert.deepEqual(copies, ['Mine（我的版本）']);
}
{
    // Two new pages with the same number: my buttons follow my page.
    const { list } = pages(book, [sheet('p1', 'Home', button('p4')), book[1], book[2], sheet('p4', 'Mine')], [...book, sheet('p4', 'Theirs', button('p4'))]);
    assert.equal(shown(list), 'p1:Home p2:Tank p3:Pump p5:Mine p4:Theirs');
    assert.equal(list[0].widgets[0].actions[0].target, 'p5');
    assert.equal(list[4].widgets[0].actions[0].target, 'p4');
}
{
    // A page that I deleted stays when somebody else has changed it. Otherwise it goes, with the buttons that open it.
    assert.equal(shown(pages(book, [book[0], book[2]], [book[0], sheet('p2', 'Theirs'), book[2]]).list), 'p1:Home p2:Theirs p3:Pump');
    const { list } = pages(book, [sheet('p1', 'Home'), book[2]], [book[0], book[1], sheet('p3', 'Theirs', button('p2'))]);
    assert.equal(shown(list), 'p1:Home p3:Theirs');
    assert.deepEqual(list[1].widgets[0].actions, []);
}

// Exercise the live components with small DOM doubles, without opening a stream.
{
    const element = tag => ({
        tag, style: {}, children: [],
        append(...items) { this.children.push(...items) },
        replaceChildren(...items) { this.children = items },
        querySelector(name) { return this.children.find(e => e.tag === name) },
        remove() { this.removed = true }, setAttribute() {},
        getScreenCTM: () => null, getBoundingClientRect: () => ({})
    });
    const layer = element('div'), started = [];
    Object.assign(globalThis, {
        document: { createElement: element, createElementNS: (_, name) => element(name), createTextNode: data => ({ data }) },
        ResizeObserver: class { observe() {} },
        $: () => layer, key: true, cameras: ['a'], cameraName: id => id,
        viewers: () => ({}), hangUp: group => { group.closed = true },
        connect: id => started.push(id)
    });
    load('video-layer.js');
    const tiles = ['a', 'b'].map(camera => ({ type: 'video', key: camera, video: { camera } }));
    const sync = () => window.videoLayer.sync(tiles, true);
    sync();
    cameras.push('b'); sync(); sync();
    assert.deepEqual(started, ['a', 'b']);
    assert.ok(layer.children[1].removed);
    cameras.pop(); sync();
    assert.ok(layer.children[2].removed && !layer.children[0].removed);

    load('panels.js');
    let name = 'Flow';
    const panels = window.createPanels({
        tag: () => name, label: () => 'PLC / ' + name, point: () => null,
        online: () => true, request: async () => ({ slices: [] })
    });
    const w = { key: 'chart', type: 'trend', panel: { pens: [{ id: '1/1' }], minutes: 1 } };
    const root = panels.get(w);
    const legend = root.children[1].children.find(e => e.className === 'keys').children[0];
    assert.equal(legend.children[1].data, 'Flow');
    name = 'Level'; panels.renew();
    assert.equal(legend.title, 'PLC / Level');
    assert.equal(legend.children[1].data, 'Level');
    assert.equal(panels.get(w), root);
    await new Promise(resolve => setTimeout(resolve, 10));
}
console.log('Mimic OK');
