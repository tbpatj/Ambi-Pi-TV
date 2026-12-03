use crate::app::{AppState, PreviewKind};
use crate::config::{CaptureConfig, CapturePatch, CreateDeviceRequest, DevicePatch, SourceConfig};
use crate::device::strip::ControlMode;
use crate::error::AppError;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use image::Rgb;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use tower_http::cors::CorsLayer;

struct ApiError(AppError);

impl From<AppError> for ApiError {
    fn from(value: AppError) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::Invalid(_) | AppError::Json(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, Json(json!({ "error": self.0.to_string() }))).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// Run state calls that may block (config file writes, opening/closing a
/// camera) on tokio's blocking pool so they don't stall the async workers
/// serving other requests.
async fn blocking<T, F>(state: Arc<AppState>, f: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce(&AppState) -> Result<T, AppError> + Send + 'static,
{
    tokio::task::spawn_blocking(move || f(&state))
        .await
        .map_err(|err| ApiError(AppError::Capture(format!("background task failed: {err}"))))?
        .map_err(ApiError)
}

#[derive(Deserialize)]
struct PreviewRequest {
    kind: PreviewKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SelectSourceBody {
    #[serde(alias = "source_id")]
    source_id: String,
}

#[derive(Deserialize)]
struct ControlModeBody {
    mode: ControlMode,
}

#[derive(Deserialize)]
struct PixelsBody {
    pixels: Vec<[u8; 3]>,
}

#[derive(Deserialize)]
struct LearnFingerprintBody {
    name: Option<String>,
}

#[derive(Deserialize)]
struct AssetUploadQuery {
    name: Option<String>,
}

/// SIGTERM (systemd stop) or SIGINT (Ctrl-C) -> ask the main loop to shut
/// down cleanly instead of the default immediate kill.
async fn forward_shutdown_signals() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut int)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        ) else {
            eprintln!("couldn't install signal handlers; stop will not be graceful");
            return;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    println!("shutdown requested");
    crate::shutdown::request_exit();
}

pub async fn serve(state: Arc<AppState>) {
    tokio::spawn(forward_shutdown_signals());
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/snapshot", get(snapshot))
        .route("/api/devices", get(list_devices).post(create_device))
        .route(
            "/api/devices/{id}",
            get(get_device).patch(update_device).delete(delete_device),
        )
        .route("/api/devices/{id}/preview", post(preview_device))
        .route("/api/devices/{id}/sources", post(add_source))
        .route(
            "/api/devices/{id}/sources/{source_id}",
            axum::routing::delete(remove_source),
        )
        .route("/api/devices/{id}/selected-source", put(select_source))
        .route("/api/devices/{id}/control-mode", put(set_control_mode))
        .route("/api/devices/{id}/pixels", get(get_pixels).put(set_pixels))
        .route("/api/cameras", get(list_cameras))
        .route("/api/captures", get(list_captures).post(add_capture))
        .route(
            "/api/captures/{id}",
            get(get_capture)
                .patch(update_capture)
                .delete(delete_capture),
        )
        .route("/api/captures/{id}/samples", get(capture_samples))
        .route("/api/captures/{id}/formats", get(capture_formats))
        .route("/api/captures/{id}/watch", post(watch_capture))
        .route("/api/captures/{id}/fingerprints", post(learn_fingerprint))
        .route(
            "/api/captures/{id}/fingerprints/{index}",
            axum::routing::delete(delete_fingerprint),
        )
        .route("/api/animation-assets", get(list_assets).post(upload_asset))
        .route(
            "/api/animation-assets/{name}",
            axum::routing::delete(delete_asset),
        )
        .route("/api/update", get(update_status))
        .route("/api/update/check", post(update_check))
        .route("/api/update/apply", post(update_apply))
        .route("/api/update/rollback", post(update_rollback))
        .route("/api/update/channel", post(update_channel))
        .fallback(crate::web::serve_frontend)
        .layer(CorsLayer::permissive())
        .with_state(state);

    // Override with e.g. AMBI_PI_ADDR=127.0.0.1:3011 to run a second instance.
    let addr = std::env::var("AMBI_PI_ADDR").unwrap_or_else(|_| "0.0.0.0:3001".into());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|err| panic!("bind {addr}: {err}"));
    println!("http listening on {addr}");
    axum::serve(listener, app).await.expect("http server");
}

// --- updates (see crate::update) -------------------------------------------

fn update_error(err: crate::update::UpdateError) -> Response {
    use crate::update::UpdateError;
    let status = match err {
        UpdateError::NotConfigured | UpdateError::UpToDate | UpdateError::NoRelease(_) => {
            StatusCode::CONFLICT
        }
        UpdateError::Busy => StatusCode::CONFLICT,
        UpdateError::Network(_) => StatusCode::BAD_GATEWAY,
        UpdateError::Verification(_) | UpdateError::Install(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}

/// Run an update call on the blocking pool (it does network and file I/O).
async fn run_update<T, F>(f: F) -> Result<T, Response>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, crate::update::UpdateError> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|err| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("background task failed: {err}") })),
            )
                .into_response()
        })?
        .map_err(update_error)
}

/// Restart shortly after the response has gone out.
fn restart_soon() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(500));
        crate::shutdown::request_restart();
    });
}

async fn update_status() -> Json<crate::update::Status> {
    Json(crate::update::status())
}

async fn update_check() -> Result<Json<crate::update::CheckResult>, Response> {
    run_update(crate::update::check).await.map(Json)
}

async fn update_apply() -> Result<Json<serde_json::Value>, Response> {
    let version = run_update(crate::update::apply).await?;
    restart_soon();
    Ok(Json(json!({ "installed": version, "restarting": true })))
}

#[derive(serde::Deserialize)]
struct ChannelBody {
    channel: crate::update::Channel,
}

/// Choose stable or beta releases. Installs nothing.
async fn update_channel(
    Json(body): Json<ChannelBody>,
) -> Result<Json<crate::update::Status>, Response> {
    run_update(move || crate::update::set_channel(body.channel))
        .await
        .map(Json)
}

async fn update_rollback() -> Result<Json<serde_json::Value>, Response> {
    let restored = run_update(crate::update::rollback).await?;
    restart_soon();
    Ok(Json(json!({ "restored": restored, "restarting": true })))
}

async fn health(State(state): State<Arc<AppState>>) -> ApiResult<Json<serde_json::Value>> {
    Ok(Json(json!({
        "ok": true,
        "onPi": state.on_pi()?,
    })))
}

async fn snapshot(State(state): State<Arc<AppState>>) -> ApiResult<Json<crate::app::AppSnapshot>> {
    Ok(Json(state.snapshot()?))
}

async fn list_devices(
    State(state): State<Arc<AppState>>,
) -> ApiResult<Json<Vec<crate::app::DeviceView>>> {
    Ok(Json(state.list_devices()?))
}

async fn get_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    Ok(Json(state.device_view(&id)?))
}

async fn create_device(
    State(state): State<Arc<AppState>>,
    Json(body): Json<CreateDeviceRequest>,
) -> ApiResult<(StatusCode, Json<crate::app::DeviceView>)> {
    let view = blocking(state, move |s| s.create_device(body)).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn update_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(patch): Json<DevicePatch>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    Ok(Json(
        blocking(state, move |s| s.update_device(&id, patch)).await?,
    ))
}

async fn delete_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    blocking(state, move |s| s.remove_device(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn preview_device(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<PreviewRequest>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    Ok(Json(state.preview(&id, body.kind)?))
}

async fn add_source(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(source): Json<SourceConfig>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    let view = blocking(state, move |s| {
        s.add_source(&id, source)?;
        s.device_view(&id)
    })
    .await?;
    Ok(Json(view))
}

async fn remove_source(
    State(state): State<Arc<AppState>>,
    Path((id, source_id)): Path<(String, String)>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    let view = blocking(state, move |s| {
        s.remove_source(&id, &source_id)?;
        s.device_view(&id)
    })
    .await?;
    Ok(Json(view))
}

async fn select_source(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<SelectSourceBody>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    let view = blocking(state, move |s| {
        s.select_source(&id, &body.source_id)?;
        s.device_view(&id)
    })
    .await?;
    Ok(Json(view))
}

async fn set_control_mode(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<ControlModeBody>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    state.set_control_mode(&id, body.mode)?;
    Ok(Json(state.device_view(&id)?))
}

async fn get_pixels(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<[u8; 3]>>> {
    let pixels = state
        .device_pixels(&id)?
        .into_iter()
        .map(|pixel| pixel.0)
        .collect();
    Ok(Json(pixels))
}

async fn set_pixels(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<PixelsBody>,
) -> ApiResult<Json<crate::app::DeviceView>> {
    let colors: Vec<_> = body.pixels.into_iter().map(Rgb).collect();
    state.set_pixels(&id, &colors)?;
    Ok(Json(state.device_view(&id)?))
}

async fn list_cameras(
    State(state): State<Arc<AppState>>,
) -> ApiResult<Json<Vec<crate::app::CameraView>>> {
    Ok(Json(blocking(state, |s| s.list_cameras()).await?))
}

async fn list_captures(
    State(state): State<Arc<AppState>>,
) -> ApiResult<Json<Vec<crate::app::CaptureView>>> {
    Ok(Json(state.list_captures()?))
}

async fn add_capture(
    State(state): State<Arc<AppState>>,
    Json(config): Json<CaptureConfig>,
) -> ApiResult<StatusCode> {
    blocking(state, move |s| s.add_capture(config)).await?;
    Ok(StatusCode::CREATED)
}

async fn update_capture(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(patch): Json<CapturePatch>,
) -> ApiResult<StatusCode> {
    blocking(state, move |s| s.update_capture(&id, patch)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_capture(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    blocking(state, move |s| s.remove_capture(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn capture_formats(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<crate::web_capture::CaptureFormat>>> {
    Ok(Json(
        blocking(state, move |s| s.capture_formats(&id)).await?,
    ))
}

async fn capture_samples(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::app::CaptureSnapshot>> {
    Ok(Json(state.capture_samples(&id)?))
}

/// Keeps the input running for a while (a page showing its live picture
/// calls this every few seconds). Returns the input's current view.
async fn watch_capture(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::app::CaptureView>> {
    Ok(Json(state.watch_capture(&id)?))
}

async fn get_capture(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::app::CaptureView>> {
    Ok(Json(state.capture_view(&id)?))
}

/// Body is optional: `{ "name": "Cable box off" }`.
async fn learn_fingerprint(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Option<Json<LearnFingerprintBody>>,
) -> ApiResult<Json<crate::app::CaptureView>> {
    let name = body.and_then(|Json(body)| body.name);
    Ok(Json(
        blocking(state, move |s| s.learn_fingerprint(&id, name)).await?,
    ))
}

async fn delete_fingerprint(
    State(state): State<Arc<AppState>>,
    Path((id, index)): Path<(String, usize)>,
) -> ApiResult<Json<crate::app::CaptureView>> {
    Ok(Json(
        blocking(state, move |s| s.delete_fingerprint(&id, index)).await?,
    ))
}

async fn list_assets(
    State(state): State<Arc<AppState>>,
) -> ApiResult<Json<Vec<crate::animation_assets::AssetInfo>>> {
    Ok(Json(state.list_assets()?))
}

/// Raw PNG body (any content type), name in the query: `?name=sunset`.
async fn upload_asset(
    State(state): State<Arc<AppState>>,
    Query(query): Query<AssetUploadQuery>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<crate::animation_assets::AssetInfo>)> {
    let name = query
        .name
        .ok_or_else(|| AppError::Invalid("missing ?name=".into()))?;
    let info = blocking(state, move |s| s.upload_asset(&name, &body)).await?;
    Ok((StatusCode::CREATED, Json(info)))
}

async fn delete_asset(
    State(state): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> ApiResult<StatusCode> {
    blocking(state, move |s| s.delete_asset(&name)).await?;
    Ok(StatusCode::NO_CONTENT)
}
