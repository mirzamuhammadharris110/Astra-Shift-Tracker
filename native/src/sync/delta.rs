//! Native-only change feed consumer, called after a trusted transport authenticates a response.
//! This candidate is exercised with synthetic transport fixtures; it is not a live HTTP adapter.
use super::{SyntheticContext,uuid,digest,JS_SAFE};
use crate::{Store,R,StoreError,invalid};
use rusqlite::{params,OptionalExtension,TransactionBehavior};
use serde::{Deserialize,Serialize};
use shift_auth_candidate::receipt::sha256_hex;
#[derive(Debug,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Employment{id:String,version:i64,status:String,attendance_generation:i64,attendance_state:String}
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Change{sequence:i64,kind:String,changed_at:String,claim_id:String,receipt_id:String,claim_digest:String,review_outcome:Option<String>,promotion_id:Option<String>,official_attendance_updated:bool}
#[derive(Debug,Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Page{ok:bool,employment:Employment,items:Vec<Change>,next_cursor:i64,has_more:bool}
#[derive(Debug,Clone,Serialize,PartialEq,Eq)]
pub struct Progress{pub cursor:i64,pub employment_version:i64,pub generation:i64,pub applied:usize,pub has_more:bool}
fn scope(context:&SyntheticContext)->R<String>{
    context.validate()?;
    let bytes=serde_json::to_vec(&[&context.organization,&context.workspace,&context.subject,&context.employment_id]).map_err(|_|StoreError::Invalid("ENCODING_FAILED"))?;
    Ok(sha256_hex(&bytes))
}
fn valid_change(c:&Change)->bool{
    c.sequence>=1&&c.sequence<=JS_SAFE&&uuid(&c.claim_id)&&uuid(&c.receipt_id)&&digest(&c.claim_digest)&&
    c.changed_at.len()==24&&c.changed_at.is_ascii()&&c.changed_at.ends_with('Z')&&
    match c.kind.as_str(){
        "CLAIM_STAGED"=>c.review_outcome.is_none()&&c.promotion_id.is_none()&&!c.official_attendance_updated,
        "CLAIM_REVIEWED"=>c.review_outcome.as_deref().is_some_and(|x|["RECOMMEND_RECONCILIATION","REJECT","MANUAL_REVIEW"].contains(&x))&&c.promotion_id.is_none()&&!c.official_attendance_updated,
        "CLAIM_PROMOTED"=>c.review_outcome.is_none()&&c.promotion_id.as_deref().is_some_and(uuid)&&c.official_attendance_updated,
        _=>false
    }
}
impl Store{
    pub fn change_cursor(&self,context:&SyntheticContext)->R<i64>{
        let key=scope(context)?;
        Ok(self.conn.query_row("SELECT cursor FROM sync_cursors WHERE scope_digest=?1",[key],|r|r.get(0)).optional()?.unwrap_or(0))
    }
    /// The transport must authenticate the exact response and verify current enrolled scope
    /// before invoking this native-only method. No JS IPC or user-provided trust flags.
    /// A page and its cursor advance together; change feed is not a staging receipt substitute.
    pub fn apply_authenticated_changes(&mut self,context:&SyntheticContext,after:i64,body:&str)->R<Progress>{
        let key=scope(context)?;
        if body.len()>65536||after<0||after>JS_SAFE{return invalid("CHANGE_PAGE_INVALID");}
        let page:Page=serde_json::from_str(body).map_err(|_|StoreError::Invalid("CHANGE_PAGE_INVALID"))?;
        let e=&page.employment;
        if !page.ok||e.id!=context.employment_id||!(1..=JS_SAFE).contains(&e.version)||!(0..=JS_SAFE).contains(&e.attendance_generation)||
           !["active","notice"].contains(&e.status.as_str())||!["off_clock","on_clock","on_break"].contains(&e.attendance_state.as_str())||
           page.items.len()>50||(page.items.is_empty()&&page.has_more){return invalid("CHANGE_PAGE_INVALID");}
        let mut last=after;
        for c in &page.items{if !valid_change(c)||c.sequence<=last{return invalid("CHANGE_SEQUENCE_INVALID");}last=c.sequence;}
        if page.next_cursor!=last{return invalid("CHANGE_CURSOR_INVALID");}
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let prior:Option<(i64,i64,i64)>=tx.query_row("SELECT cursor,employment_version,generation FROM sync_cursors WHERE scope_digest=?1",[&key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        if prior.map_or(0,|p|p.0)!=after{return invalid("CHANGE_CURSOR_STALE");}
        if prior.is_some_and(|p|e.version<p.1||e.attendance_generation<p.2){return invalid("CHANGE_AUTHORITY_REGRESSION");}
        tx.execute("INSERT OR IGNORE INTO sync_cursors(scope_digest,employment_id,cursor,employment_version,generation,attendance_state) VALUES(?1,?2,0,?3,?4,?5)",params![&key,&e.id,e.version,e.attendance_generation,&e.attendance_state])?;
        for c in &page.items{
            let existing:Option<(String,String,String,String)>=tx.query_row("SELECT kind,receipt_id,claim_digest,payload FROM sync_changes WHERE scope_digest=?1 AND claim_id=?2 ORDER BY sequence DESC LIMIT 1",params![&key,&c.claim_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
            match (c.kind.as_str(),existing){
                ("CLAIM_STAGED",None)=>{},
                ("CLAIM_REVIEWED",Some((kind,rid,hash,_))) if kind=="CLAIM_STAGED"&&rid==c.receipt_id&&hash==c.claim_digest=>{},
                ("CLAIM_PROMOTED",Some((kind,rid,hash,json))) if kind=="CLAIM_REVIEWED"&&rid==c.receipt_id&&hash==c.claim_digest=>{
                    let previous:Change=serde_json::from_str(&json).map_err(|_|StoreError::Invalid("CHANGE_LEDGER_INVALID"))?;
                    if previous.review_outcome.as_deref()!=Some("RECOMMEND_RECONCILIATION"){return invalid("CHANGE_TRANSITION_INVALID");}
                },
                _=>return invalid("CHANGE_TRANSITION_INVALID")
            }
            let local:Option<String>=tx.query_row("SELECT payload_digest FROM sync_requests WHERE shift_id=?1",[&c.claim_id],|r|r.get(0)).optional()?;
            if local.is_some_and(|h|h!=c.claim_digest){return invalid("CHANGE_CLAIM_MISMATCH");}
            let receipt:Option<String>=tx.query_row("SELECT receipt_id FROM sync_receipts WHERE shift_id=?1",[&c.claim_id],|r|r.get(0)).optional()?;
            if receipt.is_some_and(|r|r!=c.receipt_id){return invalid("CHANGE_RECEIPT_MISMATCH");}
            let payload=serde_json::to_string(c).map_err(|_|StoreError::Invalid("ENCODING_FAILED"))?;
            tx.execute("INSERT INTO sync_changes(scope_digest,sequence,claim_id,kind,receipt_id,claim_digest,payload) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![&key,c.sequence,&c.claim_id,&c.kind,&c.receipt_id,&c.claim_digest,payload])?;
        }
        tx.execute("UPDATE sync_cursors SET cursor=?1,employment_version=?2,generation=?3,attendance_state=?4 WHERE scope_digest=?5",params![last,e.version,e.attendance_generation,&e.attendance_state,&key])?;
        tx.commit()?;
        Ok(Progress{cursor:last,employment_version:e.version,generation:e.attendance_generation,applied:page.items.len(),has_more:page.has_more})
    }
}
#[cfg(test)]
mod tests{
 use super::*;
 use serde_json::{json,Value};
 const KEY:&str="synthetic-demo-passphrase-not-production";
 fn ctx()->SyntheticContext{SyntheticContext{organization:"demo-org".into(),workspace:"demo-workspace".into(),subject:"demo-subject".into(),employment_id:"00000000-0000-4000-8000-000000000002".into(),device_id:"00000000-0000-4000-8000-000000000003".into(),employment_version:1,base_generation:0,timezone:"Asia/Karachi".into()}}
 fn change(seq:i64,kind:&str)->Value{json!({"sequence":seq,"kind":kind,"changedAt":"2026-12-04T12:00:00.000Z","claimId":"00000000-0000-4000-8000-000000000007","receiptId":"00000000-0000-4000-8000-000000000008","claimDigest":"a".repeat(64),"reviewOutcome":if kind=="CLAIM_REVIEWED"{Some("RECOMMEND_RECONCILIATION")}else{None},"promotionId":if kind=="CLAIM_PROMOTED"{Some("00000000-0000-4000-8000-000000000009")}else{None},"officialAttendanceUpdated":kind=="CLAIM_PROMOTED"})}
 fn page(items:Vec<Value>,cursor:i64,generation:i64)->String{json!({"ok":true,"employment":{"id":ctx().employment_id,"version":1,"status":"active","attendanceGeneration":generation,"attendanceState":"off_clock"},"items":items,"nextCursor":cursor,"hasMore":false}).to_string()}
 #[test]fn pages_persist_and_scope_isolated(){let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");{let mut s=Store::open(&p,KEY).unwrap();s.apply_authenticated_changes(&ctx(),0,&page(vec![change(4,"CLAIM_STAGED")],4,0)).unwrap();s.apply_authenticated_changes(&ctx(),4,&page(vec![change(7,"CLAIM_REVIEWED"),change(9,"CLAIM_PROMOTED")],9,2)).unwrap();}let s=Store::open(&p,KEY).unwrap();assert_eq!(s.change_cursor(&ctx()).unwrap(),9);let mut other=ctx();other.subject="demo-other".into();assert_eq!(s.change_cursor(&other).unwrap(),0);}
 #[test]fn bad_second_change_rolls_back_entire_page(){let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();assert!(s.apply_authenticated_changes(&ctx(),0,&page(vec![change(4,"CLAIM_STAGED"),change(5,"CLAIM_PROMOTED")],5,2)).is_err());assert_eq!(s.change_cursor(&ctx()).unwrap(),0);let n:i64=s.conn.query_row("SELECT count(*) FROM sync_changes",[],|r|r.get(0)).unwrap();assert_eq!(n,0);}
 #[test]fn rejects_stale_cursor_and_regressed_generation(){let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();s.apply_authenticated_changes(&ctx(),0,&page(vec![change(4,"CLAIM_STAGED")],4,3)).unwrap();assert!(s.apply_authenticated_changes(&ctx(),0,&page(vec![change(4,"CLAIM_STAGED")],4,3)).is_err());assert!(s.apply_authenticated_changes(&ctx(),4,&page(vec![],4,2)).is_err());assert_eq!(s.change_cursor(&ctx()).unwrap(),4);}
 #[test]fn mismatched_receipt_and_false_approval_denied(){let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();s.apply_authenticated_changes(&ctx(),0,&page(vec![change(4,"CLAIM_STAGED")],4,0)).unwrap();let mut c=change(5,"CLAIM_REVIEWED");c["receiptId"]=json!("00000000-0000-4000-8000-000000000099");assert!(s.apply_authenticated_changes(&ctx(),4,&page(vec![c],5,0)).is_err());let mut c=change(5,"CLAIM_REVIEWED");c["officialAttendanceUpdated"]=json!(true);assert!(s.apply_authenticated_changes(&ctx(),4,&page(vec![c],5,0)).is_err());assert_eq!(s.change_cursor(&ctx()).unwrap(),4);}
}
