use crate::config::ProcessorConfig;
use crate::frame_processing::{
    SampleLayout, deadzone_processor, edge_processor, edge_type, processor_params,
};
use crate::utils::buffer_reader::BufferReader;
use image::Rgb;
use rayon::prelude::*;

pub struct FrameProcessor {
    p: processor_params::ProcessorParams,
    deadzone_processor: deadzone_processor::DeadzoneProcessor,
}

impl FrameProcessor {
    pub fn new(i: (i32, i32), s: (i32, i32), p: (i32, i32)) -> Self {
        Self {
            p: processor_params::ProcessorParams::new(i, s, p),
            deadzone_processor: deadzone_processor::DeadzoneProcessor::new(),
        }
    }

    pub fn from_config(config: &ProcessorConfig) -> Self {
        let mut processor = Self::new(
            (config.iterations.x, config.iterations.y),
            (config.sample_size.x, config.sample_size.y),
            (config.padding.x, config.padding.y),
        );
        processor.apply_config(config);
        processor
    }

    pub fn apply_config(&mut self, config: &ProcessorConfig) {
        self.p = processor_params::ProcessorParams::new(
            (config.iterations.x, config.iterations.y),
            (config.sample_size.x, config.sample_size.y),
            (config.padding.x, config.padding.y),
        );
        self.p.aspect_ratio = config.aspect_ratio;
        self.deadzone_processor.set_parameters(
            config.deadzone.threshold,
            config.deadzone.decrease,
            config.deadzone.power,
        );
    }

    pub fn layout(&self) -> SampleLayout {
        SampleLayout::from_iterations(self.p.iterations.x, self.p.iterations.y)
    }

    /// Edge samples then deadzone, in one go.
    pub fn process_frame(&self, frame: &BufferReader) -> Vec<Rgb<u8>> {
        let mut samples = self.edge_samples(frame);
        self.apply_deadzone(&mut samples);
        samples
    }

    /// Raw edge samples (Top, Bottom, Left, Right), before the deadzone step.
    /// Signal detection and fingerprint learning look at these.
    pub fn edge_samples(&self, frame: &BufferReader) -> Vec<Rgb<u8>> {
        [
            edge_type::EdgeType::Top,
            edge_type::EdgeType::Bottom,
            edge_type::EdgeType::Left,
            edge_type::EdgeType::Right,
        ]
        .par_iter()
        .flat_map(|edge_type| edge_processor::EdgeProcessor::new(edge_type).process(frame, &self.p))
        .collect()
    }

    pub fn apply_deadzone(&self, samples: &mut [Rgb<u8>]) {
        self.deadzone_processor.process(samples);
    }
}

// #[cfg(test)]
// mod tests {
//     use super::*;
//     use std::time::Duration;

//     #[test]
//     fn benchmark_60fps_processing() {
//         let f = FrameProcessor::new((40, 20), (80, 80), (0, 0));
//         let mut elapsed_total = Duration::new(0, 0);

//         // Run time tests
//         for iteration in 0..10 {
//             let mut elapsed_60 = Duration::new(0, 0);

//             // Test for 60 frames a second
//             for _ in 0..60 {
//                 let start_time = std::time::Instant::now();
//                 let _result = f.process_frame(&RgbImage::new(1920, 1080));
//                 let elapsed_time = start_time.elapsed();
//                 elapsed_60 += elapsed_time;
//             }

//             elapsed_total += elapsed_60;
//             println!("Iteration {}: Time taken for 60 frames: {:.4?}", iteration + 1, elapsed_60);
//         }

//         let average = elapsed_total / 10 / 60;  // Total time / 10 iterations / 60 frames
//         println!("Total time for 600 frames: {:.4?}", elapsed_total);
//         println!("Average time per frame: {:.4?}", average);
//         println!("Approximate FPS: {:.2}", 1_000_000.0 / average.as_micros() as f64);
//     }
// }
