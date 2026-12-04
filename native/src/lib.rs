//! Synthetic-data-only native persistence. Never use for official attendance.
use rusqlite::{params, Connection, TransactionBehavior};
use serde::Serialize;
use std::{path::Path, time::Duration};
use uuid::Uuid;
pub mod sync;
pub mod workspace;

const LIMIT: usize = 50_000;
const MAX_TIME: i64 = 8_640_000_000_000_000;
type R<T> = Result<T, StoreError>;
#[derive(Debug)]
pub enum StoreError { Database(rusqlite::Error), Invalid(&'static str) }
impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self { Self::Database(e) }
}
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Event { pub id: String, pub shift_id: String, pub kind: String, pub at: i64 }
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Active { pub shift_id: String, pub started_at: i64, pub break_started_at: Option<i64>, pub break_ms: i64 }
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Completed { pub shift_id: String, pub started_at: i64, pub ended_at: i64, pub gross_ms: i64, pub break_ms: i64, pub net_ms: i64 }
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Snapshot {
    pub status: &'static str, pub active: Option<Active>, pub completed: Vec<Completed>,
    pub last_at: Option<i64>, pub pending_count: usize, pub provisional: bool,
}
fn invalid<T>(s: &'static str) -> R<T> { Err(StoreError::Invalid(s)) }
fn valid_id(s: &str) -> bool { !s.is_empty() && s.len() <= 128 && s.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'_' || x == b'-') }

pub fn replay(events: &[Event]) -> R<Snapshot> {
    use std::collections::HashSet;
    if events.len() > LIMIT { return invalid("LEDGER_LIMIT"); }
    let mut seen = HashSet::new();
    let mut shifts = HashSet::new();
    let mut active: Option<Active> = None;
    let mut completed = Vec::new();
    let mut last_at = None;
    for e in events {
        if !valid_id(&e.id) || !valid_id(&e.shift_id) { return invalid("INVALID_ID"); }
        if !(0..=MAX_TIME).contains(&e.at) || last_at.is_some_and(|last| e.at < last) { return invalid("INVALID_TIME_ORDER"); }
        if !seen.insert(e.id.as_str()) { return invalid("DUPLICATE_EVENT"); }
        match e.kind.as_str() {
            "SHIFT_STARTED" => {
                if active.is_some() || !shifts.insert(e.shift_id.as_str()) { return invalid("SHIFT_ALREADY_OPEN_OR_REUSED"); }
                active = Some(Active { shift_id: e.shift_id.clone(), started_at: e.at, break_started_at: None, break_ms: 0 });
            }
            "BREAK_STARTED" | "BREAK_ENDED" | "SHIFT_ENDED" => {
                let a = active.as_mut().ok_or(StoreError::Invalid("SHIFT_NOT_OPEN"))?;
                if a.shift_id != e.shift_id { return invalid("SHIFT_MISMATCH"); }
                match e.kind.as_str() {
                    "BREAK_STARTED" => {
                        if a.break_started_at.is_some() { return invalid("BREAK_ALREADY_OPEN"); }
                        a.break_started_at = Some(e.at);
                    }
                    "BREAK_ENDED" => {
                        let start = a.break_started_at.take().ok_or(StoreError::Invalid("BREAK_NOT_OPEN"))?;
                        a.break_ms += e.at - start;
                    }
                    _ => {
                        if a.break_started_at.is_some() { return invalid("BREAK_STILL_OPEN"); }
                        let gross = e.at - a.started_at;
                        completed.push(Completed { shift_id: a.shift_id.clone(), started_at: a.started_at, ended_at: e.at, gross_ms: gross, break_ms: a.break_ms, net_ms: gross - a.break_ms });
                        active = None;
                    }
                }
            }
            _ => return invalid("INVALID_KIND"),
        }
        last_at = Some(e.at);
    }
    let status = match &active { None => "OFF_SHIFT", Some(a) if a.break_started_at.is_some() => "ON_BREAK", _ => "WORKING" };
    Ok(Snapshot { status, active, completed, last_at, pending_count: events.len(), provisional: true })
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DraftReport {
    pub created: usize, pub prepared: usize, pub remaining: usize, pub blocked: usize,
}
#[derive(Serialize)]
struct DraftPayload<'a> { version: u8, shift_id: &'a str, events: &'a [Event] }
fn draft_payload(events: &[Event]) -> R<String> {
    let shift_id = events.first().ok_or(StoreError::Invalid("EMPTY_DRAFT"))?.shift_id.as_str();
    serde_json::to_string(&DraftPayload {version:1,shift_id,events}).map_err(|_|StoreError::Invalid("DRAFT_ENCODING_FAILED"))
}
pub struct Store { conn: Connection }
impl Store {
    pub fn open(path: &Path, passphrase: &str) -> R<Self> {
        if passphrase.len() < 16 || passphrase.len() > 512 || passphrase.contains('\0') { return invalid("INVALID_DEMO_PASSPHRASE"); }
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "key", passphrase)?;
        let cipher: String = conn.query_row("PRAGMA cipher_version", [], |r| r.get(0))?;
        if cipher.trim().is_empty() { return invalid("ENCRYPTION_UNAVAILABLE"); }
        // First authenticated page read. A wrong key is an error, never a reset.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        match version {
            0 => {
                let tables: i64 = tx.query_row("SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'", [], |r| r.get(0))?;
                if tables != 0 { return invalid("UNKNOWN_DATABASE"); }
                tx.execute_batch("CREATE TABLE events (
                    seq INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, shift_id TEXT NOT NULL,
                    kind TEXT NOT NULL CHECK(kind IN ('SHIFT_STARTED','BREAK_STARTED','BREAK_ENDED','SHIFT_ENDED')),
                    at INTEGER NOT NULL CHECK(at BETWEEN 0 AND 8640000000000000)
                ); CREATE TABLE outbox (
                    event_id TEXT PRIMARY KEY NOT NULL REFERENCES events(id),
                    disposition TEXT NOT NULL DEFAULT 'PENDING' CHECK(disposition='PENDING')
                ); PRAGMA user_version=1;")?;
            }
            1 | 2 | 3 | 4 | 5 | 6 => {},
            _ => return invalid("UNKNOWN_SCHEMA_VERSION"),
        }
        if version < 2 {
            tx.execute_batch("CREATE TABLE sync_drafts (
                seq INTEGER PRIMARY KEY,
                shift_id TEXT NOT NULL UNIQUE,
                payload TEXT NOT NULL CHECK(length(payload)<=32768),
                status TEXT NOT NULL DEFAULT 'LOCAL_ONLY' CHECK(status='LOCAL_ONLY')
            ); PRAGMA user_version=2;")?;
        }
        if version < 3 {
            tx.execute_batch("CREATE TABLE sync_requests (
                shift_id TEXT PRIMARY KEY REFERENCES sync_drafts(shift_id) ON DELETE RESTRICT,
                payload TEXT NOT NULL CHECK(length(payload)<=16384),
                payload_digest TEXT NOT NULL CHECK(length(payload_digest)=64),
                scope_digest TEXT NOT NULL CHECK(length(scope_digest)=64)
            ); CREATE TABLE sync_receipts (
                shift_id TEXT PRIMARY KEY REFERENCES sync_requests(shift_id) ON DELETE RESTRICT,
                receipt_id TEXT NOT NULL UNIQUE,
                received_at INTEGER NOT NULL,
                key_id TEXT NOT NULL,
                payload TEXT NOT NULL CHECK(length(payload)<=8192),
                signature TEXT NOT NULL CHECK(length(signature)=128)
            ); PRAGMA user_version=3;")?;
        }
        if version < 4 {
            tx.execute_batch("CREATE TABLE workspace_revisions (
              kind TEXT NOT NULL, id TEXT NOT NULL, version INTEGER NOT NULL CHECK(version>=1),
              title TEXT NOT NULL CHECK(length(title) BETWEEN 1 AND 160),
              body TEXT NOT NULL CHECK(length(body)<=2000), effective_on TEXT NOT NULL,
              status TEXT NOT NULL, actor TEXT NOT NULL CHECK(actor IN ('DEMO_MANAGER','DEMO_EMPLOYEE')),
              recorded_at INTEGER NOT NULL, PRIMARY KEY(kind,id,version)
            ); CREATE INDEX idx_workspace_latest ON workspace_revisions(kind,id,version DESC);
            PRAGMA user_version=4;")?;
        }
        if version < 5 {
            tx.execute_batch("CREATE TABLE sync_cursors (
              scope_digest TEXT PRIMARY KEY,employment_id TEXT NOT NULL,cursor INTEGER NOT NULL CHECK(cursor>=0),
              employment_version INTEGER NOT NULL CHECK(employment_version>=1),
              generation INTEGER NOT NULL CHECK(generation>=0),attendance_state TEXT NOT NULL
            ); CREATE TABLE sync_changes (
              scope_digest TEXT NOT NULL REFERENCES sync_cursors(scope_digest) ON DELETE RESTRICT,
              sequence INTEGER NOT NULL CHECK(sequence>=1),claim_id TEXT NOT NULL,
              kind TEXT NOT NULL CHECK(kind IN ('CLAIM_STAGED','CLAIM_REVIEWED','CLAIM_PROMOTED')),
              receipt_id TEXT NOT NULL,claim_digest TEXT NOT NULL,payload TEXT NOT NULL,
              PRIMARY KEY(scope_digest,sequence),UNIQUE(scope_digest,claim_id,kind)
            ); CREATE INDEX idx_sync_changes_claim ON sync_changes(scope_digest,claim_id,sequence);
            PRAGMA user_version=5;")?;
        }
        if version < 6 {
            tx.execute_batch("CREATE TABLE shift_capture_contexts (
              shift_id TEXT PRIMARY KEY,scope_digest TEXT NOT NULL CHECK(length(scope_digest)=64),
              context_json TEXT NOT NULL CHECK(length(context_json)<=4096)
            ); CREATE INDEX idx_capture_scope ON shift_capture_contexts(scope_digest,shift_id);
            PRAGMA user_version=6;")?;
        }
        tx.commit()?;
        let store = Self { conn };
        store.snapshot()?;
        Ok(store)
    }
    fn read_events(conn: &Connection) -> R<Vec<Event>> {
        let mut stmt = conn.prepare("SELECT id,shift_id,kind,at FROM events ORDER BY seq LIMIT 50001")?;
        let rows = stmt.query_map([], |r| Ok(Event { id: r.get(0)?, shift_id: r.get(1)?, kind: r.get(2)?, at: r.get(3)? }))?;
        let events = rows.collect::<Result<Vec<_>,_>>()?;
        if events.len() > LIMIT { return invalid("LEDGER_LIMIT"); }
        let missing: i64 = conn.query_row("SELECT count(*) FROM events e LEFT JOIN outbox o ON e.id=o.event_id WHERE o.event_id IS NULL", [], |r| r.get(0))?;
        let orphan: i64 = conn.query_row("SELECT count(*) FROM outbox o LEFT JOIN events e ON e.id=o.event_id WHERE e.id IS NULL OR o.disposition!='PENDING'", [], |r| r.get(0))?;
        if missing != 0 || orphan != 0 { return invalid("OUTBOX_INCONSISTENT"); }
        Ok(events)
    }
    pub fn snapshot(&self) -> R<Snapshot> {
        replay(&Self::read_events(&self.conn)?)
    }
    // Retrying identical event IDs is safe; conflicting payloads are rejected.
    // The event and pending outbox row commit in the same transaction.
    pub fn append(&mut self, event: Event) -> R<Snapshot> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut events = Self::read_events(&tx)?;
        if let Some(previous) = events.iter().find(|e| e.id == event.id) {
            if previous != &event { return invalid("EVENT_ID_CONFLICT"); }
            return replay(&events);
        }
        if events.len() >= LIMIT { return invalid("LEDGER_LIMIT"); }
        events.push(event.clone());
        let snapshot = replay(&events)?;
        tx.execute("INSERT INTO events (id,shift_id,kind,at) VALUES (?1,?2,?3,?4)", params![&event.id,&event.shift_id,&event.kind,event.at])?;
        tx.execute("INSERT INTO outbox (event_id) VALUES (?1)", params![&event.id])?;
        tx.commit()?;
        Ok(snapshot)
    }
    /// Explicit synthetic preparation only. Freeze a bounded number of completed shifts.
    /// Existing drafts are checked against the original ledger and never regenerated or deleted.
    /// This is not the final authenticated transport envelope or a server receipt.
    pub fn prepare_drafts(&mut self) -> R<DraftReport> {
        use std::collections::HashMap;
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let events=Self::read_events(&tx)?;
        replay(&events)?;
        let mut stored:HashMap<String,String> = {
            let mut stmt=tx.prepare("SELECT shift_id,payload,status FROM sync_drafts ORDER BY seq LIMIT 50001")?;
            let rows=stmt.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?;
            let mut map=HashMap::new();
            for row in rows {
                let (id,payload,status)=row?;
                if status!="LOCAL_ONLY" || map.insert(id,payload).is_some() || map.len()>LIMIT { return invalid("DRAFT_LEDGER_INCONSISTENT"); }
            }
            map
        };
        let mut report=DraftReport{created:0,prepared:stored.len(),remaining:0,blocked:0};
        let mut start=0;
        for (i,event) in events.iter().enumerate() {
            if event.kind=="SHIFT_STARTED" {start=i;}
            if event.kind!="SHIFT_ENDED" {continue;}
            let batch=&events[start..=i];
            let eligible=batch.len()<=32 && event.at>batch[0].at;
            if let Some(saved)=stored.remove(&event.shift_id) {
                if !eligible || saved!=draft_payload(batch)? {return invalid("DRAFT_PAYLOAD_CONFLICT");}
                continue;
            }
            if !eligible {report.blocked+=1;continue;}
            if report.created>=8 {report.remaining+=1;continue;}
            let payload=draft_payload(batch)?;
            tx.execute("INSERT INTO sync_drafts(shift_id,payload) VALUES(?1,?2)",params![&event.shift_id,payload])?;
            report.created+=1;report.prepared+=1;
        }
        if !stored.is_empty(){return invalid("DRAFT_LEDGER_INCONSISTENT");}
        tx.commit()?;
        Ok(report)
    }
    // Only for the isolated demo; production will require authorized event envelopes.
    pub fn record(&mut self, kind: &str, at: i64) -> R<Snapshot> {
        let current = self.snapshot()?;
        let shift_id = if kind == "SHIFT_STARTED" { Uuid::new_v4().to_string() } else { current.active.ok_or(StoreError::Invalid("SHIFT_NOT_OPEN"))?.shift_id };
        self.append(Event { id: Uuid::new_v4().to_string(), shift_id, kind: kind.to_owned(), at })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "synthetic-demo-passphrase-not-production";
    fn event(id: &str, kind: &str, at: i64) -> Event { Event { id: id.into(), shift_id: "demo-shift".into(), kind: kind.into(), at } }
    #[test] fn restart_recovers_active_break() {
        let d=tempfile::tempdir().unwrap(); let p=d.path().join("demo.db");
        { let mut s=Store::open(&p,KEY).unwrap(); s.append(event("a","SHIFT_STARTED",1000)).unwrap(); s.append(event("b","BREAK_STARTED",2000)).unwrap(); }
        let mut s=Store::open(&p,KEY).unwrap(); let snap=s.snapshot().unwrap();
        assert_eq!(snap.status,"ON_BREAK"); assert_eq!(snap.pending_count,2);
        s.append(event("c","BREAK_ENDED",3000)).unwrap();
        let snap=s.append(event("d","SHIFT_ENDED",5000)).unwrap();
        assert_eq!(snap.completed[0].gross_ms,4000); assert_eq!(snap.completed[0].net_ms,3000);
    }
    #[test] fn encryption_wrong_key_and_plaintext() {
        let d=tempfile::tempdir().unwrap(); let p=d.path().join("demo.db");
        { let mut s=Store::open(&p,KEY).unwrap(); s.append(event("visible-marker","SHIFT_STARTED",1000)).unwrap(); }
        let bytes=std::fs::read(&p).unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3\0"));
        assert!(!bytes.windows(14).any(|x|x==b"visible-marker"));
        assert!(Store::open(&p,"incorrect-demo-passphrase").is_err());
        assert_eq!(std::fs::read(&p).unwrap(),bytes);
        assert_eq!(Store::open(&p,KEY).unwrap().snapshot().unwrap().pending_count,1);
    }
    #[test] fn event_and_outbox_rollback_together() {
        let d=tempfile::tempdir().unwrap(); let p=d.path().join("demo.db");
        let mut s=Store::open(&p,KEY).unwrap();
        s.conn.execute_batch("CREATE TRIGGER reject_outbox BEFORE INSERT ON outbox BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;").unwrap();
        assert!(s.append(event("a","SHIFT_STARTED",1000)).is_err());
        assert_eq!(s.snapshot().unwrap().pending_count,0);
        s.conn.execute_batch("DROP TRIGGER reject_outbox").unwrap();
        assert_eq!(s.append(event("a","SHIFT_STARTED",1000)).unwrap().pending_count,1);
    }
    #[test] fn duplicate_and_conflict() {
        let d=tempfile::tempdir().unwrap(); let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();
        let e=event("a","SHIFT_STARTED",1000);
        assert_eq!(s.append(e.clone()).unwrap(),s.append(e.clone()).unwrap());
        assert!(s.append(event("a","SHIFT_STARTED",2000)).is_err());
        assert_eq!(s.snapshot().unwrap().pending_count,1);
    }
    #[test] fn invalid_transitions_never_commit() {
        let d=tempfile::tempdir().unwrap(); let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();
        assert!(s.append(event("x","BREAK_ENDED",100)).is_err());
        s.append(event("a","SHIFT_STARTED",1000)).unwrap();
        s.append(event("b","BREAK_STARTED",2000)).unwrap();
        assert!(s.append(event("c","SHIFT_ENDED",3000)).is_err());
        assert!(s.append(event("d","BREAK_ENDED",1500)).is_err());
        assert_eq!(s.snapshot().unwrap().pending_count,2);
    }
    #[test] fn unknown_schema_never_reset() {
        let d=tempfile::tempdir().unwrap(); let p=d.path().join("demo.db");
        { let s=Store::open(&p,KEY).unwrap(); s.conn.pragma_update(None,"user_version",99).unwrap(); }
        assert!(matches!(Store::open(&p,KEY),Err(StoreError::Invalid("UNKNOWN_SCHEMA_VERSION"))));
    }
    #[test] fn no_plain_sqlite_fallback() {
        let d=tempfile::tempdir().unwrap(); let p=d.path().join("plain.db");
        { let c=Connection::open(&p).unwrap(); c.execute_batch("CREATE TABLE plaintext(x); INSERT INTO plaintext VALUES(1);").unwrap(); }
        assert!(Store::open(&p,KEY).is_err());
    }
    #[test] fn outbox_missing_fails_closed() {
        let d=tempfile::tempdir().unwrap(); let p=d.path().join("demo.db");
        { let mut s=Store::open(&p,KEY).unwrap(); s.append(event("a","SHIFT_STARTED",1000)).unwrap(); s.conn.execute("DELETE FROM outbox",[]).unwrap(); }
        assert!(matches!(Store::open(&p,KEY),Err(StoreError::Invalid("OUTBOX_INCONSISTENT"))));
    }
    #[test] fn drafts_survive_restart_and_retry() {
        let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");
        {let mut s=Store::open(&p,KEY).unwrap();s.append(event("a","SHIFT_STARTED",1000)).unwrap();s.append(event("b","SHIFT_ENDED",5000)).unwrap();assert_eq!(s.prepare_drafts().unwrap(),DraftReport{created:1,prepared:1,remaining:0,blocked:0});}
        let mut s=Store::open(&p,KEY).unwrap();assert_eq!(s.prepare_drafts().unwrap(),DraftReport{created:0,prepared:1,remaining:0,blocked:0});assert_eq!(s.snapshot().unwrap().pending_count,2);
    }
    #[test] fn open_shift_not_drafted() {
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();
        s.append(event("a","SHIFT_STARTED",1000)).unwrap();assert_eq!(s.prepare_drafts().unwrap().prepared,0);
        assert_eq!(s.snapshot().unwrap().status,"WORKING");
    }
    #[test] fn draft_conflict_detected_and_originals_retained() {
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();
        s.append(event("a","SHIFT_STARTED",1000)).unwrap();s.append(event("b","SHIFT_ENDED",5000)).unwrap();s.prepare_drafts().unwrap();
        s.conn.execute("UPDATE sync_drafts SET payload='altered'",[]).unwrap();
        assert!(matches!(s.prepare_drafts(),Err(StoreError::Invalid("DRAFT_PAYLOAD_CONFLICT"))));assert_eq!(s.snapshot().unwrap().pending_count,2);
    }
    #[test] fn draft_migration_preserves_v1_data() {
        let d=tempfile::tempdir().unwrap();let p=d.path().join("demo.db");
        {let mut s=Store::open(&p,KEY).unwrap();s.append(event("a","SHIFT_STARTED",1000)).unwrap();s.append(event("b","SHIFT_ENDED",5000)).unwrap();s.conn.execute_batch("DROP TABLE shift_capture_contexts; DROP TABLE sync_changes; DROP TABLE sync_cursors; DROP TABLE workspace_revisions; DROP TABLE sync_receipts; DROP TABLE sync_requests; DROP TABLE sync_drafts; PRAGMA user_version=1;").unwrap();}
        let mut s=Store::open(&p,KEY).unwrap();assert_eq!(s.snapshot().unwrap().pending_count,2);assert_eq!(s.prepare_drafts().unwrap().created,1);
    }
    #[test] fn drafts_bounded_and_zero_duration_retained() {
        let d=tempfile::tempdir().unwrap();let mut s=Store::open(&d.path().join("demo.db"),KEY).unwrap();
        for i in 0..11 {let at=1000+i*1000;s.record("SHIFT_STARTED",at).unwrap();s.record("SHIFT_ENDED",at+if i==10 {0}else{500}).unwrap();}
        let a=s.prepare_drafts().unwrap();assert_eq!(a,DraftReport{created:8,prepared:8,remaining:2,blocked:1});
        assert_eq!(s.prepare_drafts().unwrap(),DraftReport{created:2,prepared:10,remaining:0,blocked:1});
        assert_eq!(s.snapshot().unwrap().pending_count,22);
    }
    #[test] fn overnight_elapsed_and_multiple_breaks() {
        let events=[event("a","SHIFT_STARTED",80_000_000),event("b","BREAK_STARTED",82_000_000),event("c","BREAK_ENDED",83_000_000),event("d","BREAK_STARTED",88_000_000),event("e","BREAK_ENDED",89_000_000),event("f","SHIFT_ENDED",100_000_000)];
        let snap=replay(&events).unwrap(); assert_eq!(snap.completed[0].net_ms,18_000_000);
    }
}
