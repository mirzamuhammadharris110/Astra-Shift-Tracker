//! Local encrypted synthetic workspace. Demo actor selection is NOT authorization.
use super::{Store,R,StoreError,Completed,invalid,replay,MAX_TIME};
use rusqlite::{params,OptionalExtension,TransactionBehavior};
use serde::{Serialize,Deserialize};
use uuid::Uuid;
const KINDS:[&str;7]=["TASK","NOTICE","DOCUMENT","SCHEDULE","PROFILE","REPORT","FEEDBACK"];
#[derive(Debug,Clone,Serialize,PartialEq,Eq)]
pub struct Record { pub kind:String,pub id:String,pub version:i64,pub title:String,pub body:String,pub effective_on:String,pub status:String,pub actor:String,pub recorded_at:i64 }
#[derive(Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Write { pub kind:String,pub id:Option<String>,pub expected_version:i64,pub action:String,pub title:Option<String>,pub body:Option<String>,pub effective_on:Option<String> }
#[derive(Debug,Serialize)]
pub struct History { pub count:usize,pub gross_ms:i64,pub break_ms:i64,pub net_ms:i64,pub items:Vec<Completed>,pub next_offset:Option<usize> }
fn date(s:&str)->bool{
    if s.len()!=10||!s.bytes().enumerate().all(|(i,b)|if i==4||i==7{b==b'-'}else{b.is_ascii_digit()}){return false;}
    let y=s[..4].parse::<u32>().unwrap_or(0);let m=s[5..7].parse::<u32>().unwrap_or(0);let d=s[8..].parse::<u32>().unwrap_or(0);
    let max=match m{1|3|5|7|8|10|12=>31,4|6|9|11=>30,2 if y%4==0&&(y%100!=0||y%400==0)=>29,2=>28,_=>0};
    y>=1900&&y<=9999&&d>=1&&d<=max
}
fn map(r:&rusqlite::Row<'_>)->rusqlite::Result<Record>{
    Ok(Record{kind:r.get(0)?,id:r.get(1)?,version:r.get(2)?,title:r.get(3)?,body:r.get(4)?,effective_on:r.get(5)?,status:r.get(6)?,actor:r.get(7)?,recorded_at:r.get(8)?})
}
const COLS:&str="kind,id,version,title,body,effective_on,status,actor,recorded_at";
fn text(s:Option<String>,max:usize,required:bool)->R<String>{
    let s=s.unwrap_or_default().trim().to_owned();
    if s.len()>max||s.contains('\0')||(required&&s.is_empty()){return invalid("WORKSPACE_FIELD_INVALID");}Ok(s)
}
impl Store{
    pub fn workspace_latest(&self)->R<Vec<Record>>{
        let mut st=self.conn.prepare(&format!("SELECT {COLS} FROM workspace_revisions r WHERE NOT EXISTS(SELECT 1 FROM workspace_revisions n WHERE n.kind=r.kind AND n.id=r.id AND n.version>r.version) ORDER BY kind,effective_on DESC,id LIMIT 501"))?;
        let rows=st.query_map([],map)?.collect::<Result<Vec<_>,_>>()?;
        if rows.len()>500{return invalid("WORKSPACE_LIMIT");}Ok(rows)
    }
    pub fn workspace_profile_history(&self)->R<Vec<Record>>{
        let mut st=self.conn.prepare(&format!("SELECT {COLS} FROM workspace_revisions WHERE kind='PROFILE' AND id='demo-profile' ORDER BY version DESC LIMIT 201"))?;
        let rows=st.query_map([],map)?.collect::<Result<Vec<_>,_>>()?;
        if rows.len()>200{return invalid("PROFILE_HISTORY_LIMIT");}Ok(rows)
    }
    pub fn write_workspace(&mut self,w:Write,now:i64)->R<Record>{
        if !KINDS.contains(&w.kind.as_str())||!(0..=MAX_TIME).contains(&now)||w.expected_version<0{return invalid("WORKSPACE_INPUT_INVALID");}
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id=if w.kind=="PROFILE"{"demo-profile".into()}else{w.id.clone().unwrap_or_else(||Uuid::new_v4().to_string())};
        if w.kind!="PROFILE"&&Uuid::parse_str(&id).is_err(){return invalid("WORKSPACE_ID_INVALID");}
        let current=tx.query_row(&format!("SELECT {COLS} FROM workspace_revisions WHERE kind=?1 AND id=?2 ORDER BY version DESC LIMIT 1"),params![&w.kind,&id],map).optional()?;
        if current.as_ref().map_or(0,|r|r.version)!=w.expected_version{return invalid("WORKSPACE_STALE");}
        let count:i64=tx.query_row("SELECT count(*) FROM workspace_revisions",[],|r|r.get(0))?;
        if count>=10_000{return invalid("WORKSPACE_LIMIT");}
        if current.is_none(){
            let total:i64=tx.query_row("SELECT count(*) FROM workspace_revisions WHERE version=1",[],|r|r.get(0))?;
            if total>=500{return invalid("WORKSPACE_LIMIT");}
        }
        let (title,body,effective_on,status,actor)=match w.action.as_str(){
            "PUBLISH" if ["TASK","NOTICE","DOCUMENT","SCHEDULE","PROFILE"].contains(&w.kind.as_str())=>{
                if w.kind!="PROFILE"&&current.is_some(){return invalid("USE_NEW_PUBLICATION");}
                let t=text(w.title,160,true)?;let b=text(w.body,2000,true)?;let d=text(w.effective_on,10,true)?;
                if !date(&d){return invalid("WORKSPACE_DATE_INVALID");}
                if w.kind=="PROFILE" {
                    if w.expected_version>=200||current.as_ref().is_some_and(|r|d<r.effective_on){return invalid("PROFILE_REVISION_INVALID");}
                }
                if w.kind=="DOCUMENT"&&(!b.starts_with("demo-")||b.len()>128||!b.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'-'||c==b'_')){return invalid("DOCUMENT_REFERENCE_ONLY");}
                let status=match w.kind.as_str(){"TASK"=>"OPEN","NOTICE"=>"UNREAD","DOCUMENT"=>"REFERENCE_ONLY","SCHEDULE"=>"PLANNED",_=>"EFFECTIVE"};
                (t,b,d,status.to_owned(),"DEMO_MANAGER")
            }
            "COMPLETE"|"ACKNOWLEDGE"=>{
                let r=current.as_ref().ok_or(StoreError::Invalid("WORKSPACE_RECORD_MISSING"))?;
                let status=match (w.kind.as_str(),w.action.as_str(),r.status.as_str()){("TASK","COMPLETE","OPEN")=>"COMPLETED",("NOTICE","ACKNOWLEDGE","UNREAD")=>"ACKNOWLEDGED",_=>return invalid("WORKSPACE_TRANSITION_INVALID")};
                if w.title.is_some()||w.body.is_some()||w.effective_on.is_some(){return invalid("WORKSPACE_FIELDS_IMMUTABLE");}
                (r.title.clone(),r.body.clone(),r.effective_on.clone(),status.to_owned(),"DEMO_EMPLOYEE")
            }
            "SUBMIT" if ["REPORT","FEEDBACK"].contains(&w.kind.as_str())&&current.is_none()=>{
                let t=text(w.title,160,true)?;let b=text(w.body,2000,true)?;let d=text(w.effective_on,10,true)?;
                if !date(&d){return invalid("WORKSPACE_DATE_INVALID");}
                (t,b,d,"SUBMITTED".into(),"DEMO_EMPLOYEE")
            }
            _=>return invalid("WORKSPACE_ACTION_INVALID")
        };
        let version=w.expected_version+1;
        let r=Record{kind:w.kind,id,version,title,body,effective_on,status,actor:actor.into(),recorded_at:now};
        tx.execute("INSERT INTO workspace_revisions(kind,id,version,title,body,effective_on,status,actor,recorded_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![&r.kind,&r.id,r.version,&r.title,&r.body,&r.effective_on,&r.status,&r.actor,r.recorded_at])?;
        tx.commit()?;Ok(r)
    }
    /// Completed shifts attributed to the selected start instant, not official work-date/payroll.
    pub fn history_window(&self,from:i64,to:i64,offset:usize)->R<History>{
        if from<0||to<=from||to>MAX_TIME||offset>50_000{return invalid("HISTORY_WINDOW_INVALID");}
        let state=replay(&Self::read_events(&self.conn)?)?;
        let mut rows:Vec<Completed>=state.completed.into_iter().filter(|r|r.started_at>=from&&r.started_at<to).collect();
        rows.reverse();
        let count=rows.len();
        let (gross_ms,break_ms,net_ms)=rows.iter().try_fold((0i64,0i64,0i64),|(g,b,n),r|Some((g.checked_add(r.gross_ms)?,b.checked_add(r.break_ms)?,n.checked_add(r.net_ms)?))).ok_or(StoreError::Invalid("HISTORY_OVERFLOW"))?;
        let items=rows.into_iter().skip(offset).take(100).collect::<Vec<_>>();
        let next_offset=if offset+items.len()<count{Some(offset+items.len())}else{None};
        Ok(History{count,gross_ms,break_ms,net_ms,items,next_offset})
    }
}
#[cfg(test)]
mod tests{
 use super::*;
 const KEY:&str="synthetic-demo-passphrase-not-production";
 fn write(kind:&str,action:&str,id:Option<String>,v:i64)->Write{Write{kind:kind.into(),action:action.into(),id,expected_version:v,title:Some("Synthetic title".into()),body:Some(if kind=="DOCUMENT"{"demo-reference".into()}else{"Synthetic details".into()}),effective_on:Some("2026-12-04".into())}}
 fn change(kind:&str,action:&str,r:&Record)->Write{Write{kind:kind.into(),action:action.into(),id:Some(r.id.clone()),expected_version:r.version,title:None,body:None,effective_on:None}}
 #[test]fn workspace_persistence_and_actions(){let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");{let mut s=Store::open(&p,KEY).unwrap();let t=s.write_workspace(write("TASK","PUBLISH",None,0),1).unwrap();let n=s.write_workspace(write("NOTICE","PUBLISH",None,0),2).unwrap();assert_eq!(s.write_workspace(change("TASK","COMPLETE",&t),3).unwrap().status,"COMPLETED");assert_eq!(s.write_workspace(change("NOTICE","ACKNOWLEDGE",&n),4).unwrap().status,"ACKNOWLEDGED");assert!(s.write_workspace(change("TASK","COMPLETE",&t),5).is_err());}let s=Store::open(&p,KEY).unwrap();assert_eq!(s.workspace_latest().unwrap().len(),2);}
 #[test]fn profile_revision_history_preserved(){let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();s.write_workspace(write("PROFILE","PUBLISH",None,0),1).unwrap();let mut w=write("PROFILE","PUBLISH",None,1);w.title=Some("Synthetic new role".into());w.effective_on=Some("2027-01-01".into());s.write_workspace(w,2).unwrap();let a=s.workspace_profile_history().unwrap();assert_eq!(a.len(),2);assert_eq!(a[1].title,"Synthetic title");assert_eq!(a[0].version,2);}
 #[test]fn document_reference_not_external_url(){let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();let mut w=write("DOCUMENT","PUBLISH",None,0);w.body=Some("https://example.invalid".into());assert!(s.write_workspace(w,1).is_err());assert!(s.write_workspace(write("DOCUMENT","PUBLISH",None,0),2).is_ok());}
 #[test]fn invalid_date_and_transition(){assert!(!date("2026-02-29"));assert!(date("2028-02-29"));let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();assert!(s.write_workspace(write("TASK","SUBMIT",None,0),1).is_err());let r=s.write_workspace(write("TASK","PUBLISH",None,0),2).unwrap();let mut w=change("TASK","COMPLETE",&r);w.body=Some("edited".into());assert!(s.write_workspace(w,3).is_err());}
 #[test]fn reports_schedules_feedback(){let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();for (k,a) in [("REPORT","SUBMIT"),("FEEDBACK","SUBMIT"),("SCHEDULE","PUBLISH")]{s.write_workspace(write(k,a,None,0),1).unwrap();}assert_eq!(s.workspace_latest().unwrap().len(),3);}
 #[test]fn history_aggregates_by_start_instant(){let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();s.record("SHIFT_STARTED",1000).unwrap();s.record("BREAK_STARTED",2000).unwrap();s.record("BREAK_ENDED",3000).unwrap();s.record("SHIFT_ENDED",5000).unwrap();let h=s.history_window(0,6000,0).unwrap();assert_eq!((h.count,h.gross_ms,h.break_ms,h.net_ms),(1,4000,1000,3000));assert_eq!(s.history_window(2000,6000,0).unwrap().count,0);}
 #[test]fn v3_migration_keeps_attendance(){let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");{let mut s=Store::open(&p,KEY).unwrap();s.record("SHIFT_STARTED",1000).unwrap();s.conn.execute_batch("DROP TABLE shift_capture_contexts; DROP TABLE sync_changes; DROP TABLE sync_cursors; DROP TABLE workspace_revisions; PRAGMA user_version=3;").unwrap();}let s=Store::open(&p,KEY).unwrap();assert_eq!(s.snapshot().unwrap().status,"WORKING");assert!(s.workspace_latest().unwrap().is_empty());}
}
