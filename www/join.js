// Joins the work of people who edited the same pages, styles or groups.
window.Join = (() => {
    'use strict';
    // The same content gives the same text, whatever the order of its fields.
    const text = x => JSON.stringify(x, (_, v) => v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.keys(v).sort().map(k => [k, v[k]])) : v);
    const same = (a, b) => text(a) === text(b), ids = list => list.map(x => x.id), index = list => new Map(list.map(x => [x.id, x]));
    function free(id, taken) { const stem = id.replace(/\d+$/, ''); let n = 1; while (taken.has(stem + n)) n++; taken.add(stem + n); return stem + n }
    // Adds the entries that order lacks, each behind the one that it follows in all.
    function weave(order, all) { all.forEach((id, i) => { if (!order.includes(id)) order.splice(order.indexOf(all[i - 1]) + 1, 0, id) }); return order }

    // Both versions started from base. Where both changed the same entry, mine counts, and both names it.
    function lists(base, mine, theirs) {
        const was = index(base), their = index(theirs), taken = new Set(ids([...base, ...mine, ...theirs])), renamed = new Map();
        // Two new entries can have the same id by chance. Then mine takes another.
        mine = mine.map(x => {
            if (was.has(x.id) || !their.has(x.id) || same(x, their.get(x.id))) return x;
            renamed.set(x.id, free(x.id, taken)); return { ...x, id: renamed.get(x.id) };
        });
        const my = index(mine), changed = now => new Set([...was.keys(), ...now.keys()].filter(id => !same(was.get(id), now.get(id)))), byMe = changed(my), byThem = changed(their);
        const moved = ids(base).filter(id => my.has(id)).join() !== ids(mine).filter(id => was.has(id)).join();
        const order = moved ? weave(ids(mine), ids(theirs)) : weave(ids(theirs), ids(mine));
        return {
            list: order.map(id => (byMe.has(id) ? my : their).get(id)).filter(Boolean), mine: byMe, renamed,
            theirs: [...byThem], both: [...byThem].filter(id => byMe.has(id) && !same(my.get(id), their.get(id)))
        };
    }

    // No page is given up. Where both changed the same one, mine becomes a page of its own.
    function pages(base, mine, theirs) {
        const was = index(base), my = index(mine), their = index(theirs), taken = new Set(ids([...base, ...mine, ...theirs])), copies = [];
        const clash = id => was.has(id) && their.has(id) && !same(was.get(id), my.get(id)) && !same(was.get(id), their.get(id)) && !same(my.get(id), their.get(id));
        const apart = new Map(mine.map(p => [p.id, [p]]));
        for (const p of base) if (clash(p.id)) {
            const own = my.get(p.id), copy = own && { ...own, id: free(p.id, taken), page: { ...own.page, title: own.page.title.slice(0, 50) + '（我的版本）' } };
            // Without a version of mine, I deleted a page that is still in use.
            apart.set(p.id, copy ? [p, copy] : [p]); if (copy) copies.push(copy.page.title);
        }
        const split = weave(ids(mine), ids(base).filter(id => apart.has(id))).flatMap(id => apart.get(id)), { list, mine: changed, renamed, theirs: others } = lists(base, split, theirs), left = new Set(ids(list));
        // Buttons follow a page that got another id, and lose one that is gone.
        const aim = (p, a) => changed.has(p.id) && renamed.has(a.target) ? { ...a, target: renamed.get(a.target) } : a;
        const tidy = (p, w) => w.actions ? { ...w, actions: w.actions.map(a => aim(p, a)).filter(a => a.command !== 'page' || left.has(a.target)) } : w;
        const title = id => (their.get(id) || was.get(id)).page.title;
        return { list: list.map(p => ({ ...p, widgets: p.widgets.map(w => tidy(p, w)) })), copies, theirs: others.map(title) };
    }
    return { lists, pages };
})();
