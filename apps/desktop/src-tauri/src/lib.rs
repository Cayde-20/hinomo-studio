pub mod runtime;

pub use hinomo_core as core;
pub use hinomo_media as media;
pub use hinomo_runtime as runtime_core;

use crate::runtime::{
    AppRuntime, EngineCatalogItem, EngineInstallProgressEvent, FrameResponse, JobSummary,
    PreviewSampleInput, PreviewSampleResponse, ProbeMediaResponse, SubmitJobInput,
};
use hinomo_runtime::installer::EngineInstallStatus;
use std::{path::PathBuf, sync::Arc};
use tauri::{AppHandle, Emitter, State};

#[tauri::command]
async fn probe_media(
    state: State<'_, Arc<AppRuntime>>,
    path: PathBuf,
) -> Result<ProbeMediaResponse, String> {
    state.probe_media(path).await
}

#[tauri::command]
async fn extract_preview_frame(
    state: State<'_, Arc<AppRuntime>>,
    path: PathBuf,
    timestamp_ms: u64,
) -> Result<FrameResponse, String> {
    state.extract_preview_frame(path, timestamp_ms).await
}

#[tauri::command]
async fn list_engines(state: State<'_, Arc<AppRuntime>>) -> Result<Vec<EngineCatalogItem>, String> {
    let runtime = state.inner().clone();
    tokio::task::spawn_blocking(move || runtime.list_engines())
        .await
        .map_err(|_| "engine catalog task failed".to_string())?
}

#[tauri::command]
async fn install_engine(
    app: AppHandle,
    state: State<'_, Arc<AppRuntime>>,
    engine_id: String,
    accepted_license: bool,
) -> Result<EngineInstallStatus, String> {
    let event_engine_id = engine_id.clone();
    state
        .install_engine(engine_id, accepted_license, move |progress| {
            let _ = app.emit(
                "engine-install-progress",
                EngineInstallProgressEvent {
                    engine_id: event_engine_id.clone(),
                    phase: progress.phase,
                    message: progress.message,
                },
            );
        })
        .await
}

#[tauri::command]
async fn uninstall_engine(
    state: State<'_, Arc<AppRuntime>>,
    engine_id: String,
) -> Result<(), String> {
    let runtime = state.inner().clone();
    tokio::task::spawn_blocking(move || runtime.uninstall_engine(&engine_id))
        .await
        .map_err(|_| "engine uninstall task failed".to_string())?
}

#[tauri::command]
fn register_byob_engine(
    state: State<'_, Arc<AppRuntime>>,
    engine_id: String,
    sdk_path: PathBuf,
    accepted_license: bool,
) -> Result<EngineInstallStatus, String> {
    state.register_byob_engine(&engine_id, &sdk_path, accepted_license)
}

#[tauri::command]
async fn run_preview_sample(
    state: State<'_, Arc<AppRuntime>>,
    request: PreviewSampleInput,
) -> Result<PreviewSampleResponse, String> {
    state.run_preview_sample(request).await
}

#[tauri::command]
fn submit_job(
    app: AppHandle,
    state: State<'_, Arc<AppRuntime>>,
    request: SubmitJobInput,
) -> Result<JobSummary, String> {
    state.submit_job(request, move |event| {
        let _ = app.emit("job-progress", event);
    })
}

#[tauri::command]
fn cancel_job(state: State<'_, Arc<AppRuntime>>, job_id: String) -> Result<bool, String> {
    state.cancel_job(&job_id)
}

#[tauri::command]
fn list_jobs(state: State<'_, Arc<AppRuntime>>) -> Result<Vec<JobSummary>, String> {
    state.list_jobs()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_runtime = Arc::new(
        AppRuntime::initialize_default().expect("failed to initialize Hinomo Studio runtime"),
    );
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app_runtime)
        .invoke_handler(tauri::generate_handler![
            probe_media,
            extract_preview_frame,
            list_engines,
            install_engine,
            uninstall_engine,
            register_byob_engine,
            run_preview_sample,
            submit_job,
            cancel_job,
            list_jobs
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hinomo Studio");
}
