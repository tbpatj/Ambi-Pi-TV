pub mod animation_assets;
pub mod app;
pub mod config;
pub mod device;
pub mod error;
pub mod frame_processing;
pub mod http;
pub mod platform;
pub mod shutdown;
pub mod update;
pub mod utils;
pub mod web;
pub mod web_capture;

pub use app::{AppSnapshot, AppState, DeviceView, load_state};
pub use config::{AppConfig, DevicePatch, SourceConfig};
pub use device::strip::ControlMode;
pub use error::{AppError, AppResult};
