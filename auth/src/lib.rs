//! Generic synthetic authorization candidate. Not a live sign-in implementation.
//! This crate is intentionally not wired into the existing demo or production services.
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

pub mod receipt;
pub mod release;

#[cfg(all(feature = "os-vault", any(target_os = "windows", target_os = "linux")))]
pub mod vault;
#[cfg(all(feature = "os-vault", not(any(target_os = "windows", target_os = "linux"))))]
compile_error!("No approved credential vault backend for this platform");

const LEASE_DOMAIN: &[u8] = b"synthetic-shift-lease-v1\0";
const PROOF_DOMAIN: &[u8] = b"synthetic-shift-device-proof-v1\0";
const MAX_LEASE: i64 = 900;
const CLOCK_TOLERANCE: i64 = 30;
const MAX_PAYLOAD: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error { InvalidScope, Payload, Signature, Binding, Expired, Time, Revoked, Random, VaultUnavailable, VaultExists, VaultMissing, VaultConflict }
type R<T> = Result<T, Error>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub organization: String,
    pub subject: String,
    pub employment: String,
    pub device: String,
}
impl Scope {
    pub fn validate(&self) -> R<()> {
        for s in [&self.organization,&self.subject,&self.employment,&self.device] {
            if !s.starts_with("demo-") || s.len() < 6 || s.len() > 64 ||
                !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                return Err(Error::InvalidScope);
            }
        }
        Ok(())
    }
    /// Deterministic namespace. No human names, email addresses or raw IDs in paths.
    pub fn namespace(&self) -> R<String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| Error::InvalidScope)?;
        Ok(hex(&Sha256::digest(bytes)))
    }
}
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(bytes.len()*2);
    for b in bytes { let _ = write!(&mut s, "{b:02x}"); }
    s
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Claims {
    version: u8,
    audience: String,
    scope: Scope,
    device_key: [u8;32],
    nonce: [u8;32],
    issued_at: i64,
    expires_at: i64,
    provisional_attendance: bool,
}
fn message(domain: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut bytes=Vec::with_capacity(domain.len()+payload.len());
    bytes.extend_from_slice(domain); bytes.extend_from_slice(payload); bytes
}
fn proof_message(payload: &[u8], nonce: &[u8;32]) -> Vec<u8> {
    let mut bytes=message(PROOF_DOMAIN,&Sha256::digest(payload));
    bytes.extend_from_slice(nonce); bytes
}
pub fn challenge() -> R<[u8;32]> {
    let mut nonce=[0;32]; getrandom::getrandom(&mut nonce).map_err(|_|Error::Random)?; Ok(nonce)
}
/// The two independent random keys have separate uses. This material must stay in native code.
pub struct DeviceMaterial { signing: SigningKey, database: Zeroizing<[u8;32]> }
impl DeviceMaterial {
    pub fn generate() -> R<Self> {
        let mut seed=Zeroizing::new([0;32]);
        let mut database=Zeroizing::new([0;32]);
        getrandom::getrandom(&mut seed[..]).map_err(|_|Error::Random)?;
        getrandom::getrandom(&mut database[..]).map_err(|_|Error::Random)?;
        Ok(Self { signing: SigningKey::from_bytes(&seed), database })
    }
    pub fn public_key(&self) -> [u8;32] { self.signing.verifying_key().to_bytes() }
    pub fn sign_proof(&self, payload: &[u8], nonce: &[u8;32]) -> R<[u8;64]> {
        if payload.is_empty() || payload.len()>MAX_PAYLOAD { return Err(Error::Payload); }
        Ok(self.signing.sign(&proof_message(payload,nonce)).to_bytes())
    }
    pub fn database_passphrase(&self) -> Zeroizing<String> { Zeroizing::new(hex(&self.database[..])) }
    #[cfg(all(feature="os-vault",any(target_os="windows",target_os="linux")))]
    fn encode(&self) -> Zeroizing<Vec<u8>> {
        let mut out=Zeroizing::new(Vec::with_capacity(64));
        let seed=Zeroizing::new(self.signing.to_bytes());
        out.extend_from_slice(&seed[..]); out.extend_from_slice(&self.database[..]); out
    }
    #[cfg(all(feature="os-vault",any(target_os="windows",target_os="linux")))]
    fn decode(bytes: &[u8]) -> R<Self> {
        if bytes.len()!=64 { return Err(Error::VaultConflict); }
        let mut seed=Zeroizing::new([0;32]); seed.copy_from_slice(&bytes[..32]);
        let mut database=Zeroizing::new([0;32]); database.copy_from_slice(&bytes[32..]);
        Ok(Self{signing:SigningKey::from_bytes(&seed),database})
    }
}
/// All expected values come from a previously authenticated native enrollment, never UI or lease claims.
pub struct Expected<'a> {
    pub scope: &'a Scope,
    pub issuer_key: &'a VerifyingKey,
    pub registered_device_key: [u8;32],
    pub fresh_nonce: [u8;32],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action { RecordAttendance, ReadProtectedData, Administer, Sync, Payroll }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision { ProvisionalAttendanceOnly, Denied }
/// In-memory only; deliberately not serializable. Restart requires a new online admission.
pub struct Session {
    scope: Scope, expires_at: i64, admitted_wall: i64, anchor: Instant,
    revoked: bool, can_record: bool,
}
fn wall_now() -> R<i64> {
    let t=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|Error::Time)?;
    i64::try_from(t.as_secs()).map_err(|_|Error::Time)
}
impl Session {
    /// Caller must obtain a fresh, single-use nonce and pinned issuer key via an authenticated
    /// enrollment/transport, and consume that nonce atomically. This module does not issue leases.
    pub fn admit(payload: &[u8], signature: &[u8;64], device_proof: &[u8;64], expected: Expected<'_>) -> R<Self> {
        Self::admit_at(payload,signature,device_proof,expected,wall_now()?,Instant::now())
    }
    fn admit_at(payload: &[u8], signature: &[u8;64], device_proof: &[u8;64], expected: Expected<'_>, now: i64, anchor: Instant) -> R<Self> {
        expected.scope.validate()?;
        if payload.is_empty() || payload.len()>MAX_PAYLOAD { return Err(Error::Payload); }
        expected.issuer_key.verify_strict(&message(LEASE_DOMAIN,payload),&Signature::from_bytes(signature)).map_err(|_|Error::Signature)?;
        let c: Claims=serde_json::from_slice(payload).map_err(|_|Error::Payload)?;
        if c.version!=1 || c.audience!="synthetic-shift" || &c.scope!=expected.scope ||
            c.device_key!=expected.registered_device_key || c.nonce!=expected.fresh_nonce {
            return Err(Error::Binding);
        }
        if now<0 || c.issued_at<0 || c.issued_at>now || now.saturating_sub(c.issued_at)>CLOCK_TOLERANCE {
            return Err(Error::Time);
        }
        if c.expires_at<=now || c.expires_at.saturating_sub(c.issued_at)>MAX_LEASE {
            return Err(Error::Expired);
        }
        let device=VerifyingKey::from_bytes(&c.device_key).map_err(|_|Error::Binding)?;
        device.verify_strict(&proof_message(payload,&c.nonce),&Signature::from_bytes(device_proof)).map_err(|_|Error::Signature)?;
        Ok(Self { scope:c.scope, expires_at:c.expires_at, admitted_wall:now, anchor, revoked:false, can_record:c.provisional_attendance })
    }
    pub fn scope(&self)->&Scope { &self.scope }
    pub fn revoke(&mut self) { self.revoked=true; }
    pub fn decision(&self, action:Action)->Decision {
        let Ok(now)=wall_now() else { return Decision::Denied; };
        self.decision_at(action,now,self.anchor.elapsed())
    }
    fn decision_at(&self, action:Action, wall:i64, elapsed:Duration)->Decision {
        let Ok(seconds)=i64::try_from(elapsed.as_secs()) else { return Decision::Denied; };
        let projected=self.admitted_wall.saturating_add(seconds);
        if self.revoked || !self.can_record || action!=Action::RecordAttendance ||
            wall<self.admitted_wall || wall.abs_diff(projected)>CLOCK_TOLERANCE as u64 ||
            wall>=self.expires_at || projected>=self.expires_at {
            return Decision::Denied;
        }
        Decision::ProvisionalAttendanceOnly
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW:i64=1_800_000_000;
    fn scope()->Scope { Scope{organization:"demo-org".into(),subject:"demo-person".into(),employment:"demo-employment".into(),device:"demo-device".into()} }
    struct Fixture { issuer:SigningKey,device:SigningKey,claims:Claims,expected_scope:Scope,nonce:[u8;32] }
    impl Fixture {
        fn new()->Self {
            let issuer=SigningKey::from_bytes(&[11;32]); let device=SigningKey::from_bytes(&[22;32]);
            let expected_scope=scope(); let nonce=[33;32];
            let claims=Claims{version:1,audience:"synthetic-shift".into(),scope:expected_scope.clone(),device_key:device.verifying_key().to_bytes(),nonce,issued_at:NOW,expires_at:NOW+900,provisional_attendance:true};
            Self{issuer,device,claims,expected_scope,nonce}
        }
        fn admit_payload(&self,payload:&[u8],bad_issuer:bool,bad_device:bool)->R<Session>{
            let mut sig=self.issuer.sign(&message(LEASE_DOMAIN,payload)).to_bytes();
            let mut proof=self.device.sign(&proof_message(payload,&self.nonce)).to_bytes();
            if bad_issuer { sig[0]^=1; } if bad_device {proof[0]^=1;}
            let key=self.issuer.verifying_key();
            Session::admit_at(payload,&sig,&proof,Expected{scope:&self.expected_scope,issuer_key:&key,registered_device_key:self.device.verifying_key().to_bytes(),fresh_nonce:self.nonce},NOW,Instant::now())
        }
        fn admit(&self)->R<Session>{self.admit_payload(&serde_json::to_vec(&self.claims).unwrap(),false,false)}
    }
    #[test] fn valid_provisional_only(){let f=Fixture::new();let s=f.admit().unwrap();assert_eq!(s.decision_at(Action::RecordAttendance,NOW,Duration::ZERO),Decision::ProvisionalAttendanceOnly);}
    #[test] fn other_actions_denied(){let s=Fixture::new().admit().unwrap();for a in [Action::ReadProtectedData,Action::Administer,Action::Sync,Action::Payroll]{assert_eq!(s.decision_at(a,NOW,Duration::ZERO),Decision::Denied)}}
    #[test] fn tampered_signature(){let f=Fixture::new();assert!(matches!(f.admit_payload(&serde_json::to_vec(&f.claims).unwrap(),true,false),Err(Error::Signature)));}
    #[test] fn wrong_device_proof(){let f=Fixture::new();assert!(matches!(f.admit_payload(&serde_json::to_vec(&f.claims).unwrap(),false,true),Err(Error::Signature)));}
    #[test] fn wrong_device_key(){let mut f=Fixture::new();f.claims.device_key=[55;32];assert!(matches!(f.admit(),Err(Error::Binding)));}
    #[test] fn wrong_organization(){let mut f=Fixture::new();f.claims.scope.organization="demo-other".into();assert!(matches!(f.admit(),Err(Error::Binding)));}
    #[test] fn wrong_employee(){let mut f=Fixture::new();f.claims.scope.subject="demo-other".into();assert!(matches!(f.admit(),Err(Error::Binding)));}
    #[test] fn wrong_employment(){let mut f=Fixture::new();f.claims.scope.employment="demo-other".into();assert!(matches!(f.admit(),Err(Error::Binding)));}
    #[test] fn wrong_device_identifier(){let mut f=Fixture::new();f.claims.scope.device="demo-other".into();assert!(matches!(f.admit(),Err(Error::Binding)));}
    #[test] fn wrong_audience(){let mut f=Fixture::new();f.claims.audience="other".into();assert!(matches!(f.admit(),Err(Error::Binding)));}
    #[test] fn wrong_challenge(){let mut f=Fixture::new();f.claims.nonce=[44;32];assert!(matches!(f.admit(),Err(Error::Binding)));}
    #[test] fn expired_lease(){let mut f=Fixture::new();f.claims.expires_at=NOW;assert!(matches!(f.admit(),Err(Error::Expired)));}
    #[test] fn excessive_lifetime(){let mut f=Fixture::new();f.claims.expires_at=NOW+901;assert!(matches!(f.admit(),Err(Error::Expired)));}
    #[test] fn future_issue(){let mut f=Fixture::new();f.claims.issued_at=NOW+1;assert!(matches!(f.admit(),Err(Error::Time)));}
    #[test] fn stale_issue(){let mut f=Fixture::new();f.claims.issued_at=NOW-31;assert!(matches!(f.admit(),Err(Error::Time)));}
    #[test] fn expiry_while_offline(){let s=Fixture::new().admit().unwrap();assert_eq!(s.decision_at(Action::RecordAttendance,NOW+900,Duration::from_secs(900)),Decision::Denied);}
    #[test] fn wall_rollback_denied(){let s=Fixture::new().admit().unwrap();assert_eq!(s.decision_at(Action::RecordAttendance,NOW-1,Duration::from_secs(1)),Decision::Denied);}
    #[test] fn clock_discrepancy_denied(){let s=Fixture::new().admit().unwrap();assert_eq!(s.decision_at(Action::RecordAttendance,NOW+31,Duration::ZERO),Decision::Denied);}
    #[test] fn revoke_immediately(){let mut s=Fixture::new().admit().unwrap();s.revoke();assert_eq!(s.decision_at(Action::RecordAttendance,NOW,Duration::ZERO),Decision::Denied);}
    #[test] fn no_attendance_grant(){let mut f=Fixture::new();f.claims.provisional_attendance=false;assert_eq!(f.admit().unwrap().decision_at(Action::RecordAttendance,NOW,Duration::ZERO),Decision::Denied);}
    #[test] fn reject_unknown_claim(){let f=Fixture::new();let mut v=serde_json::to_value(&f.claims).unwrap();v["admin"]=serde_json::json!(true);assert!(matches!(f.admit_payload(&serde_json::to_vec(&v).unwrap(),false,false),Err(Error::Payload)));}
    #[test] fn scope_isolation(){let a=scope();let mut b=a.clone();b.subject="demo-different".into();assert_ne!(a.namespace().unwrap(),b.namespace().unwrap());assert_eq!(a.namespace().unwrap().len(),64);}
    #[test] fn reject_non_demo_scope(){let mut s=scope();s.subject="actual-user".into();assert_eq!(s.validate(),Err(Error::InvalidScope));}
    #[test] fn key_generation_and_proof(){let a=DeviceMaterial::generate().unwrap();let b=DeviceMaterial::generate().unwrap();assert_ne!(a.public_key(),b.public_key());assert_ne!(a.database_passphrase().as_str(),b.database_passphrase().as_str());let nonce=challenge().unwrap();let proof=a.sign_proof(b"demo",&nonce).unwrap();assert!(VerifyingKey::from_bytes(&a.public_key()).unwrap().verify_strict(&proof_message(b"demo",&nonce),&Signature::from_bytes(&proof)).is_ok());}
}
