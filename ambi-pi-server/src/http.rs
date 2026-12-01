use crate::app::{AppState, PreviewKind};
use crate::config::{CaptureConfig, CapturePatch, CreateDeviceRequest, DevicePatch, SourceConfig};
use crate::device::strip::ControlMode;
use crate::error::AppError;
use axum::extract::{Path, State};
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

pub async fn serve(state: Arc<AppState>) {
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
        .route("/api/captures", get(list_captures).post(add_capture))
        .route(
            "/api/captures/{id}",
            axum::routing::patch(update_capture).delete(delete_capture),
        )
        .route("/api/captures/{id}/samples", get(capture_samples))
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

async fn capture_samples(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::app::CaptureSnapshot>> {
    Ok(Json(state.capture_samples(&id)?))
}
