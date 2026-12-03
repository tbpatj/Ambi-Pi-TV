//! What happens to a frame's samples after they're taken, whichever input
//! took them: no-signal detection, fingerprint learning, the deadzone, and
//! publishing to the LED loop. A camera ([`super::WebCapture`]) samples
//! frames itself; the USB link ([`super::link`]) receives samples the
//! desktop companion took. Both feed them through a [`SamplePipeline`].

use super::signal::SignalDetector;
use super::{CaptureCommand, CaptureFrame, CaptureResults, FrameSignal};
use crate::config::{EdgeType, Fingerprint, SignalDetection};
use ambi_core::{FrameProcessor, SampleLayout};
use image::Rgb;
use std::sync::{Arc, mpsc};
use std::time::Instant;

pub(crate) struct SamplePipeline {
    processor: FrameProcessor,
    detector: SignalDetector,
    results: CaptureResults,
    frames: FrameSignal,
    learn: Option<LearnJob>,
}

impl SamplePipeline {
    pub fn new(
        processor: FrameProcessor,
        detection: SignalDetection,
        results: CaptureResults,
        frames: FrameSignal,
    ) -> Self {
        Self {
            processor,
            detector: SignalDetector::new(detection, Instant::now()),
            results,
            frames,
            learn: None,
        }
    }

    #[cfg_attr(not(feature = "camera"), allow(dead_code))] // camera only
    pub fn processor(&self) -> &FrameProcessor {
        &self.processor
    }

    pub fn layout(&self) -> SampleLayout {
        self.processor.layout()
    }

    /// False while settled in NoSignal with nothing learning: the input may
    /// then process only about one frame a second.
    #[cfg_attr(not(feature = "camera"), allow(dead_code))] // camera only
    pub fn wants_full_rate(&self) -> bool {
        self.learn.is_some() || self.detector.wants_full_rate()
    }

    /// Take one frame's raw (pre-deadzone) samples: run detection and
    /// learning on them, apply the deadzone, publish, and wake the LED loop.
    pub fn ingest(
        &mut self,
        mut samples: Vec<Rgb<u8>>,
        layout: SampleLayout,
        captured_at: Instant,
    ) -> Arc<CaptureFrame> {
        // Detection and learning see the raw samples, so fingerprints don't
        // depend on the deadzone tuning.
        let status = self.detector.observe(&samples, &layout, captured_at);
        if let Some(job) = self.learn.as_mut() {
            job.add(&samples, &layout);
            if job.count >= job.target {
                self.finish_learn();
            }
        }
        self.processor.apply_deadzone(&mut samples);
        let frame = Arc::new(CaptureFrame {
            layout,
            samples,
            captured_at,
        });
        self.results.publish(Arc::clone(&frame), status);
        self.frames.notify();
        frame
    }

    /// Apply a command. `source_open` says whether frames can arrive (a
    /// learn request fails at once otherwise). Returns true to stop.
    pub fn handle(&mut self, command: CaptureCommand, source_open: bool) -> bool {
        match command {
            CaptureCommand::Stop => return true,
            CaptureCommand::UpdateProcessor(config) => self.processor.apply_config(&config),
            CaptureCommand::UpdateSignal(config) => self.detector.set_config(config),
            CaptureCommand::LearnFingerprint(request) => {
                if !source_open {
                    let _ = request.reply.send(Err("camera is not available".into()));
                } else {
                    if let Some(old) = self.learn.take() {
                        let _ = old.reply.send(Err("superseded by a newer request".into()));
                    }
                    self.learn = Some(LearnJob {
                        target: request.frames.max(1),
                        count: 0,
                        deadline: Instant::now() + request.timeout,
                        layout: None,
                        sums: Vec::new(),
                        reply: request.reply,
                    });
                }
            }
        }
        false
    }

    /// Finish a learn whose time is up with whatever frames it has.
    pub fn check_learn_deadline(&mut self, now: Instant) {
        if self.learn.as_ref().is_some_and(|job| now >= job.deadline) {
            self.finish_learn();
        }
    }

    /// The input went away: fail any learn in progress.
    pub fn abort_learn(&mut self, reason: &str) {
        if let Some(job) = self.learn.take() {
            let _ = job.reply.send(Err(reason.into()));
        }
    }

    fn finish_learn(&mut self) {
        if let Some(job) = self.learn.take() {
            let _ = job.reply.send(job.result());
        }
    }
}

struct LearnJob {
    target: u32,
    count: u32,
    deadline: Instant,
    layout: Option<SampleLayout>,
    sums: Vec<[u32; 3]>,
    reply: mpsc::Sender<Result<Fingerprint, String>>,
}

impl LearnJob {
    fn add(&mut self, samples: &[Rgb<u8>], layout: &SampleLayout) {
        if self.layout != Some(*layout) || self.sums.len() != samples.len() {
            // Processor settings changed mid-learn: start over.
            self.layout = Some(*layout);
            self.sums.clear();
            self.sums.resize(samples.len(), [0; 3]);
            self.count = 0;
        }
        for (sum, sample) in self.sums.iter_mut().zip(samples) {
            for c in 0..3 {
                sum[c] += sample[c] as u32;
            }
        }
        self.count += 1;
    }

    fn result(&self) -> Result<Fingerprint, String> {
        let (Some(layout), true) = (self.layout, self.count > 0) else {
            return Err("no frames were captured while learning".into());
        };
        let n = self.count;
        let edge = |edge: EdgeType| -> Vec<[u8; 3]> {
            let range = layout.edge_range(edge);
            let end = range.end.min(self.sums.len());
            let start = range.start.min(end);
            self.sums[start..end]
                .iter()
                .map(|s| [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8])
                .collect()
        };
        Ok(Fingerprint {
            name: String::new(),
            top: edge(EdgeType::Top),
            bottom: edge(EdgeType::Bottom),
            left: edge(EdgeType::Left),
            right: edge(EdgeType::Right),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learn_job_averages_per_edge_and_restarts_on_layout_change() {
        let (tx, _rx) = mpsc::channel();
        let mut job = LearnJob {
            target: 2,
            count: 0,
            deadline: Instant::now(),
            layout: None,
            sums: Vec::new(),
            reply: tx,
        };
        let small = SampleLayout::from_iterations(1, 1);
        job.add(&[Rgb([9, 9, 9]); 4], &small);
        let layout = SampleLayout::from_iterations(2, 1);
        let a = [
            Rgb([10, 0, 0]),
            Rgb([20, 0, 0]),
            Rgb([0, 10, 0]),
            Rgb([0, 20, 0]),
            Rgb([1, 1, 1]),
            Rgb([2, 2, 2]),
        ];
        let b = [
            Rgb([30, 0, 0]),
            Rgb([40, 0, 0]),
            Rgb([0, 30, 0]),
            Rgb([0, 40, 0]),
            Rgb([3, 3, 3]),
            Rgb([4, 4, 4]),
        ];
        job.add(&a, &layout);
        job.add(&b, &layout);
        assert_eq!(job.count, 2);
        let fp = job.result().unwrap();
        assert_eq!(fp.top, vec![[20, 0, 0], [30, 0, 0]]);
        assert_eq!(fp.bottom, vec![[0, 20, 0], [0, 30, 0]]);
        assert_eq!(fp.left, vec![[2, 2, 2]]);
        assert_eq!(fp.right, vec![[3, 3, 3]]);
    }

}
