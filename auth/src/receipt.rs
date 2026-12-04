//! Generic staging receipt verification. No network access or production configuration.
//! Receipts confirm central staging, never official attendance or payroll approval.
use ed25519_dalek::{Signature,VerifyingKey};
use serde::Deserialize;
use sha2::{Digest,Sha256};
use std::collections::HashSet;

const DOMAIN:&[u8]=b"shift-staging-receipt-v1\0";
const MAX_PAYLOAD:usize=8192;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReceiptError { Malformed, Signature, Binding, UnexpectedStatus, InvalidTime }
type R<T>=Result<T,ReceiptError>;
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Payload {
    version:u8,audience:String,key_id:String,claim_id:String,receipt_id:String,
    scope_digest:String,claim_digest:String,event_ids:Vec<String>,received_at_ms:i64,
    status:String,official_attendance_updated:bool,device_proof_verified:bool,
}
/// All expected context is supplied by trusted native code from the immutable request
/// envelope and a verified scope and issuer key, never taken from the received payload.
pub struct ExpectedReceipt<'a> {
    pub key_id:&'a str,
    pub issuer_key:&'a VerifyingKey,
    pub claim_id:&'a str,
    pub claim_bytes:&'a [u8],
    pub scope_digest:&'a str,
    pub event_ids:&'a [String],
    pub now_ms:i64,
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct StagedReceipt {
    receipt_id:String,claim_id:String,claim_digest:String,received_at_ms:i64,
}
impl StagedReceipt {
    pub fn receipt_id(&self)->&str{&self.receipt_id}
    pub fn claim_id(&self)->&str{&self.claim_id}
    pub fn claim_digest(&self)->&str{&self.claim_digest}
    pub fn received_at_ms(&self)->i64{self.received_at_ms}
    pub fn official_attendance_updated(&self)->bool{false}
}
fn uuid(s:&str)->bool{
    s.len()==36&&s.bytes().enumerate().all(|(i,b)|if [8,13,18,23].contains(&i){b==b'-'}else{b.is_ascii_digit()||(b'a'..=b'f').contains(&b)})
}
fn digest(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn key_id(s:&str)->bool{!s.is_empty()&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
fn decode_signature(s:&str)->R<[u8;64]>{
    if s.len()!=128||!s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return Err(ReceiptError::Malformed);}
    let mut out=[0;64];for(i,byte)in out.iter_mut().enumerate(){*byte=u8::from_str_radix(&s[i*2..i*2+2],16).map_err(|_|ReceiptError::Malformed)?;}Ok(out)
}
fn message(payload:&str)->Vec<u8>{
    let mut m=DOMAIN.to_vec();m.extend_from_slice(payload.as_bytes());m
}
pub fn sha256_hex(bytes:&[u8])->String{
    use std::fmt::Write;
    let mut out=String::with_capacity(64);for b in Sha256::digest(bytes){let _=write!(&mut out,"{b:02x}");}out
}
pub fn verify_staging_receipt(payload:&str,signature_hex:&str,expected:ExpectedReceipt<'_>)->R<StagedReceipt>{
    if payload.is_empty()||payload.len()>MAX_PAYLOAD||expected.claim_bytes.is_empty()||expected.claim_bytes.len()>32768||
        !key_id(expected.key_id)||!uuid(expected.claim_id)||!digest(expected.scope_digest)||
        expected.event_ids.len()<2||expected.event_ids.len()>32||
        expected.event_ids.iter().any(|x|!uuid(x))||
        expected.event_ids.iter().collect::<HashSet<_>>().len()!=expected.event_ids.len(){
        return Err(ReceiptError::Malformed);
    }
    let signature=Signature::from_bytes(&decode_signature(signature_hex)?);
    expected.issuer_key.verify_strict(&message(payload),&signature).map_err(|_|ReceiptError::Signature)?;
    let p:Payload=serde_json::from_str(payload).map_err(|_|ReceiptError::Malformed)?;
    if p.version!=1||p.audience!="shift-staging-v1"||p.key_id!=expected.key_id||!uuid(&p.receipt_id)||
        p.claim_id!=expected.claim_id||p.scope_digest!=expected.scope_digest||
        p.claim_digest!=sha256_hex(expected.claim_bytes)||p.event_ids.as_slice()!=expected.event_ids{
        return Err(ReceiptError::Binding);
    }
    // This protocol revision is staging-only and has not certified device proofs.
    if p.status!="REVIEW_REQUIRED"||p.official_attendance_updated||p.device_proof_verified{
        return Err(ReceiptError::UnexpectedStatus);
    }
    if expected.now_ms<0||p.received_at_ms<0||p.received_at_ms>expected.now_ms.saturating_add(300_000){
        return Err(ReceiptError::InvalidTime);
    }
    Ok(StagedReceipt{receipt_id:p.receipt_id,claim_id:p.claim_id,claim_digest:p.claim_digest,received_at_ms:p.received_at_ms})
}
#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer,SigningKey};
    use serde_json::{json,Value};
    const CLAIM:&str="00000000-0000-4000-8000-000000000001";
    const RECEIPT:&str="00000000-0000-4000-8000-000000000002";
    const NOW:i64=1_800_000_000_000;
    const BYTES:&[u8]=b"{\"synthetic\":true}";
    fn ids()->Vec<String>{vec!["00000000-0000-4000-8000-000000000003".into(),"00000000-0000-4000-8000-000000000004".into()]}
    fn scope()->String{sha256_hex(b"synthetic-scope")}
    fn key()->SigningKey{SigningKey::from_bytes(&[77;32])}
    fn base()->Value{json!({"version":1,"audience":"shift-staging-v1","keyId":"demo-key","claimId":CLAIM,"receiptId":RECEIPT,"scopeDigest":scope(),"claimDigest":sha256_hex(BYTES),"eventIds":ids(),"receivedAtMs":NOW,"status":"REVIEW_REQUIRED","officialAttendanceUpdated":false,"deviceProofVerified":false})}
    fn sig(s:&str)->String{let mut out=String::new();for b in key().sign(&message(s)).to_bytes(){use std::fmt::Write;let _=write!(&mut out,"{b:02x}");}out}
    fn verify_with(s:&str,signature:&str,claim_bytes:&[u8])->R<StagedReceipt>{
        verify_staging_receipt(s,signature,ExpectedReceipt{key_id:"demo-key",issuer_key:&key().verifying_key(),claim_id:CLAIM,claim_bytes,scope_digest:&scope(),event_ids:&ids(),now_ms:NOW})
    }
    fn verify(v:Value)->R<StagedReceipt>{let p=v.to_string();verify_with(&p,&sig(&p),BYTES)}
    #[test]fn valid_staged_receipt(){let r=verify(base()).unwrap();assert_eq!(r.receipt_id(),RECEIPT);assert_eq!(r.claim_id(),CLAIM);assert!(!r.official_attendance_updated());}
    #[test]fn old_receipt_remains_verifiable(){let mut v=base();v["receivedAtMs"]=json!(NOW-100_000_000);assert!(verify(v).is_ok());}
    #[test]fn tampered_payload(){let s=base().to_string();let signed=sig(&s);let altered=format!("{s} ");assert_eq!(verify_with(&altered,&signed,BYTES),Err(ReceiptError::Signature));}
    #[test]fn wrong_claim_bytes(){let s=base().to_string();assert_eq!(verify_with(&s,&sig(&s),b"changed"),Err(ReceiptError::Binding));}
    #[test]fn wrong_claim_id(){let mut v=base();v["claimId"]=json!(RECEIPT);assert_eq!(verify(v),Err(ReceiptError::Binding));}
    #[test]fn wrong_scope(){let mut v=base();v["scopeDigest"]=json!(sha256_hex(b"other"));assert_eq!(verify(v),Err(ReceiptError::Binding));}
    #[test]fn wrong_key_id(){let mut v=base();v["keyId"]=json!("different");assert_eq!(verify(v),Err(ReceiptError::Binding));}
    #[test]fn wrong_audience(){let mut v=base();v["audience"]=json!("auth");assert_eq!(verify(v),Err(ReceiptError::Binding));}
    #[test]fn wrong_event_order(){let mut v=base();let mut list=ids();list.reverse();v["eventIds"]=json!(list);assert_eq!(verify(v),Err(ReceiptError::Binding));}
    #[test]fn missing_event(){let mut v=base();v["eventIds"]=json!([ids()[0]]);assert_eq!(verify(v),Err(ReceiptError::Binding));}
    #[test]fn approved_status_rejected(){let mut v=base();v["status"]=json!("ACCEPTED");assert_eq!(verify(v),Err(ReceiptError::UnexpectedStatus));}
    #[test]fn official_mutation_rejected(){let mut v=base();v["officialAttendanceUpdated"]=json!(true);assert_eq!(verify(v),Err(ReceiptError::UnexpectedStatus));}
    #[test]fn unsupported_device_proof_rejected(){let mut v=base();v["deviceProofVerified"]=json!(true);assert_eq!(verify(v),Err(ReceiptError::UnexpectedStatus));}
    #[test]fn future_receipt_rejected(){let mut v=base();v["receivedAtMs"]=json!(NOW+300_001);assert_eq!(verify(v),Err(ReceiptError::InvalidTime));}
    #[test]fn unknown_field_rejected(){let mut v=base();v["admin"]=json!(true);assert_eq!(verify(v),Err(ReceiptError::Malformed));}
    #[test]fn malformed_signature_rejected(){let s=base().to_string();assert_eq!(verify_with(&s,"not-a-signature",BYTES),Err(ReceiptError::Malformed));}
    #[test]fn wrong_issuer_rejected(){let s=base().to_string();let wrong=SigningKey::from_bytes(&[88;32]);let result=verify_staging_receipt(&s,&sig(&s),ExpectedReceipt{key_id:"demo-key",issuer_key:&wrong.verifying_key(),claim_id:CLAIM,claim_bytes:BYTES,scope_digest:&scope(),event_ids:&ids(),now_ms:NOW});assert_eq!(result,Err(ReceiptError::Signature));}
}
