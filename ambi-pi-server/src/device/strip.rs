use crate::config::EdgeMapping;
use crate::config::{DeviceConfig, DeviceKind, SourceConfig};
use crate::device::interpolator::{
    apply_edge_mappings, apply_mappings, average_all, average_mapped,
};
use crate::device::output::{LedOutput, create_output};
use crate::web_capture::{CaptureFrame, CaptureResults};
use image::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    #[default]
    Follow,
    Manual,
}

pub struct LedStrip {
    pub config: DeviceConfig,
    pixels: Vec<Rgb<u8>>,
    control_mode: ControlMode,
    output: Box<dyn LedOutput>,
}

impl LedStrip {
    pub fn new(config: DeviceConfig, hardware: bool) -> Self {
        let count = config.pixel_count().max(1);
        Self {
            pixels: vec![Rgb([0, 0, 0]); count],
            output: create_output(&config, hardware),
            control_mode: ControlMode::Follow,
            config,
        }
    }

    pub fn pixels(&self) -> &[Rgb<u8>] {
        &self.pixels
    }

    pub fn control_mode(&self) -> ControlMode {
        self.control_mode
    }

    pub fn set_control_mode(&mut self, mode: ControlMode) {
        self.control_mode = mode;
    }

    pub fn set_led(&mut self, index: usize, color: Rgb<u8>) {
        self.control_mode = ControlMode::Manual;
        if let Some(pixel) = self.pixels.get_mut(index) {
            *pixel = color;
        }
    }

    pub fn fill(&mut self, color: Rgb<u8>) {
        self.control_mode = ControlMode::Manual;
        self.pixels.fill(color);
    }

    pub fn set_pixels(&mut self, colors: &[Rgb<u8>]) {
        self.control_mode = ControlMode::Manual;
        let n = self.pixels.len().min(colors.len());
        self.pixels[..n].copy_from_slice(&colors[..n]);
    }

    pub fn resize_if_needed(&mut self) {
        let count = self.config.pixel_count().max(1);
        if self.pixels.len() != count {
            self.pixels.resize(count, Rgb([0, 0, 0]));
        }
    }

    pub fn tick(&mut self, captures: &HashMap<String, CaptureResults>) {
        if self.control_mode == ControlMode::Follow {
            self.apply_selected_source(captures);
        }

        if !self.config.powered {
            let black = vec![Rgb([0, 0, 0]); self.pixels.len()];
            self.output.render(&black, 0, false);
            return;
        }

        self.output
            .render(&self.pixels, self.config.brightness, true);
    }

    pub fn blackout(&mut self) {
        self.pixels.fill(Rgb([0, 0, 0]));
        self.output.render(&self.pixels, 0, false);
    }

    fn apply_selected_source(&mut self, captures: &HashMap<String, CaptureResults>) {
        let Some(source) = self.config.selected().cloned() else {
            return;
        };

        match source {
            SourceConfig::Capture {
                capture_id,
                mappings,
                edge_mappings,
                ..
            } => {
                let Some(frame) = captures
                    .get(&capture_id)
                    .and_then(|results| results.latest())
                else {
                    return;
                };
                self.write_from_capture(&frame, &mappings, &edge_mappings);
            }
            SourceConfig::Solid {
                color, mappings, ..
            } => {
                if mappings.is_empty() {
                    self.pixels.fill(Rgb(color));
                    return;
                }
                let samples = [Rgb(color)];
                self.write_from_samples(&samples, &mappings);
            }
            SourceConfig::Animation { .. } => {}
        }
    }

    fn write_from_capture(
        &mut self,
        frame: &CaptureFrame,
        mappings: &[crate::config::LedMapping],
        edge_mappings: &[EdgeMapping],
    ) {
        match self.config.device_type {
            DeviceKind::NonAddressable => {
                self.pixels[0] = if mappings.is_empty() && edge_mappings.is_empty() {
                    frame.samples.first().copied().unwrap_or(Rgb([0, 0, 0]))
                } else {
                    average_all(&frame.samples, &frame.layout, mappings, edge_mappings)
                };
            }
            DeviceKind::Addressable => {
                // LEDs no mapping covers go dark instead of holding whatever was
                // last written (e.g. a calibration highlight).
                self.pixels.fill(Rgb([0, 0, 0]));
                apply_mappings(&frame.samples, mappings, &mut self.pixels);
                apply_edge_mappings(
                    &frame.samples,
                    &frame.layout,
                    edge_mappings,
                    &mut self.pixels,
                );
            }
        }
    }

    fn write_from_samples(&mut self, samples: &[Rgb<u8>], mappings: &[crate::config::LedMapping]) {
        match self.config.device_type {
            DeviceKind::NonAddressable => {
                self.pixels[0] = if mappings.is_empty() {
                    samples.first().copied().unwrap_or(Rgb([0, 0, 0]))
                } else {
                    average_mapped(samples, mappings)
                };
            }
            DeviceKind::Addressable => {
                apply_mappings(samples, mappings, &mut self.pixels);
            }
        }
    }
}
