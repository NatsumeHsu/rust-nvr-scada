window.enableDeviceManager = function () {
    const open = document.createElement('button');
    open.innerHTML = '<svg><use href="#i-device"/></svg>設備管理';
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
    .devices form{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(230px,100%),1fr));gap:12px;align-items:end}
    .devices label{display:grid;gap:4px;min-width:0}
    .devices label>*{width:100%}
    .devices input:read-only:not([type=checkbox]){opacity:.6}
    .devices input[type=checkbox]{width:18px;height:18px}
    .devices .full{grid-column:1/-1}
    .devices .title{font-size:16px}
    .devices .note{color:var(--muted);border-top:1px solid var(--line);padding-top:12px}
    .devices footer{margin-top:12px;color:var(--muted)}
    .devices .events{display:grid;gap:10px}
    .devices .rule{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(150px,100%),1fr));gap:10px;align-items:end;padding:12px;border:1px solid var(--line);border-radius:12px;background:var(--raise)}
    .devices .rule input,.devices .rule select{background:var(--panel)}
    .devices .empty{text-align:center;padding:30px;color:var(--muted)}
    </style>
    <div class="caption"><h2>設備管理</h2><button data-op="refresh">重新整理</button><button data-op="close">關閉</button></div>
    <div class="content"><nav><button data-tab="camera">攝影機</button><button data-tab="plc">PLC</button><button data-tab="tag">Tag</button><button data-tab="storage">錄影保存</button></nav>
    <div class="browse">
      <div class="head"><select aria-label="選擇 PLC" hidden></select><input type="search" placeholder="搜尋 ID 或連線資訊" aria-label="搜尋設備" style="margin-right:auto"><button class="primary" data-op="add"></button></div>
      <div class="list"></div>
    </div>
    <form hidden autocomplete="off"></form>
    <output role="status"></output>
    <footer>設定儲存至 SQLite，重新啟動服務後套用。</footer></div>`;
    document.body.append(dialog);
    const find = selector => dialog.querySelector(selector);
    const form = find('form'), message = find('output'), filter = find('input'), parent = find('select');
    const add = find('[data-op=add]'), browse = find('.browse'), list = find('.list');
    const names = {camera:'攝影機', plc:'PLC', tag:'Tag', storage:'錄影保存'};
    const levels = [['hihi','HIHI'],['hi','HI'],['lo','LO'],['lolo','LOLO']];
    const whens = {ge:'大於等於', le:'小於等於', eq:'等於', ne:'不等於', change:'數值改變', bad:'讀取失敗'};
    const describe = ({alarm,events = []}) => [...levels.filter(([key]) => alarm?.[key] != null).map(([key,label]) => label+' '+alarm[key]),
        ...(alarm?.discrete != null ? ['值為 '+alarm.discrete] : []), ...events.map(e=>e.name)].join('、') || '—';
    let data, kind = 'camera', busy = false;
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
        if (r.status === 401) location.reload();
        if (!r.ok) throw Error([400,409,503].includes(r.status) ? await r.text() : '無法處理設定，請檢查欄位及權限');
        if (!change) return r.json();
    }
    function render() {
        form.replaceChildren();
        form.hidden = true;
        browse.hidden = false;
        dialog.querySelectorAll('[data-tab]').forEach(b => b.setAttribute('aria-pressed', b.dataset.tab === kind));
        if (kind === 'storage') {
            if (data.nvr) return editor(data.storage);
            browse.hidden = true;
            message.textContent = '目前版本未啟用 NVR';
            return;
        }
        parent.hidden = kind !== 'tag';
        add.textContent = '新增' + names[kind];
        const plc = data.plcs.find(p => p.id === parent.value);
        const unavailable = kind === 'tag' && !plc || kind === 'camera' && !data.nvr;
        add.disabled = unavailable;
        const rows = kind === 'camera' ? data.cameras : kind === 'plc' ? data.plcs : plc?.tags || [];
        const columns = {
            camera: ['ID','Name','RTSP'],
            plc: ['PLC ID','名稱','站號','連線','輪詢','Tag 數'],
            tag: ['Tag ID','名稱','綁定 PLC','資料區','位址','類型','警報與事件']
        };
        const table = document.createElement('table');
        table.className = 'grid';
        const head = table.createTHead().insertRow();
        for (const title of [...columns[kind],'操作']) {
            const th = document.createElement('th');
            th.textContent = title;
            head.append(th);
        }
        const body = table.createTBody();
        for (const item of rows) {
            let values;
            if (kind === 'camera') values = [item.id,item.name || item.id,item.rtsp];
            if (kind === 'plc') values = [item.id,item.name || item.id,item.unit ?? 1,item.tcp || item.serial,(item.period_ms??1000)+' ms',item.tags.length];
            if (kind === 'tag') values = [item.id,item.name || item.id,plc.name || plc.id,item.table,item.address,item.kind,describe(item)];
            if (!values.join(' ').toLowerCase().includes(filter.value.trim().toLowerCase())) continue;
            const row = body.insertRow();
            for (const value of values) row.insertCell().textContent = value;
            const actions = row.insertCell();
            if (kind === 'plc') actions.append(button('管理 Tag', () => {parent.value = item.id; select('tag')}));
            actions.append(button('修改',()=>editor(item)),button('刪除',()=>remove(item),'remove'));
        }
        list.replaceChildren(table);
        if (!body.rows.length) {
            const empty = document.createElement('div');
            empty.className = 'empty';
            empty.textContent = unavailable ? (kind === 'tag' ? '請先新增 PLC' : '目前版本未啟用 NVR') :
                filter.value ? '找不到符合的設備' : '尚未新增' + names[kind];
            list.append(empty);
        }
    }
    function select(tab) {
        kind = tab;
        filter.value = message.textContent = '';
        render();
    }
    async function refresh(change) {
        if (busy) return;
        busy = true;
        dialog.setAttribute('aria-busy','true');
        dialog.querySelectorAll('button').forEach(b => b.disabled = true);
        let committed = false;
        try {
            if (change) {
                await api({plc:parent.value,...change,kind,revision:data.revision});
                committed = true;
            }
            const previous = change?.plc ?? parent.value;
            data = await api();
            parent.replaceChildren(...data.plcs.map(p => new Option((p.name || p.id)+' · '+p.id+' · 站號 '+(p.unit ?? 1),p.id)));
            if (data.plcs.some(p=>p.id===previous)) parent.value = previous;
            select(kind);
            if (change) message.textContent = (change.id || names[kind]) + (change.action==='delete'?' 已刪除':' 已儲存');
        } catch (err) {
            message.textContent = committed ? '已寫入，請重新整理清單' : err.message;
        } finally {
            busy = false;
            dialog.removeAttribute('aria-busy');
            dialog.querySelectorAll('button:not([data-op=add])').forEach(b => b.disabled = false);
            if (!data) add.disabled = true;
        }
    }
    function remove(item) {
        const children = kind === 'plc' ? '及其 ' + item.tags.length + ' 個 Tag' : '';
        if (confirm('確定刪除 ' + item.id + children + '？歷史資料會保留。')) refresh({action:'delete',id:item.id});
    }
    open.onclick = () => {dialog.showModal();refresh()};
    window.editPointEvents = async (plc,tag) => {
        dialog.showModal();
        await refresh();
        const item = data?.plcs.find(p=>p.id===plc)?.tags.find(t=>t.id===tag);
        if (!item) {message.textContent = '設定中找不到這個點位';return}
        parent.value = plc;
        select('tag');
        editor(item);
        form.querySelector('.events').scrollIntoView();
    };
    dialog.oncancel = event => {if (busy) event.preventDefault()};
    dialog.onclose = () => {form.replaceChildren();window.dispatchEvent(new Event('devices-closed'))};
    find('[data-op=close]').onclick = () => dialog.close();
    find('[data-op=refresh]').onclick = () => refresh();
    dialog.querySelectorAll('[data-tab]').forEach(b => b.onclick = () => select(b.dataset.tab));
    filter.oninput = parent.onchange = render;
    add.onclick = () => editor(null);
    function editor(original) {
        const item = original || {};
        if (kind !== 'storage') message.textContent = '';
        browse.hidden = true;
        form.hidden = false;
        form.replaceChildren();
        const heading = document.createElement('h3');
        heading.className = 'full title';
        heading.textContent = (kind==='storage'?'':original?'修改':'新增') + names[kind];
        form.append(heading);
        function field(name,label,options = {}) {
            const wrap = document.createElement('label');
            wrap.textContent = label;
            const el = document.createElement(options.choices?'select':'input');
            if (options.choices) {
                for (const value of options.choices) el.add(new Option(value,value));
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
            form.append(wrap);
            return el;
        }
        const number = (name,label,value,min,max) => field(name,label,{type:'number',value,min,max});
        const check = (name,label,value) => field(name,label,{type:'checkbox',optional:true,value});
        const show = (el,visible) => {el.disabled = el.parentElement.hidden = !visible};
        const note = text => {
            const el = document.createElement('div');
            el.className = 'full note';
            el.textContent = text;
            form.append(el);
            return el;
        };
        if (kind!=='storage') field('id','ID',{hint:'自動編號',optional:true}).readOnly = true;
        let collect;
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
                if (rules.length && !same && !confirm('重新啟動服務後，'+rules.join('或')+'的最舊錄影會被永久刪除，無法復原。確定儲存？')) return null;
                return {fields};
            };
        } else if (kind==='camera') {
            const name = field('name','Name',{value:item.id || '',hint:'攝影機名稱'});
            name.maxLength = 100;
            const url = field('url','RTSP',{type:'text',optional:!!original,hint:original?'留空沿用原連線及帳密':'rtsp://帳號:密碼@IP:554/路徑'});
            url.autocomplete = 'off';
            url.spellcheck = false;
            url.parentElement.classList.add('full');
            collect = () => ({
                fields:{name:name.value.trim()},
                ...(url.value.trim()?{connection:{url:url.value.trim()}}:{})
            });
        } else if (kind==='plc') {
            const name = field('name','PLC 名稱',{value:item.id || '',hint:'設備名稱'});
            name.maxLength = 100;
            const station = number('unit','站號（Unit ID）',1,1,255);
            const mode = field('mode','Modbus 模式',{choices:['TCP','RTU'],value:item.serial?'RTU':'TCP'});
            const tcp = field('tcp','IP 與連接埠',{hint:'IP:502'});
            const serial = field('serial','串列埠',{hint:'COM3'});
            const baud = number('baud','鮑率',9600,1,4000000);
            const parity = field('parity','同位元檢查',{choices:['none','even','odd'],value:'none'});
            const stop = number('stop_bits','停止位元',1,1,2);
            const period = number('period_ms','更新週期（ms）',1000,20,86400000);
            const timeout = number('timeout_ms','逾時（ms）',1000,10,60000);
            const gap = number('max_gap','最大位址間隔',0,0,65535);
            const registers = number('max_registers','單次暫存器上限',125,1,125);
            const bits = number('max_bits','單次位元上限',2000,1,2000);
            mode.onchange = () => {
                station.max = mode.value==='TCP'?255:247;
                show(tcp,mode.value==='TCP');
                [serial,baud,parity,stop].forEach(el=>show(el,mode.value==='RTU'));
            };
            mode.onchange();
            collect = () => ({fields:{
                name:name.value.trim(),unit:station.valueAsNumber,
                tcp:tcp.disabled?null:tcp.value.trim(),serial:serial.disabled?null:serial.value.trim(),
                baud:baud.valueAsNumber,parity:parity.value,stop_bits:stop.valueAsNumber,
                period_ms:period.valueAsNumber,timeout_ms:timeout.valueAsNumber,max_gap:gap.valueAsNumber,
                max_registers:registers.valueAsNumber,max_bits:bits.valueAsNumber
            }});
        } else {
            const name = field('name','Tag 名稱',{value:item.id || '',hint:'點位名稱'});
            name.maxLength = 100;
            const binding = field('plc','綁定 PLC',{choices:[]});
            binding.replaceChildren(...Array.from(parent.options, option => option.cloneNode(true)));
            binding.value = parent.value;
            binding.disabled = !!original;
            const table = field('table','Modbus 資料區',{choices:['holding','input','coil','discrete'],value:'holding'});
            const address = number('address','起始位址（從 0 起）',0,0,65535);
            const type = field('kind','資料類型',{choices:['u16','i16','u32','i32','f32','f64','bool','string'],value:'u16'});
            const words = number('words','字串暫存器數',1,1,125);
            const history = field('history_ms','歷史採樣週期（ms）',{type:'number',min:1,max:86400000,optional:true});
            const scale = field('scale','倍率',{type:'number',step:'any',value:1});
            const offset = field('offset','偏移',{type:'number',step:'any',value:0});
            const deadband = field('deadband','歷史死區',{type:'number',step:'any',min:0,value:0});
            const swap = check('swap_bytes','交換位元組');
            const reverse = check('reverse_words','反轉字序');
            const alarm = item.alarm || {};
            note('門檻警報（留空不啟用，門檻使用換算後的工程值）');
            const limits = levels.map(([key,label]) => [key,field(key,label+(key[0]==='h'?'（大於等於）':'（小於等於）'),
                {type:'number',step:'any',optional:true,value:alarm[key]})]);
            const discrete = field('discrete','觸發值',{choices:[],optional:true});
            discrete.replaceChildren(new Option('不啟用',''),new Option('true','true'),new Option('false','false'));
            discrete.value = String(alarm.discrete ?? '');
            const hysteresis = field('hysteresis','遲滯',{type:'number',step:'any',min:0,value:alarm.hysteresis ?? 0});
            const delay = number('delay_ms','觸發延時（ms）',alarm.delay_ms ?? 0,0,86400000);
            const camera = field('camera_id','關聯攝影機',{choices:[],optional:true});
            camera.replaceChildren(new Option('不關聯',''),...data.cameras.map(c=>new Option(c.name || c.id,c.id)));
            camera.value = alarm.camera_id ?? '';
            const pre = number('pre_seconds','警報前錄影（秒）',alarm.pre_seconds ?? 30,0,3600);
            const post = number('post_seconds','警報後錄影（秒）',alarm.post_seconds ?? 60,0,3600);
            note('事件規則：任何類型的點位都可使用，最多 20 條。「僅紀錄」不會響警報，也不需確認。');
            const rules = document.createElement('div');
            rules.className = 'full events';
            form.append(rules);
            const numeric = () => !['bool','string'].includes(type.value);
            const editors = [];
            const ruleEditor = rule => {
                const box = document.createElement('div');
                box.className = 'rule';
                const part = (label,el) => {
                    const wrap = document.createElement('label');
                    wrap.append(label,el);
                    box.append(wrap);
                    return el;
                };
                const input = (type,value,props = {}) => Object.assign(document.createElement('input'),{type,...props,value});
                const choices = (pairs,value) => {
                    const el = document.createElement('select');
                    el.replaceChildren(...pairs.map(([v,text])=>new Option(text,v)));
                    el.value = value;
                    return el;
                };
                const title = part('事件名稱',input('text',rule.name ?? '',{required:true,maxLength:40}));
                const when = part('條件',choices([],''));
                const target = part('比較值',input('text',rule.value ?? '',{maxLength:250}));
                const flag = part('比較值',choices([['true','true'],['false','false']],String(rule.value ?? true)));
                const gap = part('遲滯',input('number',rule.hysteresis ?? 0,{min:0,step:'any',required:true}));
                const wait = part('持續時間（ms）',input('number',rule.delay_ms ?? 0,{min:0,max:86400000,step:1,required:true}));
                const action = part('處理方式',choices([['alarm','警報，需確認'],['record','僅紀錄']],rule.record?'record':'alarm'));
                const cam = part('關聯攝影機',choices([['','不關聯'],...data.cameras.map(c=>[c.id,c.name || c.id])],rule.camera_id ?? ''));
                const before = part('事件前（秒）',input('number',rule.pre_seconds ?? 30,{min:0,max:3600,step:1,required:true}));
                const after = part('事件後（秒）',input('number',rule.post_seconds ?? 60,{min:0,max:3600,step:1,required:true}));
                const update = () => {
                    const keep = when.value || rule.when || (numeric()?'ge':type.value==='bool'?'eq':'change');
                    const allowed = numeric()?['ge','le','eq','ne','change','bad']:['eq','ne','change','bad'];
                    when.replaceChildren(...allowed.map(k=>new Option(whens[k],k)));
                    when.value = allowed.includes(keep)?keep:allowed[0];
                    const op = when.value, compares = !['change','bad'].includes(op);
                    show(flag,compares && type.value==='bool');
                    show(target,compares && type.value!=='bool' || op==='change' && numeric());
                    target.previousSibling.textContent = op==='change'?'最小變化量':'比較值';
                    target.type = numeric()?'number':'text';
                    target.step = 'any';
                    target.required = numeric();
                    show(gap,['ge','le'].includes(op));
                    show(wait,op!=='change');
                    if (op==='change') action.value = 'record';
                    action.disabled = op==='change';
                    show(cam,data.nvr);
                    [before,after].forEach(el=>show(el,!cam.disabled && !!cam.value));
                };
                when.onchange = cam.onchange = update;
                const self = {update,collect:() => {
                    const result = {name:title.value.trim(),when:when.value};
                    if (!flag.disabled) result.value = flag.value==='true';
                    if (!target.disabled) result.value = numeric()?target.valueAsNumber:target.value;
                    if (when.value==='change' && numeric() && !(result.value>0)) throw Error('「'+result.name+'」的最小變化量必須大於 0');
                    if (!gap.disabled && gap.valueAsNumber) result.hysteresis = gap.valueAsNumber;
                    if (!wait.disabled && wait.valueAsNumber) result.delay_ms = wait.valueAsNumber;
                    if (action.value==='record') result.record = true;
                    if (!cam.disabled && cam.value) {
                        if (!before.valueAsNumber && !after.valueAsNumber) throw Error('「'+result.name+'」的前後錄影秒數不可同時為 0');
                        Object.assign(result,{camera_id:cam.value,pre_seconds:before.valueAsNumber,post_seconds:after.valueAsNumber});
                    }
                    return result;
                }};
                box.append(button('移除',() => {box.remove();editors.splice(editors.indexOf(self),1)},'remove'));
                rules.insertBefore(box,more);
                editors.push(self);
                update();
            };
            const more = button('新增事件規則',() => editors.length<20 && ruleEditor({}));
            rules.append(more);
            (item.events || []).forEach(ruleEditor);
            const collectEvents = () => {
                const list = editors.map(e=>e.collect()), used = new Set(['HIHI','HI','LO','LOLO','DISCRETE']);
                for (const {name} of list) {
                    const id = ['HIHI','HI','LO','LOLO','DISCRETE'].includes(name.toUpperCase())?name.toUpperCase():name;
                    if (!name || used.has(id)) throw Error('事件名稱不可空白、重複或使用 HIHI、HI、LO、LOLO、DISCRETE');
                    used.add(id);
                }
                return list.length?list:null;
            };
            const alarmFields = () => {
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
                if (order.some((v,i)=>i && v<=order[i-1])) throw Error('警報門檻必須符合 LOLO < LO < HI < HIHI');
                if (!hysteresis.disabled) rule.hysteresis = hysteresis.valueAsNumber;
                rule.delay_ms = delay.valueAsNumber;
                if (linked) {
                    if (!pre.valueAsNumber && !post.valueAsNumber) throw Error('警報前後錄影秒數不可同時為 0');
                    Object.assign(rule,{camera_id:camera.value,pre_seconds:pre.valueAsNumber,post_seconds:post.valueAsNumber});
                }
                return rule;
            };
            table.onchange = type.onchange = () => {
                type.disabled = ['coil','discrete'].includes(table.value);
                if (type.disabled) type.value = 'bool';
                show(words,type.value==='string');
                [scale,offset,deadband].forEach(el=>show(el,numeric()));
                alarmFields();
                editors.forEach(e=>e.update());
            };
            table.onchange();
            collect = () => ({plc:binding.value,fields:{
                name:name.value.trim(),table:table.value,address:address.valueAsNumber,kind:type.value,
                words:words.disabled?null:words.valueAsNumber,
                history_ms:history.value?history.valueAsNumber:null,scale:scale.disabled?1:scale.valueAsNumber,
                offset:offset.disabled?0:offset.valueAsNumber,deadband:deadband.disabled?0:deadband.valueAsNumber,
                swap_bytes:swap.checked,reverse_words:reverse.checked,alarm:collectAlarm(),events:collectEvents()
            }});
        }
        const actions = document.createElement('div');
        actions.className = 'head full';
        const save = button('儲存',null,'primary');
        save.type = 'submit';
        actions.append(save,button(kind==='storage'?'還原':'取消',()=>select(kind)));
        form.append(actions);
        form.onsubmit = event => {
            event.preventDefault();
            let change;
            try {
                change = collect();
            } catch (err) {
                message.textContent = err.message;
                return;
            }
            if (change) refresh({action:original?'edit':'add',id:original?.id ?? '',...change});
        };
    }
};

