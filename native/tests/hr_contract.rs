//! Cross-repository test. Private HR CI supplies a freshly generated synthetic fixture.
//! Not a live service, real credentials, or production authentication acceptance.
use shift_store::{Store,Event};
use shift_store::sync::SyntheticContext;
use ed25519_dalek::VerifyingKey;
use serde_json::Value;
const KEY:&str="synthetic-contract-test-passphrase";
fn field<'a>(v:&'a Value,k:&str)->&'a str{v[k].as_str().expect(k)}
fn number(v:&Value,k:&str)->i64{v[k].as_i64().expect(k)}
#[test]
#[ignore = "requires fixture produced by private HR contract workflow"]
fn actual_hr_dispatcher_contract(){
 let path=std::env::var("ASTP_SYNTHETIC_CONTRACT_FIXTURE").expect("HR fixture is mandatory");
 let fixture:Value=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
 assert_eq!(field(&fixture,"fixtureType"),"SYNTHETIC_ONLY");
 let claim:Value=serde_json::from_str(field(&fixture,"claimJson")).unwrap();
 let id=field(&claim,"claimId");
 let ctx=SyntheticContext{organization:"demo-org".into(),workspace:"demo-workspace".into(),subject:"demo-user".into(),employment_id:field(&claim,"employmentId").into(),device_id:field(&claim,"deviceId").into(),employment_version:number(&claim,"employmentVersion"),base_generation:number(&claim,"baseGeneration"),timezone:field(&claim,"timezone").into()};
 let raw=field(&fixture,"issuerPublicKeyHex");assert_eq!(raw.len(),64);
 let mut bytes=[0u8;32];for (i,b) in bytes.iter_mut().enumerate(){*b=u8::from_str_radix(&raw[i*2..i*2+2],16).unwrap();}
 let issuer=VerifyingKey::from_bytes(&bytes).unwrap();
 let folder=tempfile::tempdir().unwrap();let db=folder.path().join("synthetic.db");
 let receipt= &fixture["receipt"];let payload=field(receipt,"payload");let signature=field(receipt,"signature");let now=number(&fixture,"nowMs");
 let pages=fixture["pages"].as_array().unwrap();assert_eq!(pages.len(),3);
 let pending=claim["events"].as_array().unwrap().len();
 {
  let mut store=Store::open(&db,KEY).unwrap();
  for event in claim["events"].as_array().unwrap(){
   store.append(Event{id:field(event,"id").into(),shift_id:id.into(),kind:field(event,"kind").into(),at:number(event,"at")}).unwrap();
  }
  store.prepare_drafts().unwrap();
  let frozen=store.freeze_request(id,&ctx).unwrap();
  assert_eq!(frozen.payload,field(&fixture,"claimJson"),"exact native and HR serialization must match");
  assert!(store.retain_staging_receipt(id,&ctx,field(&fixture,"keyId"),&issuer,&format!("{payload} "),signature,now).is_err());
  let first=store.retain_staging_receipt(id,&ctx,field(&fixture,"keyId"),&issuer,payload,signature,now).unwrap();
  assert!(!first.official_attendance_updated);
  assert_eq!(store.retain_staging_receipt(id,&ctx,field(&fixture,"keyId"),&issuer,payload,signature,now).unwrap(),first);
  let mut cursor=0;
  for page in pages{
   let progress=store.apply_authenticated_changes(&ctx,cursor,&page.to_string()).unwrap();
   assert_eq!(progress.applied,1);cursor=progress.cursor;
  }
  assert_eq!(store.snapshot().unwrap().pending_count,pending);
  assert_eq!(store.sync_counts().unwrap().staged_receipts,1);
 }
 let store=Store::open(&db,KEY).unwrap();
 assert_eq!(store.change_cursor(&ctx).unwrap(),number(pages.last().unwrap(),"nextCursor"));
 assert_eq!(store.snapshot().unwrap().pending_count,pending);
 assert_eq!(store.sync_counts().unwrap().frozen_requests,1);
 let mut other=ctx.clone();other.subject="demo-other".into();
 assert_eq!(store.change_cursor(&other).unwrap(),0);
}
