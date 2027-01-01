(() => {
 const byId = id => document.getElementById(id);
 for (const id of ['login','sLogin','ackToken']) byId(id).style.display='none';
 document.body.insertAdjacentHTML('beforeend',`
 <style>
 .account{color:#e6f1f5;background:#142432;border:1px solid #446475;border-radius:14px;padding:24px;max-width:min(90vw,840px)}
 .account::backdrop{background:#03101aeb}
 .account form{display:flex;gap:12px;flex-wrap:wrap}
 .account pre{white-space:pre-wrap;overflow-wrap:anywhere}
 .account output{color:#ffc575}
 #signIn{max-width:310px;flex-direction:column}
 #people button{margin:4px}
 </style>
 <dialog class="account" id="welcome"><h2>登入監控系統</h2>
 <form id="signIn"><input aria-label="帳號" placeholder="帳號" autocomplete="username" name="username" required>
 <input type="password" aria-label="密碼" placeholder="密碼" autocomplete="current-password" name="password" required>
 <button class="primary">登入</button><output></output></form></dialog>
 <dialog class="account" id="consolePanel">
 <button id="closePanel">關閉</button> <button id="reloadPanel">更新</button>
 <h3>主機資源</h3><pre id="resources"></pre>
 <section id="management" hidden><h3>帳號管理</h3>
 <div id="people"></div>
 <p>點選帳號進行編輯，或輸入新帳號。修改後該帳號須重新登入。</p>
 <form id="editUser"><input name="username" required placeholder="帳號" pattern="[A-Za-z0-9_.\\-]{1,48}">
 <select name="role"><option>viewer</option><option>operator</option><option>admin</option></select>
 <input name="password" type="password" autocomplete="new-password" placeholder="新密碼（留空保留）">
 <label><input type="checkbox" name="enabled" checked> 啟用</label>
 <button>儲存</button><output></output></form>
 <h3>最近 100 筆操作（UTC）</h3><pre id="auditList"></pre></section></dialog>`);
 const welcome=byId('welcome'), panel=byId('consolePanel'), edit=byId('editUser');
 welcome.oncancel=e=>e.preventDefault();
 welcome.showModal();
 let role, current;
 async function request(route,data){
  const headers={'Content-Type':'application/json'};
  if(window.sessionKey) headers.Authorization='Bearer '+window.sessionKey;
  const r=await fetch('/api/'+route,{headers,method:data?'POST':'GET',body:JSON.stringify(data)});
  if(r.status===401 && window.sessionKey) location.reload();
  if(!r.ok) throw Error(r.status===429?'嘗試次數過多，請稍後再試':'操作失敗，請檢查帳號、密碼及權限');
  return r;
 }
 async function refresh(){
  try{
   const m=await (await request('system')).json();
   const gb=n=>(n/1e9).toFixed(2)+' GB';
   byId('resources').textContent=m?
    'CPU '+m.cpu_percent.toFixed(1)+'%   記憶體 '+gb(m.ram_used_bytes)+' / '+gb(m.ram_total_bytes)+
    '\n服務累計寫入 '+(m.process_written_bytes==null?'—':gb(m.process_written_bytes))+'\n網路累計 ↓ '+gb(m.rx_bytes)+' ↑ '+gb(m.tx_bytes)+'\n可用空間 '+m.disk_free_bytes.map(([p,n])=>p+' '+gb(n)).join(' · '):'取樣中';
   if(role!=='admin') return;
   byId('management').hidden=false;
   const accounts=await (await request('users')).json();
   byId('people').replaceChildren(...accounts.map(([name,level,on])=>{
    const b=document.createElement('button');
    b.textContent=name+' · '+level+(on?'':'（停用）');
    b.onclick=()=>{edit.reset();edit.elements.username.value=name;edit.elements.role.value=level;edit.elements.enabled.checked=on};
    return b;
   }));
   byId('auditList').textContent=(await (await request('audit')).json()).map(r=>r.join('  ')).join('\n');
  }catch(e){byId('resources').textContent=e.message}
 }
 edit.onsubmit=async e=>{
  e.preventDefault();
  const f=edit.elements, name=f.username.value, out=edit.querySelector('output');
  try{
   await request('users',{name,role:f.role.value,enabled:f.enabled.checked,password:f.password.value||undefined});
   if(name===current)return location.reload();
   edit.reset();out.textContent='已儲存';await refresh();
  }catch(err){out.textContent=err.message}
 };
 byId('closePanel').onclick=()=>panel.close();
 byId('reloadPanel').onclick=refresh;
 byId('signIn').onsubmit=async e=>{
  e.preventDefault();
  const form=e.target;
  try{
   current=form.elements.username.value;
   const login=await (await request('login',{name:current,password:form.elements.password.value})).json();
   form.reset();role=login.role;window.sessionKey=login.token;window.accountRole=role;
   welcome.close();
   for(const [field,id] of [['token','login'],['sToken','sLogin']]){
    byId(field).value=login.token;byId(id).requestSubmit();
   }
   if(role!=='viewer'){
    const button=document.createElement('button');
    button.textContent=role==='admin'?'系統管理':'主機資源';
    button.onclick=()=>{panel.showModal();refresh()};
    byId('exit').before(button);
   }
   byId('exit').onclick=byId('sExit').onclick=async()=>{
    try{await request('logout',{})}finally{location.reload()}
   };
  }catch(err){form.querySelector('output').textContent=err.message}
 };
})();
