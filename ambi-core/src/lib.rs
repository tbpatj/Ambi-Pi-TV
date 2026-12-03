//! Turns a captured frame into edge colour samples.
//!
//! Shared by the Pi server (camera capture) and the desktop companion
//! (screen capture), so both produce identical samples from the same
//! `ProcessorConfig`. Nothing here touches hardware, the network or the
//! filesystem.

pub mod config;
pub mod frame_processing;
pub mod link;
pub mod utils;

pub use config::{AspectRatio, CaptureResolution, DeadzoneConfig, ProcessorConfig, Xy};
pub use frame_processing::edge_type::EdgeType;
pub use frame_processing::{FrameProcessor, SampleLayout};
pub use utils::buffer_reader::BufferReader;
