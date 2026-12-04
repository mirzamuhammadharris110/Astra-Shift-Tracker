//! Synthetic immutable transport preparation and receipt persistence.
//! Native-only API. No network, no renderer commands, no real employee admission.
use super::{Store, StoreError, R, Event, replay, draft_payload, invalid};
use rusqlite::{params,Connection,OptionalExtension,TransactionBehavior};
use serde::{Deserialize,Serialize};
use ed25519_dalek::VerifyingKey;
use shift_auth_candidate::receipt::{sha256_hex,verify_staging_receipt,ExpectedReceipt};

pub mod delta;
#[cfg(feature="restricted-context")]
pub mod capture;

const JS_SAFE:i64=9_007_199_254_740_991;
const MAX_DURATION:i64=36*3_600_000;
fn uuid(s:&str)->bool { s.len()==36 && s.bytes().enumerate().all(|(i,b)|if [8,13,18,23].contains(&i){b==b'-'}else{b.is_ascii_digit()||(b'a'..=b'f').contains(&b)}) }
fn digest(s:&str)->bool { s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)) }
#[cfg(not(feature="restricted-context"))]
fn scope_id(s:&str)->bool{demo(s)}
#[cfg(feature="restricted-context")]
fn scope_id(s:&str)->bool{!s.is_empty()&&s.len()<=160&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b"_.:-".contains(&b))}
#[cfg(not(feature="restricted-context"))]
fn demo(s:&str)->bool { s.starts_with("demo-")&&s.len()>5&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_') }
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntheticContext {
    pub organization:String,pub workspace:String,pub subject:String,
    pub employment_id:String,pub device_id:String,pub employment_version:i64,
    pub base_generation:i64,pub timezone:String,
}
impl SyntheticContext {
    fn validate(&self)->R<()> {
        if ![&self.organization,&self.workspace,&self.subject].iter().all(|s|scope_id(s))||
            !uuid(&self.employment_id)||!uuid(&self.device_id)||
            !(1..=JS_SAFE).contains(&self.employment_version)||!(0..=JS_SAFE).contains(&self.base_generation)||
            self.timezone.is_empty()||self.timezone.len()>80||
            !self.timezone.bytes().all(|b|b.is_ascii_alphanumeric()||b"_+-/".contains(&b)) {
            return invalid("INVALID_SYNTHETIC_CONTEXT");
        }Ok(())
    }
    fn scope_digest(&self)->R<String>{
        self.validate()?;
        let bytes=serde_json::to_vec(&[&self.organization,&self.workspace,&self.subject,&self.employment_id,&self.device_id]).map_err(|_|StoreError::Invalid("ENCODING_FAILED"))?;
        Ok(sha256_hex(&bytes))
    }
}
#[derive(Serialize,Deserialize,Debug,Clone,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct WireEvent { id:String,kind:String,at:i64 }
#[derive(Serialize,Deserialize,Debug,Clone,PartialEq,Eq)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Claim {
    claim_id:String,employment_id:String,device_id:String,employment_version:i64,
    base_generation:i64,timezone:String,events:Vec<WireEvent>,
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct FrozenRequest { pub claim_id:String,pub payload:String,pub payload_digest:String,pub scope_digest:String }
#[derive(Debug,Clone,Serialize,PartialEq,Eq)]
pub struct SyncCounts { pub frozen_requests:usize,pub staged_receipts:usize,pub not_yet_receipted:usize }
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct PersistedReceipt {pub claim_id:String,pub receipt_id:String,pub received_at_ms:i64,pub official_attendance_updated:bool}
fn encode(c:&Claim)->R<String>{serde_json::to_string(c).map_err(|_|StoreError::Invalid("ENCODING_FAILED"))}
fn ledger_for(conn:&Connection,shift_id:&str)->R<Vec<Event>> {
    if !uuid(shift_id){return invalid("INVALID_SHIFT_ID");}
    let saved:Option<String>=conn.query_row("SELECT payload FROM sync_drafts WHERE shift_id=?1 AND status='LOCAL_ONLY'",[shift_id],|r|r.get(0)).optional()?;
    let saved=saved.ok_or(StoreError::Invalid("DRAFT_NOT_FOUND"))?;
    let mut stmt=conn.prepare("SELECT id,shift_id,kind,at FROM events WHERE shift_id=?1 ORDER BY seq LIMIT 33")?;
    let events=stmt.query_map([shift_id],|r|Ok(Event{id:r.get(0)?,shift_id:r.get(1)?,kind:r.get(2)?,at:r.get(3)?}))?.collect::<Result<Vec<_>,_>>()?;
    if events.len()<2||events.len()>32||events.iter().any(|e|!uuid(&e.id)){return invalid("INVALID_WIRE_EVENTS");}
    let state=replay(&events)?;
    if state.status!="OFF_SHIFT"||state.completed.len()!=1||state.completed[0].gross_ms<=0||state.completed[0].gross_ms>MAX_DURATION||saved!=draft_payload(&events)?{return invalid("DRAFT_PAYLOAD_CONFLICT");}
    Ok(events)
}
fn load(conn:&Connection,shift_id:&str)->R<Option<(FrozenRequest,Claim)>> {
    let row:Option<(String,String,String)>=conn.query_row("SELECT payload,payload_digest,scope_digest FROM sync_requests WHERE shift_id=?1",[shift_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let Some((payload,payload_digest,scope_digest))=row else{return Ok(None);};
    if payload.len()>16384||!digest(&scope_digest)||sha256_hex(payload.as_bytes())!=payload_digest{return invalid("FROZEN_REQUEST_INTEGRITY");}
    let c:Claim=serde_json::from_str(&payload).map_err(|_|StoreError::Invalid("FROZEN_REQUEST_INTEGRITY"))?;
    if c.claim_id!=shift_id||encode(&c)?!=payload||!uuid(&c.employment_id)||!uuid(&c.device_id){return invalid("FROZEN_REQUEST_INTEGRITY");}
    let events=ledger_for(conn,shift_id)?;
    if c.events.len()!=events.len()||!c.events.iter().zip(events).all(|(a,b)|a.id==b.id&&a.kind==b.kind&&a.at==b.at){return invalid("FROZEN_REQUEST_INTEGRITY");}
    Ok(Some((FrozenRequest{claim_id:shift_id.into(),payload,payload_digest,scope_digest},c)))
}
impl Store {
    /// Freeze request bytes before sending. Context is a synthetic native fixture, not UI or server data.
    /// A future authenticated integration supplies a validated enrollment context. Timezone is syntax-
    /// checked here; actual IANA validation remains server-side. Never regenerate a retry with new context.
    pub fn freeze_request(&mut self,shift_id:&str,context:&SyntheticContext)->R<FrozenRequest>{
        context.validate()?;
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let events=ledger_for(&tx,shift_id)?;
        let c=Claim{claim_id:shift_id.into(),employment_id:context.employment_id.clone(),device_id:context.device_id.clone(),employment_version:context.employment_version,base_generation:context.base_generation,timezone:context.timezone.clone(),events:events.into_iter().map(|e|WireEvent{id:e.id,kind:e.kind,at:e.at}).collect()};
        let payload=encode(&c)?;let scope_digest=context.scope_digest()?;let payload_digest=sha256_hex(payload.as_bytes());
        let candidate=FrozenRequest{claim_id:shift_id.into(),payload,payload_digest,scope_digest};
        if let Some((existing,_))=load(&tx,shift_id)?{
            if existing!=candidate{return invalid("FROZEN_REQUEST_CONFLICT");}
            return Ok(existing);
        }
        tx.execute("INSERT INTO sync_requests(shift_id,payload,payload_digest,scope_digest) VALUES(?1,?2,?3,?4)",params![shift_id,&candidate.payload,&candidate.payload_digest,&candidate.scope_digest])?;
        tx.commit()?;Ok(candidate)
    }
    /// Recover the exact frozen request across restart. Scope comes from independently trusted native context.
    /// Do not rebuild old requests from the latest role/policy revision.
    pub fn pending_frozen_request(&self,shift_id:&str,context:&SyntheticContext)->R<Option<FrozenRequest>> {
        let Some((r,_))=load(&self.conn,shift_id)? else{return Ok(None);};
        if r.scope_digest!=context.scope_digest()? {return invalid("REQUEST_SCOPE_MISMATCH");}
        // Do not treat mere receipt presence as proof of authenticity after restart.
        // Retry remains safe; verify a returned receipt each time.
        Ok(Some(r))
    }
    /// Persist a verified staging receipt atomically. No deletions or official-state mutation.
    /// Issuer key and key ID must be independently trusted by native code.
    pub fn retain_staging_receipt(&mut self,shift_id:&str,context:&SyntheticContext,key_id:&str,issuer:&VerifyingKey,payload:&str,signature:&str,now_ms:i64)->R<PersistedReceipt>{
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (frozen,c)=load(&tx,shift_id)?.ok_or(StoreError::Invalid("FROZEN_REQUEST_NOT_FOUND"))?;
        if frozen.scope_digest!=context.scope_digest()? {return invalid("REQUEST_SCOPE_MISMATCH");}
        let ids:Vec<String>=c.events.into_iter().map(|e|e.id).collect();
        let verified=verify_staging_receipt(payload,signature,ExpectedReceipt{key_id,issuer_key:issuer,claim_id:shift_id,claim_bytes:frozen.payload.as_bytes(),scope_digest:&frozen.scope_digest,event_ids:&ids,now_ms}).map_err(|_|StoreError::Invalid("STAGING_RECEIPT_INVALID"))?;
        let result=PersistedReceipt{claim_id:shift_id.into(),receipt_id:verified.receipt_id().into(),received_at_ms:verified.received_at_ms(),official_attendance_updated:false};
        let prior:Option<(String,i64)>=tx.query_row("SELECT receipt_id,received_at FROM sync_receipts WHERE shift_id=?1",[shift_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((rid,at))=prior{
            if rid!=result.receipt_id||at!=result.received_at_ms{return invalid("STAGING_RECEIPT_CONFLICT");}
            // Refresh the stored evidence only after independently verifying this response.
            tx.execute("UPDATE sync_receipts SET key_id=?1,payload=?2,signature=?3 WHERE shift_id=?4",params![key_id,payload,signature,shift_id])?;
        }else{
            tx.execute("INSERT INTO sync_receipts(shift_id,receipt_id,received_at,key_id,payload,signature) VALUES(?1,?2,?3,?4,?5,?6)",params![shift_id,&result.receipt_id,result.received_at_ms,key_id,payload,signature])?;
        }
        tx.commit()?;Ok(result)
    }
    /// Local diagnostics only; cached receipt rows must be reverified before trust after restart.
    pub fn sync_counts(&self)->R<SyncCounts>{
        let (requests,receipts):(i64,i64)=self.conn.query_row("SELECT (SELECT count(*) FROM sync_requests),(SELECT count(*) FROM sync_receipts)",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
        if requests<receipts||receipts<0{return invalid("SYNC_COUNTS_INVALID");}
        Ok(SyncCounts{frozen_requests:requests as usize,staged_receipts:receipts as usize,not_yet_receipted:(requests-receipts) as usize})
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    use ed25519_dalek::{SigningKey,Signer};
    use serde_json::json;
    const KEY:&str="synthetic-demo-passphrase-not-production";
    const NOW:i64=1_800_000_000_000;
    fn context()->SyntheticContext{SyntheticContext{organization:"demo-org".into(),workspace:"demo-workspace".into(),subject:"demo-subject".into(),employment_id:"00000000-0000-4000-8000-000000000002".into(),device_id:"00000000-0000-4000-8000-000000000003".into(),employment_version:1,base_generation:0,timezone:"Asia/Karachi".into()}}
    fn setup(s:&mut Store)->String{
        s.record("SHIFT_STARTED",NOW-3_600_000).unwrap();let snap=s.record("SHIFT_ENDED",NOW-1000).unwrap();s.prepare_drafts().unwrap();snap.completed[0].shift_id.clone()
    }
    fn key()->SigningKey{SigningKey::from_bytes(&[71;32])}
    fn envelope(f:&FrozenRequest,rid:&str)->(String,String){
        use std::fmt::Write;
        let c:Claim=serde_json::from_str(&f.payload).unwrap();let payload=json!({"version":1,"audience":"shift-staging-v1","keyId":"demo-key","claimId":f.claim_id,"receiptId":rid,"scopeDigest":f.scope_digest,"claimDigest":f.payload_digest,"eventIds":c.events.iter().map(|e|&e.id).collect::<Vec<_>>(),"receivedAtMs":NOW,"status":"REVIEW_REQUIRED","officialAttendanceUpdated":false,"deviceProofVerified":false}).to_string();
        let mut message=b"shift-staging-receipt-v1\0".to_vec();message.extend_from_slice(payload.as_bytes());
        let mut signature=String::new();for b in key().sign(&message).to_bytes(){let _=write!(&mut signature,"{b:02x}");}(payload,signature)
    }
    const RID:&str="00000000-0000-4000-8000-000000000004";
    #[test]fn exact_retry_and_restart(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");let (id,f);
        {let mut s=Store::open(&p,KEY).unwrap();id=setup(&mut s);f=s.freeze_request(&id,&context()).unwrap();assert_eq!(s.freeze_request(&id,&context()).unwrap(),f);}
        let s=Store::open(&p,KEY).unwrap();assert_eq!(s.pending_frozen_request(&id,&context()).unwrap(),Some(f));assert_eq!(s.snapshot().unwrap().pending_count,2);
    }
    #[test]fn changed_revision_cannot_replace_frozen_request(){
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();let id=setup(&mut s);let f=s.freeze_request(&id,&context()).unwrap();
        let mut changed=context();changed.employment_version=2;assert!(matches!(s.freeze_request(&id,&changed),Err(StoreError::Invalid("FROZEN_REQUEST_CONFLICT"))));assert_eq!(s.pending_frozen_request(&id,&changed).unwrap(),Some(f));
        changed.subject="demo-other".into();assert!(matches!(s.pending_frozen_request(&id,&changed),Err(StoreError::Invalid("REQUEST_SCOPE_MISMATCH"))));
    }
    #[test]fn signed_receipt_retained_without_official_approval(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");let id;
        {let mut s=Store::open(&p,KEY).unwrap();id=setup(&mut s);let f=s.freeze_request(&id,&context()).unwrap();let (payload,sig)=envelope(&f,RID);
        let a=s.retain_staging_receipt(&id,&context(),"demo-key",&key().verifying_key(),&payload,&sig,NOW).unwrap();assert!(!a.official_attendance_updated);
        assert_eq!(s.retain_staging_receipt(&id,&context(),"demo-key",&key().verifying_key(),&payload,&sig,NOW).unwrap(),a);}
        let s=Store::open(&p,KEY).unwrap();assert_eq!(s.sync_counts().unwrap(),SyncCounts{frozen_requests:1,staged_receipts:1,not_yet_receipted:0});assert_eq!(s.snapshot().unwrap().pending_count,2);
    }
    #[test]fn tampered_receipt_and_conflicting_receipt_rejected(){
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();let id=setup(&mut s);let f=s.freeze_request(&id,&context()).unwrap();let (p,sig)=envelope(&f,RID);
        assert!(s.retain_staging_receipt(&id,&context(),"demo-key",&key().verifying_key(),&format!("{p} "),&sig,NOW).is_err());assert_eq!(s.sync_counts().unwrap().staged_receipts,0);
        s.retain_staging_receipt(&id,&context(),"demo-key",&key().verifying_key(),&p,&sig,NOW).unwrap();
        let (p2,sig2)=envelope(&f,"00000000-0000-4000-8000-000000000005");
        assert!(matches!(s.retain_staging_receipt(&id,&context(),"demo-key",&key().verifying_key(),&p2,&sig2,NOW),Err(StoreError::Invalid("STAGING_RECEIPT_CONFLICT"))));assert_eq!(s.sync_counts().unwrap().staged_receipts,1);
    }
    #[test]fn receipt_transaction_failure_retains_request(){
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();let id=setup(&mut s);let f=s.freeze_request(&id,&context()).unwrap();let (p,sig)=envelope(&f,RID);
        s.conn.execute_batch("CREATE TRIGGER reject_receipt BEFORE INSERT ON sync_receipts BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;").unwrap();
        assert!(s.retain_staging_receipt(&id,&context(),"demo-key",&key().verifying_key(),&p,&sig,NOW).is_err());assert_eq!(s.sync_counts().unwrap().not_yet_receipted,1);
        assert_eq!(s.pending_frozen_request(&id,&context()).unwrap(),Some(f));assert_eq!(s.snapshot().unwrap().pending_count,2);
    }
    #[test]fn v2_migration_preserves_drafts(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");let id;
        {let mut s=Store::open(&p,KEY).unwrap();id=setup(&mut s);s.conn.execute_batch("DROP TABLE shift_capture_contexts; DROP TABLE sync_changes; DROP TABLE sync_cursors; DROP TABLE workspace_revisions; DROP TABLE sync_receipts; DROP TABLE sync_requests; PRAGMA user_version=2;").unwrap();}
        let mut s=Store::open(&p,KEY).unwrap();assert_eq!(s.snapshot().unwrap().pending_count,2);assert_eq!(s.freeze_request(&id,&context()).unwrap().claim_id,id);
    }
    #[test]fn frozen_payload_corruption_detected(){
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();let id=setup(&mut s);s.freeze_request(&id,&context()).unwrap();s.conn.execute("UPDATE sync_requests SET payload='{}'",[]).unwrap();assert!(matches!(s.pending_frozen_request(&id,&context()),Err(StoreError::Invalid("FROZEN_REQUEST_INTEGRITY"))));
    }
    #[cfg(not(feature="restricted-context"))]
    #[test]fn non_synthetic_context_denied(){
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();let id=setup(&mut s);let mut c=context();c.subject="real-subject".into();assert!(matches!(s.freeze_request(&id,&c),Err(StoreError::Invalid("INVALID_SYNTHETIC_CONTEXT"))));
    }
}
