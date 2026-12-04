"use strict";
const $=id=>document.getElementById(id);
const controls={start:"SHIFT_STARTED",breakStart:"BREAK_STARTED",breakEnd:"BREAK_ENDED",end:"SHIFT_ENDED"};
let state=null,busy=false,timer=null;
const invoke=(command,args={})=>window.__TAURI__.core.invoke(command,args);
const duration=ms=>{const n=Math.max(0,Math.floor(ms/1000));return [Math.floor(n/3600),Math.floor(n/60)%60,n%60].map(x=>String(x).padStart(2,"0")).join(":");};
function tick(){
  if(!state?.active){for(const id of ["clock","gross","break"])$(id).textContent="00:00:00";return;}
  const now=Date.now(),a=state.active;
  if(now<state.last_at){$("clock").textContent="Clock mismatch";return;}
  const gross=now-a.started_at, breaks=a.break_ms+(a.break_started_at===null?0:now-a.break_started_at);
  $("clock").textContent=duration(gross-breaks);$("gross").textContent=duration(gross);$("break").textContent=duration(breaks);
}
function render(){
  $("locked").hidden=!!state;$("dashboard").hidden=!state;
  clearInterval(timer);timer=null;
  $("lock").disabled=busy;$("prepare").disabled=busy;
  if(!state)return;
  $("status").textContent=state.status.replaceAll("_"," ");$("pending").textContent=String(state.pending_count);
  for(const id of Object.keys(controls)) $(id).disabled=busy||!({start:state.status==="OFF_SHIFT",breakStart:state.status==="WORKING",breakEnd:state.status==="ON_BREAK",end:state.status==="WORKING"}[id]);
  const rows=state.completed.slice().reverse().map(e=>{
    const row=document.createElement("tr");
    for(const text of [new Date(e.started_at).toLocaleString(),new Date(e.ended_at).toLocaleString(),duration(e.net_ms),duration(e.break_ms)]){const cell=document.createElement("td");cell.textContent=text;row.append(cell);}
    return row;
  });
  $("history").replaceChildren(...rows);
  tick();if(state.active)timer=setInterval(tick,1000);
}
async function perform(fn){
  if(busy)return;busy=true;$("error").textContent="";$("unlock").querySelector("button").disabled=true;render();
  try{await fn();}catch(e){$("error").textContent=typeof e==="string"?e:"Operation failed. Records were not intentionally reset.";}
  finally{busy=false;$("unlock").querySelector("button").disabled=false;render();}
}
$("unlock").addEventListener("submit",e=>{e.preventDefault();const passphrase=$("key").value;$("key").value="";perform(async()=>{state=await invoke("unlock_demo",{passphrase});});});
$("lock").addEventListener("click",()=>perform(async()=>{await invoke("lock_demo");state=null;$("draftReport").textContent="Prepare completed demo shifts for a future review workflow. Nothing is uploaded.";}));
$("prepare").addEventListener("click",()=>perform(async()=>{
  const r=await invoke("prepare_demo");
  $("draftReport").textContent=r.prepared+" local drafts retained · "+r.created+" newly prepared · "+r.remaining+" remaining · "+r.blocked+" require manual review. Not uploaded.";
}));
for(const [id,kind] of Object.entries(controls))$(id).addEventListener("click",()=>perform(async()=>{state=await invoke("record_demo",{kind});}));
if(!window.__TAURI__?.core?.invoke){$("error").textContent="Open the native demo, not this file in a browser.";$("unlock").querySelector("button").disabled=true;}
