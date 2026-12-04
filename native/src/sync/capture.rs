//! Restricted build only. Scope MUST originate from current authenticated server admission.
//! No network credentials or live configuration are provided by this reusable storage module.
use super::{SyntheticContext, FrozenRequest, uuid};
use crate::{Store, R, StoreError, Event, Snapshot, replay, invalid, LIMIT};
use rusqlite::{params,OptionalExtension,TransactionBehavior};
use uuid::Uuid;
use serde::{Serialize,Deserialize};
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureContext {pub identity:SyntheticContext,pub policy_revision:String}
impl CaptureContext{
 fn validate(&self)->R<()>{
  self.identity.validate()?;
  if self.policy_revision.is_empty()||self.policy_revision.len()>128||!self.policy_revision.bytes().all(|b|b.is_ascii_alphanumeric()||b"_.:-".contains(&b)){return invalid("CAPTURE_POLICY_INVALID");}Ok(())
 }
}
fn from_conn(conn:&rusqlite::Connection,id:&str)->R<Option<CaptureContext>>{
 let row:Option<(String,String)>=conn.query_row("SELECT scope_digest,context_json FROM shift_capture_contexts WHERE shift_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
 let Some((scope,json))=row else{return Ok(None);};
 let ctx:CaptureContext=serde_json::from_str(&json).map_err(|_|StoreError::Invalid("CAPTURE_CONTEXT_CORRUPT"))?;
 ctx.validate()?;
 if ctx.identity.scope_digest()?!=scope{return invalid("CAPTURE_CONTEXT_CORRUPT");}
 Ok(Some(ctx))
}
impl Store{
 /// Persist start-time authority witnesses in the same transaction as the first event.
 /// Later role/policy revisions cannot rewrite the original shift's context.
 pub fn record_scoped(&mut self,kind:&str,at:i64,current:&CaptureContext)->R<Snapshot>{
  current.validate()?;
  let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
  let mut events=Self::read_events(&tx)?;
  if events.len()>=LIMIT{return invalid("LEDGER_LIMIT");}
  let state=replay(&events)?;
  let id=if kind=="SHIFT_STARTED"{
    if state.active.is_some(){return invalid("SHIFT_ALREADY_OPEN");}
    let id=Uuid::new_v4().to_string();
    let json=serde_json::to_string(current).map_err(|_|StoreError::Invalid("ENCODING_FAILED"))?;
    tx.execute("INSERT INTO shift_capture_contexts(shift_id,scope_digest,context_json) VALUES(?1,?2,?3)",params![&id,current.identity.scope_digest()?,json])?;
    id
  }else{
    let id=state.active.ok_or(StoreError::Invalid("SHIFT_NOT_OPEN"))?.shift_id;
    let previous=from_conn(&tx,&id)?.ok_or(StoreError::Invalid("CAPTURE_CONTEXT_MISSING"))?;
    if previous.identity.scope_digest()?!=current.identity.scope_digest()?{return invalid("CAPTURE_SCOPE_MISMATCH");}
    id
  };
  let e=Event{id:Uuid::new_v4().to_string(),shift_id:id,kind:kind.into(),at};
  events.push(e.clone());let updated=replay(&events)?;
  tx.execute("INSERT INTO events(id,shift_id,kind,at) VALUES(?1,?2,?3,?4)",params![&e.id,&e.shift_id,&e.kind,e.at])?;
  tx.execute("INSERT INTO outbox(event_id) VALUES(?1)",params![&e.id])?;
  tx.commit()?;Ok(updated)
 }
 /// The private caller supplies freshly admitted scope; payload uses original start witness.
 pub fn freeze_scoped_request(&mut self,id:&str,current:&SyntheticContext)->R<FrozenRequest>{
  if !uuid(id){return invalid("INVALID_SHIFT_ID");}
  let captured=from_conn(&self.conn,id)?.ok_or(StoreError::Invalid("CAPTURE_CONTEXT_MISSING"))?;
  if captured.identity.scope_digest()?!=current.scope_digest()?{return invalid("CAPTURE_SCOPE_MISMATCH");}
  self.freeze_request(id,&captured.identity)
 }
 pub fn scoped_draft_ids(&self,current:&SyntheticContext)->R<Vec<String>>{
  let key=current.scope_digest()?;
  // Staging receipt presence is a local scheduling hint only. Does not prove approval.
  let mut st=self.conn.prepare("SELECT d.shift_id FROM sync_drafts d JOIN shift_capture_contexts c ON c.shift_id=d.shift_id LEFT JOIN sync_receipts r ON r.shift_id=d.shift_id WHERE c.scope_digest=?1 AND r.shift_id IS NULL ORDER BY d.seq LIMIT 8")?;
  let rows=st.query_map([key],|r|r.get(0))?.collect::<Result<Vec<String>,_>>()?;
  Ok(rows)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 const KEY:&str="restricted-context-fixture-only";
 fn ctx()->CaptureContext{CaptureContext{identity:SyntheticContext{organization:"synthetic-org".into(),workspace:"synthetic-workspace".into(),subject:"synthetic-person".into(),employment_id:"00000000-0000-4000-8000-000000000002".into(),device_id:"00000000-0000-4000-8000-000000000003".into(),employment_version:1,base_generation:0,timezone:"Asia/Karachi".into()},policy_revision:"demo-policy-1".into()}}
 #[test]fn original_context_survives_restart_and_revision_change(){
  let d=tempfile::tempdir().unwrap();let p=d.path().join("pilot.db");
  {let mut s=Store::open(&p,KEY).unwrap();s.record_scoped("SHIFT_STARTED",1000,&ctx()).unwrap();}
  let mut s=Store::open(&p,KEY).unwrap();let mut next=ctx();next.identity.employment_version=2;next.identity.base_generation=5;next.policy_revision="demo-policy-2".into();
  let ended=s.record_scoped("SHIFT_ENDED",2000,&next).unwrap();let id=&ended.completed[0].shift_id;s.prepare_drafts().unwrap();
  let r=s.freeze_scoped_request(id,&next.identity).unwrap();let v:serde_json::Value=serde_json::from_str(&r.payload).unwrap();
  assert_eq!(v["employmentVersion"],1);assert_eq!(v["baseGeneration"],0);assert_eq!(s.scoped_draft_ids(&next.identity).unwrap(),vec![id.clone()]);
 }
 #[test]fn scope_switch_cannot_finish_another_shift(){
  let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("pilot.db"),KEY).unwrap();s.record_scoped("SHIFT_STARTED",1000,&ctx()).unwrap();
  let mut wrong=ctx();wrong.identity.subject="synthetic-other".into();assert!(s.record_scoped("SHIFT_ENDED",2000,&wrong).is_err());assert_eq!(s.snapshot().unwrap().status,"WORKING");
 }
 #[test]fn failed_start_is_atomic(){
  let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("pilot.db"),KEY).unwrap();
  s.conn.execute_batch("CREATE TRIGGER fail_start BEFORE INSERT ON outbox BEGIN SELECT RAISE(ABORT,'synthetic failure'); END").unwrap();
  assert!(s.record_scoped("SHIFT_STARTED",1000,&ctx()).is_err());let n:i64=s.conn.query_row("SELECT count(*) FROM shift_capture_contexts",[],|r|r.get(0)).unwrap();assert_eq!(n,0);assert_eq!(s.snapshot().unwrap().status,"OFF_SHIFT");
 }
}
