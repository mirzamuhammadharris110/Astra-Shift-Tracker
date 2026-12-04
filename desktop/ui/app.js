"use strict";
const $=id=>document.getElementById(id);
const invoke=(cmd,args={})=>window.__TAURI__.core.invoke(cmd,args);
const controls={start:"SHIFT_STARTED",breakStart:"BREAK_STARTED",breakEnd:"BREAK_ENDED",end:"SHIFT_ENDED"};
const titles={overview:"Overview",history:"Shift history",tasks:"Assignments",notices:"HR inbox",schedule:"Schedule",documents:"Documents",profile:"Career & profile",reports:"Reports & engagement",manage:"Management laboratory",sync:"Synchronization"};
let state=null,records=[],page="overview",busy=false,timer=null,offset=0,nextOffset=null;
const duration=ms=>{const n=Math.max(0,Math.floor(ms/1000));return [Math.floor(n/3600),Math.floor(n/60)%60,n%60].map(x=>String(x).padStart(2,"0")).join(":");};
const dateStr=d=>[d.getFullYear(),String(d.getMonth()+1).padStart(2,"0"),String(d.getDate()).padStart(2,"0")].join("-");
const element=(tag,value,cls)=>{const e=document.createElement(tag);e.textContent=value;if(cls)e.className=cls;return e;};
function metrics(id,values){$(id).replaceChildren(...values.map(([label,value])=>{const box=document.createElement("div");box.append(element("small",label),element("strong",String(value)));return box;}));}
function tick(){if(!state?.active){for(const id of ["clock","gross","break"])$(id).textContent="00:00:00";return;}const a=state.active,now=Date.now();if(now<state.last_at){$("clock").textContent="Clock mismatch";return;}const gross=now-a.started_at,b=a.break_ms+(a.break_started_at===null?0:now-a.break_started_at);$("clock").textContent=duration(gross-b);$("gross").textContent=duration(gross);$("break").textContent=duration(b);}
function render(){
 $("locked").hidden=!!state;$("dashboard").hidden=!state;$("lock").hidden=!state;$("nav").hidden=!state;
 clearInterval(timer);timer=null;
 document.querySelectorAll("button").forEach(b=>b.disabled=busy);
 if(!state)return;
 $("heading").textContent=titles[page];$("status").textContent=state.status.replaceAll("_"," ");$("pending").textContent=String(state.pending_count);
 for(const e of document.querySelectorAll("[data-view]"))e.hidden=e.dataset.view!==page;
 for(const b of document.querySelectorAll("[data-page]"))b.setAttribute("aria-current",b.dataset.page===page?"page":"false");
 for(const id of Object.keys(controls))$(id).disabled=busy||!({start:state.status==="OFF_SHIFT",breakStart:state.status==="WORKING",breakEnd:state.status==="ON_BREAK",end:state.status==="WORKING"}[id]);
 $("prev").disabled=busy||offset===0;$("next").disabled=busy||nextOffset===null;
 tick();if(state.active&&page==="overview")timer=setInterval(tick,1000);
}
async function perform(fn){if(busy)return;busy=true;$("error").textContent="";render();try{await fn();}catch(e){$("error").textContent=typeof e==="string"?e:"Operation failed. No intentional reset performed.";}finally{busy=false;render();}}
function list(id,items,interactive=false){
 const rows=items.map(r=>{const box=document.createElement("article");box.className="item";box.append(element("h3",r.title),element("div",r.kind+" · "+r.status+" · "+r.effective_on+" · rev "+r.version,"meta"),element("p",r.body));if(interactive&&((r.kind==="TASK"&&r.status==="OPEN")||(r.kind==="NOTICE"&&r.status==="UNREAD"))){const b=element("button",r.kind==="TASK"?"Mark complete":"Acknowledge","quiet");b.addEventListener("click",()=>perform(async()=>{await invoke("write_workspace_demo",{change:{kind:r.kind,id:r.id,expected_version:r.version,action:r.kind==="TASK"?"COMPLETE":"ACKNOWLEDGE",title:null,body:null,effective_on:null}});await refresh();}));box.append(b);}return box;});
 $(id).replaceChildren(...(rows.length?rows:[element("p","No local records yet.","muted")]));
}
async function refresh(){
 records=await invoke("workspace_demo");const by=k=>records.filter(r=>r.kind===k);
 list("tasks",by("TASK"),true);list("notices",by("NOTICE"),true);list("schedules",by("SCHEDULE"));list("documents",by("DOCUMENT"));list("profile",by("PROFILE"));list("reports",records.filter(r=>["REPORT","FEEDBACK"].includes(r.kind)));list("management",records.slice().sort((a,b)=>b.recorded_at-a.recorded_at).slice(0,50));list("recent",records.slice().sort((a,b)=>b.recorded_at-a.recorded_at).slice(0,5));
 metrics("summary",[["Pending tasks",by("TASK").filter(r=>r.status==="OPEN").length],["Unread notices",by("NOTICE").filter(r=>r.status==="UNREAD").length],["Recent shifts",state.completed.length]]);
 list("timeline",await invoke("profile_history_demo"));const c=await invoke("sync_counts_demo");metrics("syncCounts",[["Frozen requests (local)",c.frozen_requests],["Cached receipt rows",c.staged_receipts],["Awaiting receipt",c.not_yet_receipted]]);
}
function rangePreset(){
 const now=new Date(),start=new Date(now.getFullYear(),now.getMonth(),now.getDate()),end=new Date(start);const p=$("period").value;if(p==="custom")return;
 if(p==="week")start.setDate(start.getDate()-6);if(p==="month")start.setDate(1);if(p==="year")start.setMonth(0,1);if(p==="all")start.setFullYear(1970,0,1);
 $("from").value=dateStr(start);$("to").value=dateStr(end);
}
async function history(){
 const from=new Date($("from").value+"T00:00:00"),to=new Date($("to").value+"T00:00:00");to.setDate(to.getDate()+1);if(!Number.isFinite(+from)||!Number.isFinite(+to)||+to<=+from)throw "Choose a valid date range.";
 const h=await invoke("history_demo",{from:Math.max(0,+from),to:+to,offset});nextOffset=h.next_offset;metrics("historyMetrics",[["Shifts",h.count],["Net time",duration(h.net_ms)],["Breaks",duration(h.break_ms)]]);
 $("historyRows").replaceChildren(...h.items.map(r=>{const tr=document.createElement("tr");for(const v of [new Date(r.started_at).toLocaleString(),new Date(r.ended_at).toLocaleString(),duration(r.gross_ms),duration(r.break_ms),duration(r.net_ms)])tr.append(element("td",v));return tr;}));$("pageInfo").textContent=h.count?String(offset+1)+"–"+String(offset+h.items.length)+" of "+h.count:"No shifts in this range";
}
$("unlock").addEventListener("submit",e=>{e.preventDefault();const passphrase=$("key").value;$("key").value="";perform(async()=>{state=await invoke("unlock_demo",{passphrase});page="overview";await refresh();});});
$("lock").addEventListener("click",()=>perform(async()=>{await invoke("lock_demo");state=null;records=[];for(const id of ["tasks","notices","schedules","documents","profile","reports","management","recent","timeline","historyRows","summary","syncCounts","historyMetrics"])$(id).replaceChildren();for(const id of ["managerForm","employeeForm"])$(id).reset();$("managerDate").value=$("employeeDate").value=dateStr(new Date());$("draftReport").textContent="Completed shifts remain unresolved.";page="overview";}));
for(const b of document.querySelectorAll("[data-page]"))b.addEventListener("click",()=>perform(async()=>{page=b.dataset.page;if(page==="history"){offset=0;await history();}}));
for(const [id,kind] of Object.entries(controls))$(id).addEventListener("click",()=>perform(async()=>{state=await invoke("record_demo",{kind});await refresh();}));
$("period").addEventListener("change",()=>perform(async()=>{rangePreset();offset=0;await history();}));
$("applyHistory").addEventListener("click",()=>perform(async()=>{offset=0;await history();}));
$("prev").addEventListener("click",()=>perform(async()=>{offset=Math.max(0,offset-100);await history();}));
$("next").addEventListener("click",()=>perform(async()=>{if(nextOffset!==null){offset=nextOffset;await history();}}));
$("managerKind").addEventListener("change",()=>{$("managerBody").placeholder=$("managerKind").value==="DOCUMENT"?"demo-document-reference (not a URL)":"Synthetic details only";});
$("managerForm").addEventListener("submit",e=>{e.preventDefault();perform(async()=>{const kind=$("managerKind").value,existing=kind==="PROFILE"?records.find(r=>r.kind==="PROFILE"):null;await invoke("write_workspace_demo",{change:{kind,id:existing?.id??null,expected_version:existing?.version??0,action:"PUBLISH",title:$("managerTitle").value,body:$("managerBody").value,effective_on:$("managerDate").value}});$("managerTitle").value=$("managerBody").value="";await refresh();});});
$("employeeForm").addEventListener("submit",e=>{e.preventDefault();perform(async()=>{await invoke("write_workspace_demo",{change:{kind:$("employeeKind").value,id:null,expected_version:0,action:"SUBMIT",title:$("employeeTitle").value,body:$("employeeBody").value,effective_on:$("employeeDate").value}});$("employeeTitle").value=$("employeeBody").value="";await refresh();});});
$("prepare").addEventListener("click",()=>perform(async()=>{const r=await invoke("prepare_demo");$("draftReport").textContent=r.prepared+" local drafts · "+r.created+" new · "+r.remaining+" remaining · "+r.blocked+" blocked. Nothing uploaded.";await refresh();}));
rangePreset();$("managerDate").value=$("employeeDate").value=dateStr(new Date());render();
if(!window.__TAURI__?.core?.invoke){$("error").textContent="Open the native engineering application, not this file in a browser.";$("unlock").querySelector("button").disabled=true;}
