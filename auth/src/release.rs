//! Offline release integrity candidate. No download, update or installation side effects.
use ed25519_dalek::{Signature,VerifyingKey};
use serde::Deserialize;
use sha2::{Digest,Sha256};
use std::io::Read;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReleaseError{Manifest,Signature,Version,Platform,Integrity,Io}
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct Manifest{version:u64,platform:String,artifact:String,size:u64,sha256:String,key_id:String}
pub struct VerifiedRelease{pub version:u64,pub artifact:String,size:u64,digest:String}
pub fn verify_manifest(payload:&[u8],signature:&[u8;64],key:&VerifyingKey,expected_key_id:&str,platform:&str,installed_version:u64)->Result<VerifiedRelease,ReleaseError>{
 if payload.is_empty()||payload.len()>4096{return Err(ReleaseError::Manifest);}
 let mut msg=b"shift-engineering-release-v1\0".to_vec();msg.extend_from_slice(payload);
 key.verify_strict(&msg,&Signature::from_bytes(signature)).map_err(|_|ReleaseError::Signature)?;
 let m:Manifest=serde_json::from_slice(payload).map_err(|_|ReleaseError::Manifest)?;
 if m.key_id!=expected_key_id||m.size==0||m.size>2_000_000_000||m.sha256.len()!=64||!m.sha256.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))||
    m.artifact.is_empty()||m.artifact.len()>128||m.artifact.starts_with('.')||!m.artifact.bytes().all(|b|b.is_ascii_alphanumeric()||b"._-".contains(&b)){return Err(ReleaseError::Manifest);}
 if m.version<=installed_version{return Err(ReleaseError::Version);}
 if m.platform!=platform||!["windows-x64","linux-x64"].contains(&platform){return Err(ReleaseError::Platform);}
 Ok(VerifiedRelease{version:m.version,artifact:m.artifact,size:m.size,digest:m.sha256})
}
impl VerifiedRelease{
 pub fn verify_bytes(&self,mut input:impl Read)->Result<(),ReleaseError>{
  use std::fmt::Write;
  let mut h=Sha256::new();let mut total=0u64;let mut buf=[0u8;32768];
  loop{let n=input.read(&mut buf).map_err(|_|ReleaseError::Io)?;if n==0{break;}total=total.checked_add(n as u64).ok_or(ReleaseError::Integrity)?;if total>self.size{return Err(ReleaseError::Integrity);}h.update(&buf[..n]);}
  let mut digest=String::new();for b in h.finalize(){let _=write!(&mut digest,"{b:02x}");}
  if total!=self.size||digest!=self.digest{return Err(ReleaseError::Integrity);}Ok(())
 }
}
#[cfg(test)]
mod tests{
 use super::*;use ed25519_dalek::{SigningKey,Signer};use serde_json::json;
 fn manifest(bytes:&[u8],v:u64,platform:&str,artifact:&str)->(Vec<u8>,[u8;64],VerifyingKey){
  let key=SigningKey::from_bytes(&[81;32]);let p=json!({"version":v,"platform":platform,"artifact":artifact,"size":bytes.len(),"sha256":crate::receipt::sha256_hex(bytes),"keyId":"demo-release"}).to_string().into_bytes();
  let mut message=b"shift-engineering-release-v1\0".to_vec();message.extend_from_slice(&p);(p,key.sign(&message).to_bytes(),key.verifying_key())
 }
 #[test]fn signed_artifact_integrity(){let b=b"synthetic artifact";let(p,s,k)=manifest(b,5,"windows-x64","demo.exe");let r=verify_manifest(&p,&s,&k,"demo-release","windows-x64",4).unwrap();assert!(r.verify_bytes(&b[..]).is_ok());assert!(r.verify_bytes(&b"modified"[..]).is_err());}
 #[test]fn rollback_and_platform_denied(){let(p,s,k)=manifest(b"demo",4,"windows-x64","demo.exe");assert!(matches!(verify_manifest(&p,&s,&k,"demo-release","windows-x64",4),Err(ReleaseError::Version)));assert!(matches!(verify_manifest(&p,&s,&k,"demo-release","linux-x64",3),Err(ReleaseError::Platform)));}
 #[test]fn path_and_signature_denied(){let(p,s,k)=manifest(b"demo",5,"windows-x64","../demo.exe");assert!(matches!(verify_manifest(&p,&s,&k,"demo-release","windows-x64",4),Err(ReleaseError::Manifest)));let mut p=p;p.push(32);assert!(matches!(verify_manifest(&p,&s,&k,"demo-release","windows-x64",4),Err(ReleaseError::Signature)));}
}
