// Generic synthetic-data-only attendance prototype. Not an official timekeeping authority.
export function normalizeEvent(e) {
  if (!e || typeof e !== "object" || Array.isArray(e)) throw new Error("INVALID_EVENT");
  const allowed = ["id","shiftId","kind","at"];
  if (Object.keys(e).length !== allowed.length || allowed.some(k => !Object.hasOwn(e,k))) throw new Error("INVALID_EVENT_FIELDS");
  for (const k of ["id","shiftId"]) if (typeof e[k] !== "string" || !/^[A-Za-z0-9_-]{1,128}$/.test(e[k])) throw new Error("INVALID_ID");
  if (!["SHIFT_STARTED","BREAK_STARTED","BREAK_ENDED","SHIFT_ENDED"].includes(e.kind)) throw new Error("INVALID_KIND");
  if (!Number.isSafeInteger(e.at) || e.at < 0 || e.at > 8640000000000000) throw new Error("INVALID_TIME");
  return {id:e.id,shiftId:e.shiftId,kind:e.kind,at:e.at};
}

export function replay(events) {
  if (!Array.isArray(events)) throw new Error("INVALID_LEDGER");
  const ids=new Set(), shifts=new Set(), completed=[];
  let active=null, lastAt=-1;
  for (const raw of events) {
    const e=normalizeEvent(raw);
    if(ids.has(e.id)) throw new Error("DUPLICATE_EVENT");
    if(e.at < lastAt) throw new Error("TIME_REGRESSION");
    if(e.kind==="SHIFT_STARTED") {
      if(active) throw new Error("SHIFT_ALREADY_OPEN");
      if(shifts.has(e.shiftId)) throw new Error("SHIFT_ID_REUSED");
      active={shiftId:e.shiftId,startedAt:e.at,breakStartedAt:null,breakMs:0};
      shifts.add(e.shiftId);
    } else {
      if(!active || active.shiftId!==e.shiftId) throw new Error("SHIFT_NOT_OPEN");
      if(e.kind==="BREAK_STARTED") {
        if(active.breakStartedAt!==null) throw new Error("BREAK_ALREADY_OPEN");
        active.breakStartedAt=e.at;
      } else if(e.kind==="BREAK_ENDED") {
        if(active.breakStartedAt===null) throw new Error("BREAK_NOT_OPEN");
        active.breakMs+=e.at-active.breakStartedAt;
        active.breakStartedAt=null;
      } else {
        if(active.breakStartedAt!==null) throw new Error("BREAK_STILL_OPEN");
        const grossMs=e.at-active.startedAt;
        completed.push({shiftId:active.shiftId,startedAt:active.startedAt,endedAt:e.at,grossMs,breakMs:active.breakMs,netMs:grossMs-active.breakMs});
        active=null;
      }
    }
    ids.add(e.id);lastAt=e.at;
  }
  return {status:active?(active.breakStartedAt===null?"WORKING":"ON_BREAK"):"OFF_SHIFT",active,completed,lastAt};
}

export function appendEvent(events, raw) {
  const state=replay(events);
  const e=normalizeEvent(raw);
  const previous=events.find(x=>x.id===e.id);
  if(previous) {
    if(JSON.stringify(normalizeEvent(previous))!==JSON.stringify(e)) throw new Error("EVENT_ID_CONFLICT");
    return {events:events.map(normalizeEvent),state,duplicate:true};
  }
  const next=[...events.map(normalizeEvent),e];
  return {events:next,state:replay(next),duplicate:false};
}

export function livePreview(events, now) {
  const state=replay(events);
  if(!Number.isSafeInteger(now)||now<0||now>8640000000000000||now<state.lastAt) throw new Error("INVALID_PREVIEW_TIME");
  if(!state.active) return {status:"OFF_SHIFT",grossMs:0,breakMs:0,netMs:0,provisional:true};
  const a=state.active;
  const grossMs=now-a.startedAt,breakMs=a.breakMs+(a.breakStartedAt===null?0:now-a.breakStartedAt);
  return {status:state.status,grossMs,breakMs,netMs:grossMs-breakMs,provisional:true};
}

export function partitionOutbox(events, receipts) {
  replay(events);
  if(!Array.isArray(receipts)) throw new Error("INVALID_RECEIPTS");
  const byId=new Map(events.map(e=>[e.id,normalizeEvent(e)])), seen=new Set(), accepted=new Set();
  for(const r of receipts) {
    if(!r||typeof r!=="object"||typeof r.receiptId!=="string"||!r.receiptId.trim()||!["ACCEPTED","REVIEW_REQUIRED","REJECTED"].includes(r.status)) throw new Error("INVALID_RECEIPT");
    const original=byId.get(r.eventId);
    if(!original||seen.has(r.eventId)) throw new Error("UNEXPECTED_RECEIPT");
    if(JSON.stringify(normalizeEvent(r.event))!==JSON.stringify(original)) throw new Error("RECEIPT_EVENT_MISMATCH");
    seen.add(r.eventId);
    if(r.status==="ACCEPTED") accepted.add(r.eventId);
  }
  // The caller must authenticate receipts and persist both partitions atomically.
  // Unaccepted events are retained, not discarded.
  return {acknowledged:events.filter(e=>accepted.has(e.id)).map(normalizeEvent),pending:events.filter(e=>!accepted.has(e.id)).map(normalizeEvent)};
}
