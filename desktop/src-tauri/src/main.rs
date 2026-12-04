#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use shift_store::{DraftReport, Snapshot, Store, StoreError};
use std::{sync::Mutex, time::{SystemTime, UNIX_EPOCH}};
use tauri::{Manager, State};
use zeroize::Zeroizing;

#[derive(Default)]
struct Demo(Mutex<Option<Store>>);
fn safe_error(e: StoreError) -> String {
    match e { StoreError::Invalid(code) => code.to_string(), StoreError::Database(_) => "DATABASE_UNAVAILABLE_OR_WRONG_PASSPHRASE".into() }
}
fn bounded(mut state: Snapshot) -> Snapshot {
    if state.completed.len() > 20 { state.completed = state.completed.split_off(state.completed.len()-20); }
    state
}
#[tauri::command]
fn unlock_demo(app: tauri::AppHandle, demo: State<'_, Demo>, passphrase: String) -> Result<Snapshot,String> {
    let key=Zeroizing::new(passphrase);
    let mut slot=demo.0.lock().map_err(|_|"STATE_UNAVAILABLE")?;
    if slot.is_some() { return Err("ALREADY_UNLOCKED".into()); }
    let dir=app.path().app_local_data_dir().map_err(|_|"STORAGE_PATH_UNAVAILABLE")?;
    std::fs::create_dir_all(&dir).map_err(|_|"STORAGE_PATH_UNAVAILABLE")?;
    let store=Store::open(&dir.join("synthetic-demo-v1.db"),key.as_str()).map_err(safe_error)?;
    let snap=bounded(store.snapshot().map_err(safe_error)?);
    *slot=Some(store);
    Ok(snap)
}
#[tauri::command]
fn lock_demo(demo: State<'_, Demo>) -> Result<(),String> {
    *demo.0.lock().map_err(|_|"STATE_UNAVAILABLE")?=None;
    Ok(())
}
#[tauri::command]
fn record_demo(demo: State<'_, Demo>, kind: String) -> Result<Snapshot,String> {
    if !["SHIFT_STARTED","BREAK_STARTED","BREAK_ENDED","SHIFT_ENDED"].contains(&kind.as_str()) { return Err("INVALID_KIND".into()); }
    let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"CLOCK_UNAVAILABLE")?.as_millis();
    let at=i64::try_from(now).map_err(|_|"CLOCK_UNAVAILABLE")?;
    let mut slot=demo.0.lock().map_err(|_|"STATE_UNAVAILABLE")?;
    let store=slot.as_mut().ok_or("DEMO_LOCKED")?;
    Ok(bounded(store.record(&kind,at).map_err(safe_error)?))
}
#[tauri::command]
fn prepare_demo(demo: State<'_, Demo>) -> Result<DraftReport,String> {
    let mut slot=demo.0.lock().map_err(|_|"STATE_UNAVAILABLE")?;
    let store=slot.as_mut().ok_or("DEMO_LOCKED")?;
    store.prepare_drafts().map_err(safe_error)
}
fn main() {
    tauri::Builder::default().manage(Demo::default())
        .invoke_handler(tauri::generate_handler![unlock_demo,lock_demo,record_demo,prepare_demo])
        .run(tauri::generate_context!()).expect("desktop runtime failed");
}
