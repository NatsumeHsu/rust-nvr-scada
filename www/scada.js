(()=>{
'use strict';
const svg=(name,attrs={},text)=>{
 const el=document.createElementNS('http://www.w3.org/2000/svg',name);
 for(const [k,x] of Object.entries(attrs))el.setAttribute(k,x);
 if(text!==undefined)el.textContent=text;
 return el;
};
const node=(name,text)=>{const el=document.createElement(name);el.textContent=text;return el};
const stamp=t=>new Date(t).toLocaleString('zh-TW',{hour12:false});
const value=x=>x==null?'—':typeof x==='number'?String(Number(x.toPrecision(7))):String(x);
const ref=t=>t.device+'/'+t.tag;
const note=text=>$('actionMsg').textContent=text;
const mint='#59dbba',red='#ff938a',gray='#a4b7cb';
const board=$('diagram');
let secret='',ws,retry,watchdog,online=false;
let points=new Map(),events=[],alarmKeys=new Set(),selected='',items=[],focus=-1,editing=false,drag;
let trendId=0,lastTrend=0,oldEvents=[],lastAlarm='';
let linking=-1,restored=false;
const layoutKey='scada-layout-v1';
function tab(isScada){
 $('videoPage').hidden=isScada;$('scada').hidden=!isScada;
 $('videoTab').setAttribute('aria-pressed',!isScada);
 $('scadaTab').setAttribute('aria-pressed',isScada);
 if(isScada){stop();if(online)trend()}
}
$('videoTab').onclick=()=>tab(false);
$('scadaTab').onclick=()=>tab(true);
async function request(path,ack){
 const response=await fetch('/api/scada/'+path,{headers:{Authorization:'Bearer '+(ack||secret)},method:ack?'POST':'GET',cache:'no-store'});
 if(!response.ok)throw Error(({401:'SCADA 讀取權杖無效',403:'確認權杖無效或未啟用',404:'未啟用 SCADA API',409:'警報已確認或不存在',413:'資料過多，請縮短查詢時間'})[response.status]||'請求失敗 '+response.status);
 return response.status===204?null:response.json();
}
function status(text,good=false){$('sStatus').textContent=text;$('sStatus').className=good?'ok':'warn'}
function offline(){
 online=false;
 points.forEach(p=>{p.quality='Stale';p.value=null});
 $('bad').textContent=points.size;$('updated').textContent='離線';
 renderTags();renderBoard();
}
function connect(){
 const socket=ws=new WebSocket((location.protocol==='https:'?'wss://':'ws://')+location.host+'/api/scada/ws');
 socket.onopen=()=>socket.send(secret);
 function guard(){clearTimeout(watchdog);watchdog=setTimeout(()=>socket.close(),12000)}
 guard();
 socket.onclose=()=>{
  if(ws!==socket)return;
  clearTimeout(watchdog);offline();status('即時連線中斷，正在重試');
  retry=setTimeout(connect,3000);
 };
 socket.onmessage=e=>{
  if(ws!==socket)return;
  guard();const packet=JSON.parse(e.data);
  if(packet.error){offline();status('資料庫暫時無法使用');return}
  online=true;status('● 即時連線',true);
  points=new Map(packet.tags.map(p=>[ref(p),p]));
  if(!points.has(selected))selected=points.keys().next().value||'';
  events=packet.alarms;
  const active=events.filter(a=>!a.cleared_ms);
  alarmKeys=new Set(active.map(ref));
  $('total').textContent=points.size;$('bad').textContent=packet.tags.filter(p=>p.quality!=='Good').length;
  $('raised').textContent=active.length;$('badge').textContent=active.length||'';
  $('updated').textContent=clock(Date.now());
  if(!restored&&!editing&&points.size){restore();restored=true}
  renderTags();if(!drag)renderBoard();
  const sig=JSON.stringify(events);
  if(sig!==lastAlarm){lastAlarm=sig;oldEvents=[];renderAlarms()}
  if(!$('scada').hidden&&!$('until').value&&Date.now()-lastTrend>5000)trend();
 };
}
$('sLogin').onsubmit=async e=>{
 e.preventDefault();secret=$('sToken').value;
 try{
  await request('tags');$('sToken').value='';$('sLogin').hidden=true;$('sExit').hidden=false;
  status('正在連線…');connect()
 }catch(err){secret='';status(err.message)}
};
$('sExit').onclick=()=>{
 clearTimeout(retry);clearTimeout(watchdog);ws?.close();ws=null;secret='';online=false;
 $('ackToken').value='';$('sLogin').hidden=false;$('sExit').hidden=true;
 points.clear();restored=false;events=[];oldEvents=[];items=[];selected='';focus=-1;lastAlarm='';trendId++;
 $('badge').textContent='';$('plot').replaceChildren();$('trendText').textContent='';$('trendTitle').textContent='歷史趨勢';
 for(const id of ['total','bad','raised','updated'])$(id).textContent='—';
 edit(false);renderTags();renderAlarms();status('已中斷連線');
};
function choose(id,index){
 selected=id;focus=index;renderTags();renderBoard();trend()
}
function renderTags(){
 const list=$('tagList'),filter=$('filterTag').value.toLowerCase();
 const scroll=list.scrollTop;
 if(list.contains(document.activeElement)&&document.activeElement.matches(':active'))return;
 list.replaceChildren();
 for(const [id,p] of points){
  if(!id.toLowerCase().includes(filter))continue;
  const button=node('button',''),quality=node('strong',p.quality);
  quality.className=p.quality==='Good'?'ok':'warn';
  button.append(node('b',p.tag),node('span',value(p.value)),node('small',p.device),quality);
  button.title=id+' · '+value(p.value)+' · '+stamp(p.utc_ms);
  button.setAttribute('aria-pressed',selected===id);
  button.onclick=()=>choose(id,items.findIndex(w=>w.id===id));
  list.append(button);
 }
 list.scrollTop=scroll;
 if(!list.childElementCount)list.append(node('small','沒有符合的資料點'))
}
$('filterTag').oninput=renderTags;
function widget(id,index){return {id,x:24+index%4*220,y:22+Math.floor(index/4)*130,type:'meter',name:'',max:100}}
function restore(){
 let saved;
 try{saved=JSON.parse(localStorage.getItem(layoutKey))}catch{}
 if(Array.isArray(saved)&&saved.length<=40&&saved.every(w=>w&&(!w.links||(Array.isArray(w.links)&&w.links.length<=40))&&typeof w.id==='string'&&typeof w.name==='string'&&Number.isFinite(w.x)&&Number.isFinite(w.y)&&Number.isFinite(w.max)&&w.max>0)){
  items=saved;
 }else items=[...points.keys()].slice(0,12).map(widget)
}
function pipes(){
 board.querySelectorAll('path.pipe').forEach(el=>el.remove());
 items.forEach((a,i)=>{
  if(!Array.isArray(a.links))return;
  for(const j of a.links){
   const b=items[j];
   if(!Number.isInteger(j)||!b||i===j)continue;
   const x=a.x+102,y=a.y+56,xx=b.x+102,yy=b.y+56;
   const d=Math.abs(x-xx)>Math.abs(y-yy)?
    'M'+x+' '+y+' H'+(x+xx)/2+' V'+yy+' H'+xx:
    'M'+x+' '+y+' V'+(y+yy)/2+' H'+xx+' V'+yy;
   board.prepend(svg('path',{d,class:'pipe',stroke:'#5d849f','stroke-width':5,fill:'none','stroke-linejoin':'round'}))
  }
 })
}
function renderBoard(){
 board.replaceChildren();
 items.forEach((w,i)=>{
  const p=points.get(w.id),good=p?.quality==='Good',alarm=alarmKeys.has(w.id);
  const tint=!good?gray:alarm?red:mint;
  const g=svg('g',{transform:'translate('+w.x+' '+w.y+')','data-index':i});
  g.append(svg('rect',{width:205,height:112,rx:11,fill:'#152437',stroke:i===focus?'#f0f8ff':alarm?red:'#354b62','stroke-width':i===focus?2:1}));
  const text=(x,y,label,size,color)=>g.append(svg('text',{x,y,fill:color,'font-size':size},label));
  text(13,24,(w.name||w.id).slice(0,21),14,'#e5efff');
  text(13,67,value(p?.value).slice(0,10),23,tint);
  text(13,96,(p?.quality||'未連結')+(alarm?'  ·  警報':''),13,tint);
  const on=good&&!!p.value;
  if(w.type==='tank'){
   const h=good?Math.max(0,Math.min(1,Number(p.value)/w.max||0))*56:0;
   g.append(svg('rect',{x:155,y:37,width:32,height:59,rx:5,fill:'#09131f',stroke:tint}),svg('rect',{x:158,y:94-h,width:26,height:h,fill:tint}));
  }else if(w.type==='pump'){
   g.append(svg('path',{d:'M142 65 H198 M172 65 V41 H196',stroke:tint,'stroke-width':5,fill:'none'}),svg('circle',{cx:171,cy:66,r:19,stroke:tint,fill:on?tint:'#101925'}),svg('path',{d:'M164 55 L183 66 L164 77 Z',fill:on?'#102032':tint}));
  }else if(w.type==='lamp'){
   g.append(svg('circle',{cx:172,cy:64,r:17,stroke:tint,'stroke-width':3,fill:on?tint:'#09131f'}));
  }else g.append(svg('path',{d:'M159 87v-9m10 9V66m10 21V54m10 33V41',stroke:tint,'stroke-width':5}));
  board.append(g)
 });
 pipes();
 if(!items.length)board.append(svg('text',{x:460,y:210,fill:gray,'text-anchor':'middle'},online?'編輯配置以新增資料點':'等待 SCADA 連線'));
 $('link').disabled=$('remove').disabled=focus<0;
 $('link').textContent=linking<0?'連接圖元':'取消連接';
 $('diagramNote').textContent=linking>=0?'點選另一個圖元新增連線，再次連接相同兩端即可移除':editing?'編輯中 · 點選圖元後拖曳，儲存後於此瀏覽器保留':selected?'目前選取 '+selected:'請選擇資料點';
}
function edit(on){
 editing=on;drag=null;linking=-1;board.classList.toggle('editing',on);
 $('edit').textContent=on?'取消編輯':'編輯配置';
 $('tools').hidden=$('save').hidden=!on;renderBoard();
}
let backup=[];
$('edit').onclick=()=>{
 if(!online)return status('請先連線 SCADA');
 if(!editing)backup=structuredClone(items);else{items=backup;focus=-1}
 edit(!editing);
};
$('save').onclick=()=>{
 try{localStorage.setItem(layoutKey,JSON.stringify(items));edit(false);$('diagramNote').textContent='配置已儲存至本機'}
 catch{$('diagramNote').textContent='瀏覽器無法儲存配置'}
};
$('add').onclick=()=>{
 const max=Number($('maximum').value);
 if(!selected||!Number.isFinite(max)||max<=0||items.length>=40){$('diagramNote').textContent='請選取資料點，確認上限大於 0 且圖元少於 40 個';return}
 const w=widget(selected,items.length%12);linking=-1;
 Object.assign(w,{type:$('shape').value,name:$('caption').value,max});
 items.push(w);focus=items.length-1;$('caption').value='';renderBoard();
};
$('link').onclick=()=>{linking=linking<0?focus:-1;renderBoard()};
$('remove').onclick=()=>{
 if(focus<0)return;
 items.splice(focus,1);
 for(const w of items)if(Array.isArray(w.links))w.links=w.links.filter(j=>j!==focus).map(j=>j>focus?j-1:j);
 focus=linking=-1;renderBoard()
};
function position(e){return new DOMPoint(e.clientX,e.clientY).matrixTransform(board.getScreenCTM().inverse())}
board.onpointerdown=e=>{
 const g=e.target.closest('g');if(!g)return;
 const i=Number(g.dataset.index),w=items[i];
 if(!editing)return choose(w.id,i);
 if(linking>=0){
  if(linking!==i){
   const a=items[Math.min(linking,i)],end=Math.max(linking,i);
   const links=Array.isArray(a.links)?a.links:[];
   a.links=links.includes(end)?links.filter(j=>j!==end):[...links,end];
  }
  linking=-1;renderBoard();return
 }
 const pt=position(e);selected=w.id;focus=i;
 board.setPointerCapture(e.pointerId);
 drag={i,dx:pt.x-w.x,dy:pt.y-w.y};renderBoard();renderTags();
};
board.onpointermove=e=>{
 if(!drag)return;
 const p=position(e),w=items[drag.i];
 w.x=Math.round(Math.max(0,Math.min(715,p.x-drag.dx)));
 w.y=Math.round(Math.max(0,Math.min(308,p.y-drag.dy)));
 board.querySelectorAll('g')[drag.i].setAttribute('transform','translate('+w.x+' '+w.y+')');pipes()
};
board.onpointerup=board.onpointercancel=()=>{if(drag){drag=null;renderBoard();trend()}};
async function trend(){
 const s=points.get(selected),plot=$('plot'),n=++trendId;
 if(!s||!secret)return;
 lastTrend=Date.now();
 const to=$('until').value?new Date($('until').value).getTime():lastTrend+1;
 const from=to-Number($('range').value)*60000;
 $('trendTitle').textContent='歷史趨勢 · '+selected;
 try{
  const rows=await request('history?'+new URLSearchParams({device:s.device,tag:s.tag,from,to}));
  if(n!==trendId)return;
  plot.replaceChildren();
  const valid=r=>r.quality==='Good'&&['number','boolean'].includes(typeof r.value);
  const values=rows.filter(valid).map(r=>Number(r.value));
  if(!values.length){$('trendText').textContent='此區間沒有有效的數值或布林資料';return}
  const low=Math.min(...values),high=Math.max(...values),pad=low===high?1:(high-low)*0.1;
  const x=t=>76+1000*(t-from)/(to-from),y=v=>153-130*(v-low+pad)/(high-low+2*pad);
  const label=(x,y,text,anchor)=>plot.append(svg('text',{x,y,fill:gray,'font-size':13,'text-anchor':anchor},text));
  for(let i=0;i<=4;i++){
   const yy=23+i*32.5;
   plot.append(svg('line',{x1:76,x2:1076,y1:yy,y2:yy,stroke:'#2e4055'}));
   label(68,yy+4,Number((high+pad-(high-low+2*pad)*i/4).toPrecision(4)),'end');
   label(76+i*250,178,clock(from+(to-from)*i/4),i===0?'start':i===4?'end':'middle')
  }
  let d='',move=true;
  for(const r of rows){
   if(!valid(r)){move=true;continue}
   const xx=x(r.utc_ms),yy=y(Number(r.value));
   d+=(move?'M':'L')+xx+' '+yy;move=false;
   if(values.length<=150){
    const dot=svg('circle',{cx:xx,cy:yy,r:3,fill:mint});
    dot.append(svg('title',{},stamp(r.utc_ms)+' · '+value(r.value)));plot.append(dot)
   }
  }
  plot.append(svg('path',{d,fill:'none',stroke:mint,'stroke-width':2}));
  $('trendText').textContent=values.length+' 筆有效值 · 最低 '+value(low)+' · 最高 '+value(high)+' · '+stamp(to);
 }catch(err){if(n===trendId){plot.replaceChildren();$('trendText').textContent=err.message}}
}
$('trendLoad').onclick=$('range').onchange=trend;
$('follow').onclick=()=>{$('until').value='';trend()};
function button(text,action){
 const b=node('button',text);b.onclick=async()=>{
  b.disabled=true;
  try{await action()}catch(err){note(err.message)}finally{b.disabled=false}
 };return b
}
async function ack(a){
 const credential=window.sessionKey||$('ackToken').value;
 if(!credential){$('ackToken').focus();return note('請輸入 SCADA 確認權杖')}
 $('ackToken').value='';
 await request('alarms/'+a.id+'/ack',credential);
 note('已確認警報 #'+a.id);
}
async function camera(a,history){
 if(!key){tab(false);$('token').focus();return msg('請先連線 NVR，再回到警報選取影片')}
 if(!history&&!cameras.includes(a.camera_id))throw Error('攝影機目前未設定');
 const recordings=history?await (await api('/api/events/'+a.id+'/recordings')).json():[];
 if(history&&!recordings.length)throw Error('尚無已完成的事件片段，請待關檔後重試');
 if(![...$('camera').options].some(o=>o.value===a.camera_id))$('camera').add(new Option(a.camera_id,a.camera_id));
 tab(false);stop();query++;$('camera').value=a.camera_id;$('layout').value='1';
 if(!history){recent();search();live();return}
 showClips(recordings,a.video_from_ms,a.video_to_ms);
 const first=recordings[0];
 play(first,Math.max(0,(a.video_from_ms-first.start_utc_ms)/1000));
 $('videoPage').scrollIntoView({block:'start'})
}
function renderAlarms(){
 const body=$('alarmRows'),mode=$('alarmFilter').value;
 body.replaceChildren();
 const seen=new Set();
 for(const a of [...events,...oldEvents]){
  if(seen.has(a.id))continue;
  seen.add(a.id);
  if(mode==='open'&&a.cleared_ms||mode==='unack'&&a.ack_ms||mode==='cleared'&&!a.cleared_ms)continue;
  const tr=document.createElement('tr');
  for(const field of [stamp(a.raised_ms),ref(a),a.level,value(a.raised_value)])tr.append(node('td',field));
  const state=node('td',a.cleared_ms?'已恢復 · '+stamp(a.cleared_ms):'警報中');
  state.className=a.cleared_ms?'ok':'warn';
  const confirm=node('td',a.ack_ms?stamp(a.ack_ms):'');
  if(!a.ack_ms&&window.accountRole!=='viewer')confirm.append(button('確認',()=>ack(a)));
  const cam=node('td',a.camera_id?a.camera_id+' ':'—');
  if(a.camera_id)cam.append(button('即時',()=>camera(a,false)),button('事件回放',()=>camera(a,true)));
  tr.append(state,confirm,cam);body.append(tr);
 }
 $('older').hidden=events.length<2000;
 note('顯示 '+body.childElementCount+' 筆警報');
}
$('alarmFilter').onchange=renderAlarms;
$('older').onclick=async()=>{
 try{
 const data=await request('alarms?offset='+(events.length+oldEvents.length));
 oldEvents.push(...data);renderAlarms();$('older').hidden=data.length<2000
 }catch(err){note(err.message)}
};
})();
