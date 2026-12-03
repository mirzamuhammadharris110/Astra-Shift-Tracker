//! Optional OS credential-store adapter. No plaintext fallback.
//! No live enrollment or UI invokes this module in the synthetic candidate.
use super::{DeviceMaterial, Error, R, Scope};
use std::path::{Path,PathBuf};
use zeroize::Zeroizing;

const SERVICE:&str="astra-shift-synthetic-auth-v1";
fn entry(scope:&Scope)->R<keyring::Entry>{
    keyring::Entry::new(SERVICE,&scope.namespace()?).map_err(|_|Error::VaultUnavailable)
}
pub fn database_path(root:&Path,scope:&Scope)->R<PathBuf>{
    Ok(root.join(scope.namespace()?).join("synthetic-ledger.db"))
}
/// Read existing material only. Missing or locked keyring is a hard failure.
pub fn load(scope:&Scope)->R<DeviceMaterial>{
    let e=entry(scope)?;
    let bytes=Zeroizing::new(e.get_secret().map_err(|err|match err{keyring::Error::NoEntry=>Error::VaultMissing,_=>Error::VaultUnavailable})?);
    DeviceMaterial::decode(&bytes)
}
/// Explicit enrollment only. Caller must hold an exclusive process/account enrollment lock.
/// Never invoke this during ordinary unlock or replace a missing key for an existing database.
pub fn provision(root:&Path,scope:&Scope)->R<DeviceMaterial>{
    let path=database_path(root,scope)?;
    if path.try_exists().map_err(|_|Error::VaultUnavailable)? { return Err(Error::VaultConflict); }
    let e=entry(scope)?;
    match e.get_secret(){
        Ok(old)=>{let _old=Zeroizing::new(old);return Err(Error::VaultExists);}
        Err(keyring::Error::NoEntry)=>{},
        Err(_)=>return Err(Error::VaultUnavailable)
    }
    let material=DeviceMaterial::generate()?;
    let bytes=material.encode();
    e.set_secret(&bytes).map_err(|_|Error::VaultUnavailable)?;
    let read=Zeroizing::new(e.get_secret().map_err(|_|Error::VaultUnavailable)?);
    if read.as_slice()!=bytes.as_slice(){return Err(Error::VaultConflict);}
    Ok(material)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn namespace_path_and_key_serialization(){
        let a=Scope{organization:"demo-org".into(),subject:"demo-person".into(),employment:"demo-role".into(),device:"demo-device".into()};
        let root=Path::new("demo-root");
        let p=database_path(root,&a).unwrap();assert!(p.starts_with(root));assert_eq!(p.file_name().unwrap(),"synthetic-ledger.db");
        let m=DeviceMaterial::generate().unwrap();let encoded=m.encode();let restored=DeviceMaterial::decode(&encoded).unwrap();
        assert_eq!(m.public_key(),restored.public_key());assert_eq!(m.database_passphrase().as_str(),restored.database_passphrase().as_str());assert!(DeviceMaterial::decode(&[0;31]).is_err());
    }
}
