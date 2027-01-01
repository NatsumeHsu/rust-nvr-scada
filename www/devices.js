window.enableDeviceManager = function () {
    const open = document.createElement('button');
    open.textContent = '設備管理';
    document.getElementById('adminNav').append(open);
    const dialog = document.createElement('dialog');
    dialog.className = 'window devices';
    dialog.innerHTML = `
    <style>
    .devices .head{display:flex;align-items:center;gap:8px;flex-wrap:wrap}
    .devices nav{display:inline-flex;flex-wrap:wrap;gap:3px;padding:4px;border-radius:12px;background:var(--raise);margin-bottom:14px}
    .devices nav button{border:0;background:none;color:var(--muted);min-width:92px;min-height:32px}
    .devices nav button[aria-pressed=true]{color:var(--ink);background:var(--panel)}
    .devices .list{overflow:auto;margin:10px 0;max-height:55vh;border:1px solid var(--line);border-radius:12px}
    .devices td:last-child{text-align:right}
    .devices .remove{color:var(--alarm)}
    .devices form{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(230px,100%),1fr));gap:12px;align-items:start}
    .devices label{display:grid;gap:4px;min-width:0;align-content:start}
    .devices label>*{width:100%}
    .devices input:read-only:not([type=checkbox]){opacity:.6}
    .devices input[type=checkbox]{width:18px;height:18px}
    .devices .full{grid-column:1/-1}
    .devices .title{font-size:16px}
    .devices .note{color:var(--muted);border-top:1px solid var(--line);padding-top:12px}
    .devices footer{margin-top:12px;color:var(--muted)}
    .devices .events{display:grid;gap:10px}
    .devices .rule{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(150px,100%),1fr));gap:10px;align-items:start;padding:12px;border:1px solid var(--line);border-radius:12px;background:var(--raise)}
    .devices .rule input,.devices .rule select{background:var(--panel)}
    .devices .empty{text-align:center;padding:30px;color:var(--muted)}
    .devices .rule>p{grid-column:1/-1;margin:0;font-size:13px;line-height:1.6;color:var(--ink)}
    .devices .rule>h4{grid-column:1/-1;margin:0;display:flex;align-items:center;gap:8px;font-size:14px}
    .devices .rule>h4 button{margin-left:auto}
    .devices .rule>button{justify-self:start}
    .devices .either{display:grid;gap:6px;min-width:0}
    .devices .either>*{width:100%;min-width:0}
    .devices .uses{overflow:auto;max-height:42vh;border:1px solid var(--line);border-radius:12px}
    .devices .uses td{vertical-align:top;min-width:150px}
    .devices .uses td:last-child{min-width:0}
    .devices .pick{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:8px;align-items:start}
    .devices .pick select[multiple]{width:100%;height:132px;padding:6px}
    .devices .pick .side{display:grid;gap:8px}
    .devices .formula{font-family:ui-monospace,Consolas,monospace}
    .devices details{border:1px solid var(--line);border-radius:12px;padding:0 14px}
    .devices summary{cursor:pointer;padding:10px 0;color:var(--muted)}
    .devices details>div{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(210px,100%),1fr));gap:12px;padding-bottom:14px}
    .devices h3 small{margin-left:10px;font-weight:400}
    .devices .head input[type=search]{flex:0 1 280px;margin-right:auto}
    .devices form>.foot{position:sticky;bottom:0;z-index:1;margin:0 -22px;padding:12px 22px;background:var(--panel);border-top:1px solid var(--line)}
    .devices footer.wait{color:var(--c-orange);font-weight:600}
    .devices td.id{color:var(--muted)}
    </style>
    <div class="caption"><h2>設備管理</h2><button data-op="refresh">重新整理</button><button data-op="close">關閉</button></div>
    <div class="content"><nav><button data-tab="camera">攝影機</button><button data-tab="plc">PLC</button><button data-tab="tag">點位</button><button data-tab="variable">變數</button><button data-tab="parameter">參數</button><button data-tab="template">事件模板</button><button data-tab="storage">錄影保存</button></nav>
    <div class="browse">
      <div class="head"><select aria-label="選擇 PLC" hidden></select><input type="search" placeholder="搜尋名稱、位址或連線" aria-label="搜尋"><button class="primary" data-op="add"></button></div>
      <div class="list"></div>
    </div>
    <form hidden autocomplete="off"></form>
    <output role="status"></output>
    <footer></footer></div>`;
    document.body.append(dialog);
    const find = selector => dialog.querySelector(selector);
    const form = find('form'), message = find('output'), filter = find('input'), parent = find('select');
    const add = find('[data-op=add]'), browse = find('.browse'), list = find('.list');
    const names = {camera:'攝影機', plc:'PLC', tag:'點位', variable:'變數', parameter:'參數', template:'事件模板', storage:'錄影保存'};
    const types = {number:'數值', bool:'開關', string:'文字'};
    const levels = ['hihi','hi','lo','lolo'].map(key=>[key,window.Mimic.level(key.toUpperCase())]);
    // Each with its name in full, a short one for the list, and the number that manuals give to its first address.
    const areas = {holding:['保持暫存器（4x）','保持暫存器',40001], input:['輸入暫存器（3x）','輸入暫存器',30001], coil:['線圈（0x）','線圈',1], discrete:['離散輸入（1x）','離散輸入',10001]};
    const formats = {u16:['整數 16 位元（0 ～ 65535）','整數 16'], i16:['整數 16 位元，含負數','整數 16 ±'], u32:['整數 32 位元','整數 32'], i32:['整數 32 位元，含負數','整數 32 ±'], f32:['浮點數 32 位元','浮點 32'], f64:['浮點數 64 位元','浮點 64'], bool:['開關（0 或 1）','開關'], string:['文字','文字']};
    const width = ({kind,words}) => ({u32:2,i32:2,f32:2,f64:4,string:words}[kind] || 1);
    const titled = verb => verb+(/^[A-Z]/.test(names[kind])?' ':'')+names[kind];
    const whens = {ge:'大於等於', le:'小於等於', eq:'等於', ne:'不等於', rise:'0 變 1', fall:'1 變 0', change:'數值改變', bad:'讀取失敗'};
    const describe = ({alarm,events = [],templates = []}) => [...levels.filter(([key]) => alarm?.[key] != null).map(([key,label]) => label+' '+alarm[key]),
        ...(alarm?.discrete != null ? ['異常值 '+(alarm.discrete?'ON':'OFF')] : []), ...events.map(e=>e.name),
        ...templates.map(u=>'模板：'+(data.templates.find(t=>t.id===u.id)?.name ?? u.id))].join('、') || '—';
    const typeOf = kind => ['bool','string'].includes(kind)?kind:'number';
    // Every point that events and formulas can refer to.
    const allPoints = () => [
        ...data.parameters.map(p=>({id:'par/'+p.id,group:'參數',name:p.name,type:p.kind,item:p})),
        ...data.variables.map(v=>({id:'var/'+v.id,group:'變數',name:v.name,type:v.kind,item:v})),
        ...data.plcs.flatMap(d=>d.tags.map(t=>({id:d.id+'/'+t.id,group:d.name || d.id,name:t.name || t.id,type:typeOf(t.kind),item:t})))
    ];
    const labelOf = id => {const p = allPoints().find(p=>p.id===id);return p?p.group+' / '+p.name:'找不到 '+id};
    const isPoint = text => /^\{[^{}]*\/[^{}]*\}$/.test(text);
    const readable = text => text.replace(/\{([^{}]*)\}/g,(all,id)=>'［'+labelOf(id.trim())+'］');
    // What a template asks each point for: the title, its default and the field that uses it.
    function slots(events) {
        const found = new Map();
        for (const event of events) for (const field of ['name','value','camera_id']) for (const [,inner] of String(event[field] ?? '').matchAll(/\{([^{}]*)\}/g)) {
            const at = inner.indexOf('='), title = (at<0?inner:inner.slice(0,at)).trim();
            if (!title || title.includes('/') || ['點位','PLC'].includes(title) || found.has(title)) continue;
            found.set(title,{title,field,fallback:at<0?'':inner.slice(at+1).trim()});
        }
        return [...found.values()];
    }
    let data, kind = 'camera', busy = false, touched = false;
    // Asks before typed text gets lost.
    const leave = () => !touched || confirm('這一頁有尚未儲存的修改，確定放棄？');
    const button = (label, handler, style = '') => {
        const b = document.createElement('button');
        b.type = 'button';
        b.textContent = label;
        b.className = style;
        b.onclick = handler;
        return b;
    };
    async function api(change) {
        const r = await fetch('/api/devices', {
            method: change ? 'POST' : 'GET',
            headers: {Authorization:'Bearer ' + window.sessionKey, 'Content-Type':'application/json'},
            body: JSON.stringify(change), cache:'no-store'
        });
        if (r.status === 401) window.signInAgain('登入已到期，請重新登入');
        if (!r.ok) throw Error([400,409,503].includes(r.status) ? await r.text() : '無法處理設定，請檢查欄位及權限');
        if (!change) return r.json();
    }
    let statusTimer;
    function render() {
        form.replaceChildren();
        form.hidden = true;
        browse.hidden = touched = false;
        const last = find('footer');
        last.before(message);
        last.textContent = data.applying?'正在套用設定，結束錄影檔需要幾秒鐘…':data.problem?'設定已儲存，但無法套用：'+data.problem:'設定已套用。只有連線有變更的設備會重新連線，其他設備不受影響。';
        last.className = data.problem || data.applying?'wait':'';
        clearTimeout(statusTimer);
        if (data.applying) statusTimer = setTimeout(() => {if (dialog.open && !busy && !browse.hidden) refresh()},2000);
        dialog.querySelectorAll('[data-tab]').forEach(b => b.setAttribute('aria-pressed', b.dataset.tab === kind));
        if (kind === 'storage') {
            if (data.nvr) return editor(data.storage);
            browse.hidden = true;
            message.textContent = '目前版本未啟用 NVR';
            return;
        }
        parent.hidden = kind !== 'tag';
        add.textContent = titled('新增');
        const unavailable = kind === 'tag' && !data.plcs.length || kind === 'camera' && !data.nvr;
        add.disabled = unavailable;
        // Without a chosen PLC, the points of all are listed.
        const rows = kind === 'tag' ? data.plcs.filter(p=>!parent.value || p.id===parent.value).flatMap(plc=>plc.tags.map(item=>({item,plc})))
            : {camera:data.cameras,plc:data.plcs,variable:data.variables,parameter:data.parameters,template:data.templates}[kind].map(item=>({item}));
        const columns = {
            camera: ['名稱','RTSP 網址','ID'],
            plc: ['名稱','連線','站號','更新週期','點位數','ID'],
            tag: ['名稱','PLC','位址','資料類型','警報與事件','ID'],
            variable: ['名稱','公式','類型','事件','ID'],
            parameter: ['名稱','設定值','範圍','類型','事件','ID'],
            template: ['名稱','適用類型','事件','套用點位數','ID']
        };
        const table = document.createElement('table');
        table.className = 'grid';
        const head = table.createTHead().insertRow();
        for (const title of [...columns[kind],'']) {
            const th = document.createElement('th');
            th.textContent = title;
            head.append(th);
        }
        const body = table.createTBody();
        for (const {item,plc} of rows) {
            let values;
            if (kind === 'camera') values = [item.name || item.id,item.rtsp,item.id];
            if (kind === 'plc') values = [item.name || item.id,item.tcp || item.serial,item.unit ?? 1,(item.period_ms??1000)/1000+' 秒',item.tags.length,item.id];
            if (kind === 'tag') values = [item.name || item.id,plc.name || plc.id,areas[item.table][1]+' '+item.address,formats[item.kind][1],describe(item),item.id];
            if (kind === 'variable') values = [item.name,readable(item.formula),types[item.kind],describe(item),item.id];
            if (kind === 'parameter') values = [item.name,window.Mimic.value(item.value),item.min==null&&item.max==null?'—':(item.min??'')+' ～ '+(item.max??''),types[item.kind],describe(item),item.id];
            if (kind === 'template') values = [item.name,types[item.kind],(item.events || []).map(e=>e.name).join('、') || '—',usersOf(item.id).length,item.id];
            if (!values.join(' ').toLowerCase().includes(filter.value.trim().toLowerCase())) continue;
            const row = body.insertRow();
            for (const value of values) row.insertCell().textContent = value;
            row.lastChild.className = 'id';
            const actions = row.insertCell();
            if (kind === 'plc') actions.append(button('點位', () => {parent.value = item.id; select('tag')}));
            actions.append(button('修改',()=>editor(item,plc)));
            if (['tag','variable','parameter'].includes(kind)) actions.append(button('複製',()=>editor(null,plc,{...item,id:undefined,name:(item.name || item.id)+' 複本',...(kind==='tag'?{address:Math.min(65535,item.address+width(item))}:{})})));
            actions.append(button('刪除',()=>remove(item,plc),'remove'));
        }
        list.replaceChildren(table);
        if (!body.rows.length) {
            const empty = document.createElement('div');
            empty.className = 'empty';
            empty.textContent = unavailable ? (kind === 'tag' ? '請先新增 PLC' : '目前版本未啟用 NVR') :
                filter.value ? '沒有符合「'+filter.value+'」的項目' : titled('尚未新增');
            list.append(empty);
        }
    }
    const usersOf = id => allPoints().filter(p=>p.item.templates?.some(u=>u.id===id));
    function select(tab) {
        kind = tab;
        filter.value = message.textContent = '';
        render();
    }
    // After a change, then() goes on from the new list.
    async function refresh(change,then) {
        if (busy) return;
        busy = true;
        dialog.setAttribute('aria-busy','true');
        dialog.querySelectorAll('button').forEach(b => b.disabled = true);
        let committed = false;
        try {
            if (change) {
                message.textContent = '正在儲存並套用…';
                await api({...change,kind,revision:data.revision});
                committed = true;
            }
            const previous = parent.value;
            data = await api();
            parent.replaceChildren(new Option('全部 PLC',''),...data.plcs.map(p => new Option(p.name || p.id,p.id)));
            if (data.plcs.some(p=>p.id===previous)) parent.value = previous;
            select(kind);
            if (change) message.textContent = (change.fields?.name?'「'+change.fields.name+'」':names[kind]) + (change.action==='delete'?'已刪除':data.problem || data.applying?'已儲存':'已儲存並套用');
            then?.();
        } catch (err) {
            message.textContent = committed ? '已寫入，請重新整理清單' : err.message;
        } finally {
            busy = false;
            dialog.removeAttribute('aria-busy');
            dialog.querySelectorAll('button:not([data-op=add])').forEach(b => b.disabled = false);
            if (!data) add.disabled = true;
        }
    }
    function remove(item,plc) {
        const children = kind === 'plc' ? '及其 ' + item.tags.length + ' 個點位' : kind === 'template' ? '，並從 ' + usersOf(item.id).length + ' 個點位移除它的事件' : '';
        if (confirm('確定刪除 ' + (item.name || item.id) + children + '？歷史資料會保留。')) refresh({action:'delete',id:item.id,...(plc?{plc:plc.id}:{})});
    }
    open.onclick = () => {dialog.showModal();refresh()};
    window.openDevices = tab => {kind = tab;dialog.showModal();refresh()};
    window.editPointEvents = async (plc,tag) => {
        dialog.showModal();
        await refresh();
        const item = allPoints().find(p=>p.id===plc+'/'+tag)?.item;
        if (!item) {message.textContent = '設定中找不到這個點位';return}
        if (!['var','par'].includes(plc)) parent.value = plc;
        select({var:'variable',par:'parameter'}[plc] || 'tag');
        editor(item,data.plcs.find(p=>p.id===plc));
        form.querySelector('.events').scrollIntoView();
    };
    dialog.oncancel = event => {if (busy || !leave()) event.preventDefault()};
    dialog.onclose = () => {touched = false;form.replaceChildren();window.dispatchEvent(new Event('devices-closed'))};
    find('[data-op=close]').onclick = () => {if (leave()) dialog.close()};
    find('[data-op=refresh]').onclick = () => {if (leave()) refresh()};
    dialog.querySelectorAll('[data-tab]').forEach(b => b.onclick = () => {if (leave()) select(b.dataset.tab)});
    form.addEventListener('input',() => {touched = true});
    form.addEventListener('change',() => {touched = true});
    // A browser cannot point at a field in a closed part.
    form.addEventListener('invalid',e => {const part = e.target.closest('details');if (part) part.open = true},true);
    filter.oninput = parent.onchange = render;
    add.onclick = () => editor(null,data.plcs.find(p=>p.id===parent.value) || data.plcs[0]);
    // seed fills in the form for something new.
    function editor(original,plc,seed) {
        const item = original || seed || {};
        touched = !!seed;
        if (kind !== 'storage') message.textContent = '';
        browse.hidden = true;
        form.hidden = false;
        form.replaceChildren();
        const heading = document.createElement('h3');
        heading.className = 'full title';
        heading.textContent = kind==='storage'?names[kind]:titled(original?'修改':'新增');
        if (original?.id) heading.append(Object.assign(document.createElement('small'),{textContent:'ID '+original.id}));
        form.append(heading);
        let place = form;
        // Settings that hardly anybody needs stay folded, unless they are in use.
        function advanced(title,used,fill) {
            const part = document.createElement('details'), inner = document.createElement('div');
            part.className = 'full';
            part.open = used;
            part.append(Object.assign(document.createElement('summary'),{textContent:title}),inner);
            form.append(part);
            place = inner;
            fill();
            place = form;
        }
        function field(name,label,options = {}) {
            const wrap = document.createElement('label');
            wrap.textContent = label;
            const el = document.createElement(options.choices?'select':'input');
            if (options.choices) {
                for (const value of options.choices) el.add(Array.isArray(value)?new Option(value[1],value[0]):new Option(value,value));
            } else {
                el.type = options.type || 'text';
                if (el.type==='number') {
                    el.min = options.min ?? '';
                    el.max = options.max ?? '';
                    el.step = options.step || '1';
                }
            }
            el.name = name;
            el.required = !options.optional;
            el.placeholder = options.hint || '';
            const value = item[name] ?? options.value ?? '';
            if (el.type==='checkbox') el.checked = !!value;
            else el.value = value;
            wrap.append(el);
            if (options.note) wrap.append(Object.assign(document.createElement('small'),{textContent:options.note}));
            place.append(wrap);
            return el;
        }
        const number = (name,label,value,min,max) => field(name,label,{type:'number',value,min,max});
        // Stored in milliseconds, shown in seconds.
        const seconds = (name,label,value,min,max,options = {}) => field(name.replace('_ms','_s'),label+'（秒）',{type:'number',step:'any',value:value==null?'':value/1000,min,max,...options});
        const ms = el => el.value===''?null:Math.round(el.valueAsNumber*1000);
        const check = (name,label,value) => field(name,label,{type:'checkbox',optional:true,value});
        const show = (el,visible) => {el.disabled = el.parentElement.hidden = !visible};
        const note = text => {
            const el = document.createElement('div');
            el.className = 'full note';
            el.textContent = text;
            form.append(el);
            return el;
        };
        let collect;
        // A select of points. The parameters come first, because they are made for this.
        function pointOptions(el,fits,first) {
            el.replaceChildren(...first.map(([v,text])=>new Option(text,v)),...allPoints().filter(fits).map(p=>new Option(p.group+' / '+p.name,'{'+p.id+'}')));
        }
        const input = (type,value,props = {}) => Object.assign(document.createElement('input'),{type,...props,value});
        const choices = (pairs,value) => {
            const el = document.createElement('select');
            el.replaceChildren(...pairs.map(([v,text])=>new Option(text,v)));
            el.value = value;
            return el;
        };
        const cameraChoices = first => [...first,...data.cameras.map(c=>[c.id,c.name || c.id])];
        // A value to compare with: a fixed one, one that each point fills in later, or another point.
        function comparison(type,value,{ask = false,fallback = '',optional = false} = {}) {
            const box = document.createElement('div');
            box.className = 'either';
            const source = document.createElement('select');
            source.ariaLabel = '比較對象';
            let fixed, title = input('text','',{placeholder:'填寫項目，例如 上限',title:'填寫項目的名稱',maxLength:30,ariaLabel:'填寫項目'}), initial = document.createElement('span');
            const fixedInput = (kind,v) => kind==='bool'?choices([...(optional?[['','預設'+(fallback?'（'+fallback+'）':'')]]:[]),['true','1（ON）'],['false','0（OFF）']],v===undefined||v===''?(optional?'':'true'):String(v)):
                input(kind==='number'?'number':'text',v ?? '',kind==='number'?{step:'any'}:{maxLength:250});
            const self = {box,type:null,setType(next) {
                if (next===self.type) return;
                const changed = self.type!==null;
                self.type = next;
                const text = typeof value==='string'?value:'', linked = !changed && isPoint(text), slot = !changed && ask && !linked && /^\{([^{}=]*)(?:=([^{}]*))?\}$/.exec(text);
                pointOptions(source,p=>p.type===next,[['','固定值'],...(ask?[['?','套用時填寫']]:[])]);
                if (linked && ![...source.options].some(o=>o.value===text)) source.add(new Option(labelOf(text.slice(1,-1)),text));
                source.value = linked?text:slot?'?':'';
                if (slot) title.value = slot[1].trim();
                fixed = fixedInput(next,changed || linked || slot?undefined:value);
                fixed.placeholder = fallback?'預設 '+fallback:'';
                initial = fixedInput(next,slot?slot[2]:undefined);
                if (next==='bool') initial.add(new Option('沒有預設值','-'),0), initial.value = slot && slot[2]!=null?slot[2]:'-';
                else initial.placeholder = '預設值，可留空';
                initial.ariaLabel = initial.title = '預設值';
                box.replaceChildren(source,fixed,title,initial);
                self.sync();
            },sync() {
                const mode = source.value;
                for (const [el,on] of [[fixed,mode===''],[title,mode==='?'],[initial,mode==='?']]) {el.hidden = el.disabled = !on || box.parentElement?.hidden}
                fixed.required = !fixed.disabled && !optional && self.type==='number';
                title.required = !title.disabled;
                title.pattern = '[^\\{\\}=\\/]+';
            },read() {
                if (source.value==='?') {
                    const start = self.type==='bool' && initial.value==='-'?'':initial.value.trim();
                    return '{'+title.value.trim()+(start===''?'':'='+start)+'}';
                }
                if (source.value) return source.value;
                if (fixed.value==='' && (optional || self.type==='number')) return undefined;
                return self.type==='number'?fixed.valueAsNumber:self.type==='bool'?fixed.value==='true':fixed.value;
            }};
            source.onchange = self.sync;
            self.setType(type);
            return self;
        }
        // Says in words when an event starts and ends.
        function explain(rule,type) {
            const text = String(rule.value ?? '…'), slot = /^\{([^{}=\/]*)(?:=([^{}]*))?\}$/.exec(text), fixed = typeof rule.value==='number';
            const v = isPoint(text)?readable(text):slot?'「'+slot[1]+'」'+(slot[2]?'（預設 '+slot[2]+'）':''):typeof rule.value==='boolean'?(rule.value?'1':'0'):text;
            const gap = rule.hysteresis || 0, edge = by => String(+(rule.value+by).toPrecision(12)), at = /^[「［]/.test(v)?v:' '+v+' ';
            const main = {
                ge:'達到'+at+'時發生，'+(!gap?'一低於它就恢復':fixed?'要降到低於 '+edge(-gap)+' 才恢復':'要降到比它低 '+gap+' 才恢復'),
                le:'降到'+at+'時發生，'+(!gap?'一高於它就恢復':fixed?'要升到高於 '+edge(gap)+' 才恢復':'要升到比它高 '+gap+' 才恢復'),
                eq:'等於'+at+'時發生，不相等時恢復', ne:'不等於'+at+'時發生，相等時恢復',
                rise:type==='bool'?'由 0 變成 1 時發生，回到 0 時結束；開始監視時就是 1 則不算':'由 0 變成其他數值時發生，回到 0 時結束',
                fall:type==='bool'?'由 1 變成 0 時發生，回到 1 時結束；開始監視時就是 0 則不算':'由其他數值變成 0 時發生，不再是 0 時結束',
                change:type==='number'?'和上一筆紀錄相差達到'+at+'時記錄一筆':'每次改變時記錄一筆',
                bad:'讀取失敗時發生，恢復讀取時結束'
            }[rule.when];
            return main+(rule.delay_ms?'；狀態要持續 '+rule.delay_ms/1000+' 秒才算發生':'')+'。';
        }
        // The events of a point or template. type tells what the values are at the moment.
        function ruleSet(type,stored,template = false,changed = () => {}) {
            note(template?'事件：最多 20 條。比較值選「套用時填寫」，每個點位就能填自己的數值。事件名稱可用 {點位} 和 {PLC} 代入名稱。':'事件規則：任何類型的點位都可使用，最多 20 條。「僅紀錄」不會響警報，也不需確認。');
            const rules = document.createElement('div');
            rules.className = 'full events';
            form.append(rules);
            const editors = [];
            const add = rule => {
                const box = document.createElement('div');
                box.className = 'rule';
                const part = (label,el,hint) => {
                    const wrap = document.createElement('label');
                    wrap.append(label,el);
                    if (hint) wrap.append(Object.assign(document.createElement('small'),{textContent:hint}));
                    box.append(wrap);
                    return el;
                };
                const title = part('事件名稱',input('text',rule.name ?? '',{required:true,maxLength:40}));
                const when = part('條件',choices([],''));
                const target = comparison(type(),rule.value,{ask:template});
                const targetPart = document.createElement('label');
                targetPart.append('比較值',target.box);
                box.append(targetPart);
                const step = part('最小變化量',input('number',rule.when==='change'?rule.value ?? '':'',{step:'any',required:true}));
                const gap = part('遲滯',input('number',rule.hysteresis ?? 0,{min:0,step:'any',required:true}),'恢復前要多退回的量，0 為不使用');
                const wait = part('持續時間（秒）',input('number',(rule.delay_ms ?? 0)/1000,{min:0,max:86400,step:'any',required:true}));
                const action = part('處理方式',choices([['alarm','警報，需確認'],['record','僅紀錄']],rule.record?'record':'alarm'));
                const cam = part('關聯攝影機',choices(cameraChoices([['','不關聯'],...(template?[['{攝影機}','套用時選擇']]:[])]),rule.camera_id ?? ''));
                // A title that somebody gave it in a CSV file.
                if (rule.camera_id && !cam.value) {cam.add(new Option(rule.camera_id,rule.camera_id));cam.value = rule.camera_id}
                const before = part('事件前（秒）',input('number',rule.pre_seconds ?? 30,{min:0,max:3600,step:1,required:true}));
                const after = part('事件後（秒）',input('number',rule.post_seconds ?? 60,{min:0,max:3600,step:1,required:true}));
                const words = document.createElement('p');
                const read = () => {
                    const op = when.value, result = {name:title.value.trim(),when:op};
                    const value = op==='change'?(type()==='number' && step.value?step.valueAsNumber:undefined):['ge','le','eq','ne'].includes(op)?target.read():undefined;
                    if (value!==undefined) result.value = value;
                    if (!gap.disabled && gap.valueAsNumber) result.hysteresis = gap.valueAsNumber;
                    if (!wait.disabled && wait.valueAsNumber) result.delay_ms = ms(wait);
                    if (action.value==='record') result.record = true;
                    if (!cam.disabled && cam.value) Object.assign(result,{camera_id:cam.value,pre_seconds:before.valueAsNumber,post_seconds:after.valueAsNumber});
                    return result;
                };
                const update = () => {
                    const t = type(), keep = when.value || rule.when || {number:'ge',bool:'rise',string:'change'}[t];
                    const allowed = {number:['ge','le','eq','ne','rise','fall','change','bad'],bool:['rise','fall','eq','ne','change','bad'],string:['eq','ne','change','bad']}[t];
                    when.replaceChildren(...allowed.map(k=>new Option(whens[k],k)));
                    when.value = allowed.includes(keep)?keep:allowed[0];
                    const op = when.value;
                    targetPart.hidden = !['ge','le','eq','ne'].includes(op);
                    target.setType(t);
                    target.sync();
                    show(step,op==='change' && t==='number');
                    show(gap,['ge','le'].includes(op));
                    show(wait,op!=='change');
                    if (op==='change') action.value = 'record';
                    action.disabled = op==='change';
                    show(cam,data.nvr);
                    [before,after].forEach(el=>show(el,!cam.disabled && !!cam.value));
                    words.textContent = explain(read(),t);
                };
                box.addEventListener('input',()=>{words.textContent = explain(read(),type())});
                box.addEventListener('change',()=>{update();changed()});
                const self = {update,read,collect:() => {
                    const result = read();
                    if (result.when==='change' && type()==='number' && !(result.value>0)) throw Error('「'+result.name+'」的最小變化量必須大於 0');
                    if (result.camera_id && !result.pre_seconds && !result.post_seconds) throw Error('「'+result.name+'」的前後錄影秒數不可同時為 0');
                    return result;
                }};
                box.append(words,button('移除這個事件',() => {box.remove();editors.splice(editors.indexOf(self),1);touched = true;changed()},'remove'));
                rules.insertBefore(box,more);
                editors.push(self);
                update();
            };
            const more = button(template?'新增事件':'新增事件規則',() => {if (editors.length<20) {add({});touched = true;changed()}});
            rules.append(more);
            stored.forEach(add);
            return {update:() => editors.forEach(e=>e.update()),read:() => editors.map(e=>e.read()),collect:() => {
                const list = editors.map(e=>e.collect()), used = new Set(['HIHI','HI','LO','LOLO','DISCRETE']);
                for (const {name} of list) {
                    const id = ['HIHI','HI','LO','LOLO','DISCRETE'].includes(name.toUpperCase())?name.toUpperCase():name;
                    if (!name || used.has(id)) throw Error('事件名稱不可空白、重複或使用 HIHI、HI、LO、LOLO、DISCRETE');
                    used.add(id);
                }
                return list.length?list:null;
            }};
        }
        // One field for a value that a template leaves to the point.
        function slotField(slot,type,values) {
            if (slot.field==='camera_id') {
                const el = choices(cameraChoices([['','不關聯']]),values[slot.title] ?? '');
                return {el,read:() => el.value || undefined};
            }
            if (slot.field==='name') {
                const el = input('text',values[slot.title] ?? '',{maxLength:40,placeholder:slot.fallback?'預設 '+slot.fallback:'',required:!slot.fallback});
                return {el,read:() => el.value.trim() || undefined};
            }
            const other = comparison(type,values[slot.title],{fallback:slot.fallback,optional:!!slot.fallback});
            return {el:other.box,read:other.read};
        }
        const gather = fields => Object.fromEntries(fields.map(([slot,f])=>[slot.title,f.read()]).filter(([,v])=>v!==undefined));
        const applied = (id,values) => ({id,...(Object.keys(values).length?{values}:{})});
        // The templates on one point.
        function useSet(type,stored) {
            note('事件模板：把共用的事件套用到這個點位。模板在「事件模板」頁新增，修改模板後，所有套用的點位會一起更新。');
            const host = document.createElement('div'), pick = choices([],''), row = document.createElement('div');
            host.className = 'full events';
            row.className = 'pick';
            form.append(host);
            let used = [];
            const update = () => {
                const free = data.templates.filter(t=>t.kind===type() && !used.some(u=>u.id===t.id));
                pick.replaceChildren(...(free.length?free.map(t=>new Option(t.name,t.id)):[new Option(data.templates.length?'沒有其他適用的模板':'尚未新增事件模板','')]));
                apply.disabled = pick.disabled = !free.length;
            };
            const add = ({id,values = {}}) => {
                const template = data.templates.find(t=>t.id===id), box = document.createElement('div'), head = document.createElement('h4');
                box.className = 'rule';
                const fields = slots(template?.events || []).map(slot=>[slot,slotField(slot,template.kind,values)]);
                const self = {id,read:() => applied(id,gather(fields))};
                head.append(template?.name ?? id,button('移除',() => {box.remove();used = used.filter(u=>u!==self);touched = true;update()},'remove'));
                box.append(head,...fields.map(([slot,f]) => {const wrap = document.createElement('label');wrap.append(slot.title,f.el);return wrap}));
                // Says what the events mean with the values of this point.
                const words = document.createElement('p');
                words.style.whiteSpace = 'pre-line';
                const tell = () => {
                    const own = {點位:form.elements.name.value,...gather(fields)};
                    const typed = text => template.kind==='number' && text!=='' && isFinite(text)?+text:template.kind==='bool'?text==='true':text;
                    const named = text => text.replace(/\{([^{}=\/]*)(?:=([^{}]*))?\}/g,(all,title,start) => own[title.trim()] ?? start ?? all);
                    const filled = value => {
                        const one = /^\{([^{}=\/]*)(?:=([^{}]*))?\}$/.exec(value);
                        return one?own[one[1].trim()] ?? (one[2]==null?value:typed(one[2].trim())):value;
                    };
                    words.textContent = (template?.events || []).map(e=>named(e.name)+'：'+explain({...e,value:filled(e.value)},template.kind)).join('\n');
                };
                box.addEventListener('input',tell);
                box.addEventListener('change',tell);
                box.append(words);
                tell();
                host.insertBefore(box,row);
                used.push(self);
                update();
            };
            const apply = button('套用模板',() => {if (pick.value) {add({id:pick.value});touched = true}});
            row.append(pick,apply);
            host.append(row);
            stored.forEach(add);
            update();
            return {update,collect:() => used.length?used.map(u=>u.read()):null};
        }
        const historyFields = type => {
            let period, band;
            advanced('進階：歷史紀錄',!!item.history_ms || !!item.deadband,() => {
                period = seconds('history_ms','最久多久存一筆',item.history_ms,.001,86400,{optional:true,hint:'60',note:'數值沒有變化時，也會在這個時間內存一筆。'});
                band = field('deadband','變化多少才存',{type:'number',step:'any',min:0,value:0,note:'變化小於這個量時不存，0 表示有變化就存。'});
            });
            return {update:() => show(band,type()==='number'),read:() => ({history_ms:ms(period),deadband:band.disabled?null:band.valueAsNumber || null})};
        };
        function variableForm() {
            const name = field('name','變數名稱',{hint:'例如 總流量'});
            name.maxLength = 100;
            const type = field('kind','資料類型',{choices:[['number','數值'],['bool','開關（0 或 1）']],value:'number'});
            const formula = field('formula','公式',{hint:'例如 ({1/2} + {1/3}) / 2'});
            formula.maxLength = 1000;
            formula.spellcheck = false;
            formula.classList.add('formula');
            formula.parentElement.classList.add('full');
            const row = document.createElement('div'), pick = document.createElement('select'), words = document.createElement('div');
            row.className = 'pick full';
            words.className = 'full';
            pick.ariaLabel = '要插入的點位';
            pointOptions(pick,p=>p.type!=='string' && p.id!=='var/'+item.id,[]);
            const insert = button('插入點位',() => {
                if (!pick.value) return;
                formula.setRangeText(pick.value,formula.selectionStart,formula.selectionEnd,'end');
                formula.focus();
                formula.oninput();
            });
            row.append(pick,insert);
            form.append(row,words);
            formula.oninput = () => {words.textContent = formula.value.trim()?'＝ '+readable(formula.value):''};
            formula.oninput();
            note('可用 + - * / %、括號、比較（> >= < <= = !=）、&&（且）、||（或）、!（非），以及 min、max、sum、avg、abs、round(值, 小數位數)、sqrt、if(條件, 成立的值, 不成立的值)。每秒計算一次；用到的點位讀取失敗時，變數也會標示為讀取失敗。');
            const typeNow = () => type.value, history = historyFields(typeNow), events = ruleSet(typeNow,item.events || []), uses = useSet(typeNow,item.templates || []);
            type.onchange = () => {history.update();events.update();uses.update()};
            type.onchange();
            return () => ({fields:{name:name.value.trim(),kind:type.value,formula:formula.value.trim(),...history.read(),events:events.collect(),templates:uses.collect()}});
        }
        function parameterForm() {
            const name = field('name','參數名稱',{hint:'例如 高溫上限'});
            name.maxLength = 100;
            const type = field('kind','資料類型',{choices:Object.entries(types),value:'number'});
            const figure = field('figure','設定值',{type:'number',step:'any',value:item.kind==='number'?item.value:''});
            const flag = field('flag','設定值',{choices:[['false','0（OFF）'],['true','1（ON）']],value:item.kind==='bool'?String(item.value):'false'});
            const text = field('text','設定值',{optional:true,value:item.kind==='string'?item.value:''});
            text.maxLength = 250;
            const low = field('min','最小值',{type:'number',step:'any',optional:true,hint:'不限'}), high = field('max','最大值',{type:'number',step:'any',optional:true,hint:'不限'});
            note('參數是人設定的值，只存在本系統，不會寫入 PLC。操作員可在執行畫面點選連結參數的圖元來修改，立即生效。公式和事件的比較值都能使用參數。');
            const typeNow = () => type.value, history = historyFields(typeNow), events = ruleSet(typeNow,item.events || []), uses = useSet(typeNow,item.templates || []);
            type.onchange = () => {
                show(figure,type.value==='number');
                show(flag,type.value==='bool');
                show(text,type.value==='string');
                [low,high].forEach(el=>show(el,type.value==='number'));
                history.update();events.update();uses.update();
            };
            type.onchange();
            return () => ({fields:{
                name:name.value.trim(),kind:type.value,
                value:type.value==='number'?figure.valueAsNumber:type.value==='bool'?flag.value==='true':text.value,
                min:!low.disabled && low.value?low.valueAsNumber:null,max:!high.disabled && high.value?high.valueAsNumber:null,
                ...history.read(),events:events.collect(),templates:uses.collect()
            }});
        }
        function templateForm() {
            const name = field('name','模板名稱',{hint:'例如 馬達過熱'});
            name.maxLength = 40;
            const type = field('kind','適用類型',{choices:Object.entries(types),value:'number'});
            const typeNow = () => type.value;
            const rows = new Map(original?usersOf(item.id).map(p=>[p.id,p.item.templates.find(u=>u.id===item.id).values || {}]):[]);
            let fields = new Map(), shape = '';
            const keep = () => {for (const [id,list] of fields) rows.set(id,gather(list))};
            const events = ruleSet(typeNow,item.events || [],true,() => draw());
            note('套用點位：選取要使用這個模板的點位，再為每個點位填入自己的值。');
            const box = document.createElement('div'), row = document.createElement('div'), side = document.createElement('div'), search = input('search','',{placeholder:'搜尋點位',ariaLabel:'搜尋點位'}), pick = document.createElement('select');
            box.className = 'uses full';
            row.className = 'pick full';
            side.className = 'side';
            pick.multiple = true;
            pick.ariaLabel = '可套用的點位，可複選';
            const offer = () => {
                const word = search.value.trim().toLowerCase();
                pick.replaceChildren(...allPoints().filter(p=>p.type===type.value && !rows.has(p.id) && labelOf(p.id).toLowerCase().includes(word)).map(p=>new Option(p.group+' / '+p.name,p.id)));
            };
            // Draws the table again when the template asks for other values than before.
            function draw(force) {
                const list = slots(events.read()), now = JSON.stringify(list)+type.value;
                if (!force && now===shape) return;
                keep();
                shape = now;
                fields = new Map();
                const table = document.createElement('table');
                table.className = 'grid';
                const head = table.createTHead().insertRow();
                for (const text of ['點位',...list.map(s=>s.title),'']) head.append(Object.assign(document.createElement('th'),{textContent:text}));
                const body = table.createTBody();
                for (const [id,values] of rows) {
                    const line = body.insertRow(), own = list.map(slot=>[slot,slotField(slot,type.value,values)]);
                    line.insertCell().textContent = labelOf(id);
                    for (const [,f] of own) line.insertCell().append(f.el);
                    line.insertCell().append(button('移除',() => {touched = true;keep();fields.delete(id);rows.delete(id);draw(true)},'remove'));
                    fields.set(id,own);
                }
                box.replaceChildren(rows.size?table:Object.assign(document.createElement('div'),{className:'empty',textContent:'尚未套用到任何點位'}));
                offer();
            }
            const add = () => {touched = true;keep();for (const option of pick.selectedOptions) rows.set(option.value,{});draw(true)};
            pick.ondblclick = add;
            search.oninput = offer;
            side.append(search,button('加入選取的點位',add),button('全選',() => {for (const option of pick.options) option.selected = true}));
            row.append(pick,side);
            form.append(box,row);
            type.onchange = () => {
                events.update();
                for (const p of allPoints()) if (p.type!==type.value) {rows.delete(p.id);fields.delete(p.id)}
                draw(true);
            };
            draw(true);
            return () => {
                keep();
                return {fields:{name:name.value.trim(),kind:type.value,events:events.collect()},points:[...rows].map(([point,values])=>({point,...(Object.keys(values).length?{values}:{})}))};
            };
        }
        if (kind==='storage') {
            const days = field('retention_days','保存天數',{type:'number',min:1,max:36500,optional:true,hint:'留空不限'});
            const quota = field('quota_gb','磁碟配額（GB）',{type:'number',min:1,max:1000000,step:'any',optional:true,hint:'留空不限',
                value:item.quota_bytes==null?'':item.quota_bytes/1e9});
            note('目前完整錄影共 '+(item.used_bytes/1e9).toFixed(2)+' GB。任一條件成立時，從最舊的錄影開始永久刪除；鎖定及警報關聯的錄影不會刪除，但仍計入配額。1 GB = 1,000,000,000 bytes。');
            collect = () => {
                const fields = {
                    retention_days:days.value?days.valueAsNumber:null,
                    quota_bytes:quota.value?Math.round(quota.valueAsNumber*1e9):null
                };
                const rules = [
                    ...(fields.retention_days!=null?['超過 '+fields.retention_days+' 天']:[]),
                    ...(fields.quota_bytes!=null?['總量超過 '+quota.value+' GB']:[])
                ];
                const same = fields.retention_days===(item.retention_days??null) && fields.quota_bytes===(item.quota_bytes??null);
                if (rules.length && !same && !confirm('儲存後會立即永久刪除'+rules.join('或')+'的最舊錄影，無法復原。確定儲存？')) return null;
                return {fields};
            };
        } else if (kind==='camera') {
            const name = field('name','名稱',{value:item.id || '',hint:'例如 大門'});
            name.maxLength = 100;
            const url = field('url','RTSP 網址',{type:'text',optional:!!original,hint:original?'不更換連線時留空':'rtsp://帳號:密碼@192.168.1.30:554/路徑',note:original?'目前為 '+item.rtsp+'。輸入新網址才會更換連線與帳密。':'帳號或密碼含有 @ : / 等符號時，請改用百分比編碼，例如 @ 寫成 %40。'});
            url.autocomplete = 'off';
            url.spellcheck = false;
            url.parentElement.classList.add('full');
            collect = () => ({
                fields:{name:name.value.trim()},
                ...(url.value.trim()?{connection:{url:url.value.trim()}}:{})
            });
        } else if (kind==='plc') {
            const name = field('name','名稱',{value:item.id || '',hint:'例如 一號淨水場'});
            name.maxLength = 100;
            const mode = field('mode','連線方式',{choices:[['TCP','網路（Modbus TCP）'],['RTU','串列埠（Modbus RTU）']],value:item.serial?'RTU':'TCP'});
            const tcp = field('tcp','IP 位址',{hint:'192.168.1.20',note:'沒有填連接埠時使用 502。'});
            const serial = field('serial','串列埠',{hint:'COM3'});
            const baud = number('baud','鮑率',9600,1,4000000);
            const parity = field('parity','同位元檢查',{choices:[['none','無'],['even','偶數'],['odd','奇數']],value:'none'});
            const stop = number('stop_bits','停止位元',1,1,2);
            const station = number('unit','站號（Unit ID）',1,1,255);
            const period = seconds('period_ms','更新週期',item.period_ms ?? 1000,.02,86400);
            let timeout, gap, registers, bits;
            advanced('進階：讀取方式',(item.timeout_ms ?? 1000)!==1000 || !!item.max_gap || (item.max_registers ?? 125)!==125 || (item.max_bits ?? 2000)!==2000,() => {
                timeout = seconds('timeout_ms','等待回應',item.timeout_ms ?? 1000,.01,60,{note:'超過這個時間沒有回應，就視為讀取失敗。'});
                gap = field('max_gap','可一起讀取的位址間隔',{type:'number',value:0,min:0,max:65535,note:'兩個點位之間的空位址不超過這個數量時，合併成一次讀取。'});
                registers = field('max_registers','一次最多讀幾個暫存器',{type:'number',value:125,min:1,max:125,note:'設備的上限較低時才需要調整。'});
                bits = field('max_bits','一次最多讀幾個位元',{type:'number',value:2000,min:1,max:2000});
            });
            mode.onchange = () => {
                station.max = mode.value==='TCP'?255:247;
                show(tcp,mode.value==='TCP');
                [serial,baud,parity,stop].forEach(el=>show(el,mode.value==='RTU'));
            };
            mode.onchange();
            collect = () => ({fields:{
                name:name.value.trim(),unit:station.valueAsNumber,
                tcp:tcp.disabled?null:tcp.value.trim().replace(/^[\d.]+$/,'$&:502'),serial:serial.disabled?null:serial.value.trim(),
                baud:baud.valueAsNumber,parity:parity.value,stop_bits:stop.valueAsNumber,
                period_ms:ms(period),timeout_ms:ms(timeout),max_gap:gap.valueAsNumber,
                max_registers:registers.valueAsNumber,max_bits:bits.valueAsNumber
            }});
        } else if (['variable','parameter','template'].includes(kind)) {
            collect = {variable:variableForm,parameter:parameterForm,template:templateForm}[kind]();
        } else {
            const name = field('name','名稱',{value:item.id || '',hint:'例如 配水池液位'});
            name.maxLength = 100;
            const binding = field('plc','PLC',{choices:data.plcs.map(p=>[p.id,p.name || p.id])});
            binding.value = plc?.id ?? data.plcs[0].id;
            binding.disabled = !!original;
            const table = field('table','資料區',{choices:Object.entries(areas).map(([k,[text]])=>[k,text]),value:'holding'});
            const address = field('address','位址（從 0 開始）',{type:'number',value:0,min:0,max:65535,note:' '});
            const type = field('kind','資料類型',{choices:Object.entries(formats).map(([k,[text]])=>[k,text]),value:'u16'});
            const words = number('words','文字占用的暫存器數',1,1,125);
            const scale = field('scale','倍率',{type:'number',step:'any',value:1});
            const offset = field('offset','偏移',{type:'number',step:'any',value:0,note:'顯示的數值 = 讀到的數值 × 倍率 + 偏移'});
            let history, deadband, swap, reverse;
            advanced('進階：位元組順序與歷史紀錄',!!(item.swap_bytes || item.reverse_words || item.history_ms || item.deadband),() => {
                swap = check('swap_bytes','交換高低位元組');
                reverse = check('reverse_words','反轉暫存器順序');
                history = seconds('history_ms','最久多久存一筆',item.history_ms,.001,86400,{optional:true,hint:'60',note:'數值沒有變化時，也會在這個時間內存一筆。'});
                deadband = field('deadband','變化多少才存',{type:'number',step:'any',min:0,value:0,note:'變化小於這個量時不存，0 表示有變化就存。'});
            });
            // Manuals count from 1 and put the area in front.
            address.oninput = () => {const n = address.valueAsNumber;address.nextSibling.textContent = n>=0?'手冊上通常寫成 '+String(n<9999?areas[table.value][2]+n:(areas[table.value][2]-1)*10+1+n).padStart(5,'0'):''};
            const alarm = item.alarm || {};
            const limitNote = note('');
            const numeric = () => !['bool','string'].includes(type.value), typeNow = () => typeOf(type.value);
            const limits = levels.map(([key,label]) => [key,field(key,label+(key[0]==='h'?'（大於等於）':'（小於等於）'),
                {type:'number',step:'any',optional:true,value:alarm[key]})]);
            const discrete = field('discrete','開關警報',{choices:[],optional:true});
            discrete.replaceChildren(new Option('不使用',''),new Option('1（ON）時異常','true'),new Option('0（OFF）時異常','false'));
            discrete.value = String(alarm.discrete ?? '');
            const hysteresis = field('hysteresis','遲滯',{type:'number',step:'any',min:0,value:alarm.hysteresis ?? 0,note:'恢復前要多退回的量，避免在門檻附近反覆發警報。例如高限 80、遲滯 2，要降到低於 78 才恢復。0 為不使用。'});
            const delay = seconds('delay_ms','持續多久才算發生',alarm.delay_ms ?? 0,0,86400);
            const camera = field('camera_id','關聯攝影機',{choices:[],optional:true});
            camera.replaceChildren(new Option('不關聯',''),...data.cameras.map(c=>new Option(c.name || c.id,c.id)));
            camera.value = alarm.camera_id ?? '';
            const pre = number('pre_seconds','警報前錄影（秒）',alarm.pre_seconds ?? 30,0,3600);
            const post = number('post_seconds','警報後錄影（秒）',alarm.post_seconds ?? 60,0,3600);
            const events = ruleSet(typeNow,item.events || []), uses = useSet(typeNow,item.templates || []);
            const alarmFields = () => {
                limitNote.hidden = type.value==='string';
                limitNote.textContent = numeric()?'門檻警報：數值達到門檻時發出警報，留空不使用。門檻以換算後的數值填寫。':'開關警報：訊號變成異常狀態時發出警報。';
                limits.forEach(([,el])=>show(el,numeric()));
                show(hysteresis,numeric());
                show(discrete,type.value==='bool');
                show(delay,type.value!=='string');
                show(camera,type.value!=='string' && data.nvr);
                [pre,post].forEach(el=>show(el,!camera.disabled && !!camera.value));
            };
            camera.onchange = alarmFields;
            const collectAlarm = () => {
                const rule = {};
                for (const [key,el] of limits) if (!el.disabled && el.value) rule[key] = el.valueAsNumber;
                if (!discrete.disabled && discrete.value) rule.discrete = discrete.value==='true';
                const linked = !camera.disabled && !!camera.value;
                if (!Object.keys(rule).length) {
                    if (linked) throw Error('關聯攝影機前，請先設定警報條件');
                    return null;
                }
                const order = ['lolo','lo','hi','hihi'].map(key=>rule[key]).filter(v=>v!=null);
                if (order.some((v,i)=>i && v<=order[i-1])) throw Error('門檻由小到大必須是低低限、低限、高限、高高限');
                if (!hysteresis.disabled) rule.hysteresis = hysteresis.valueAsNumber;
                rule.delay_ms = ms(delay);
                if (linked) {
                    if (!pre.valueAsNumber && !post.valueAsNumber) throw Error('警報前後錄影秒數不可同時為 0');
                    Object.assign(rule,{camera_id:camera.value,pre_seconds:pre.valueAsNumber,post_seconds:post.valueAsNumber});
                }
                return rule;
            };
            table.onchange = type.onchange = () => {
                type.disabled = ['coil','discrete'].includes(table.value);
                if (type.disabled) type.value = 'bool';
                address.oninput();
                show(words,type.value==='string');
                [scale,offset,deadband].forEach(el=>show(el,numeric()));
                alarmFields();
                events.update();
                uses.update();
            };
            table.onchange();
            collect = () => ({plc:binding.value,fields:{
                name:name.value.trim(),table:table.value,address:address.valueAsNumber,kind:type.value,
                words:words.disabled?null:words.valueAsNumber,
                history_ms:ms(history),scale:scale.disabled?1:scale.valueAsNumber,
                offset:offset.disabled?0:offset.valueAsNumber,deadband:deadband.disabled?0:deadband.valueAsNumber,
                swap_bytes:swap.checked,reverse_words:reverse.checked,alarm:collectAlarm(),events:events.collect(),templates:uses.collect()
            }});
        }
        const actions = document.createElement('div');
        actions.className = 'head full foot';
        const save = button('儲存',null,'primary');
        save.type = 'submit';
        // Many points follow each other, so the next one starts right behind this one.
        const more = kind==='tag' && !original && Object.assign(document.createElement('button'),{type:'submit',textContent:'儲存並新增下一個',value:'more'});
        actions.append(save,...(more?[more]:[]),button(kind==='storage'?'還原':'取消',()=>select(kind)),message);
        form.append(actions);
        if (kind!=='storage') form.elements.name.focus();
        form.onsubmit = event => {
            event.preventDefault();
            let change;
            try {
                change = collect();
            } catch (err) {
                message.textContent = err.message;
                return;
            }
            if (!change) return;
            refresh({action:original?'edit':'add',id:original?.id ?? '',...change},() => {
                const f = change.fields, done = message.textContent;
                if (event.submitter?.value==='more') {
                    const {table,kind,words,scale,offset,swap_bytes,reverse_words,history_ms,deadband} = f;
                    editor(null,data.plcs.find(p=>p.id===change.plc),{name:'',address:Math.min(65535,f.address+width(f)),table,kind,words,scale,offset,swap_bytes,reverse_words,history_ms,deadband});
                    touched = false;
                    message.textContent = done+'，請接著輸入下一個點位';
                } else if (kind==='plc' && !original) {
                    // A PLC is of no use without points.
                    parent.value = data.plcs.at(-1).id;
                    select('tag');
                    message.textContent = done+'，接著新增它的點位';
                }
            });
        };
    }
};

