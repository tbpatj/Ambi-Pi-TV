use crate::config::ProcessorConfig;
use crate::frame_processing::{FrameProcessor, SampleLayout};
use crate::utils::buffer_reader::BufferReader;
use image::Rgb;
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{CameraIndex, RequestedFormat, RequestedFormatType};
use nokhwa::{Camera, NokhwaError};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// One processed frame: the flat Top, Bottom, Left, Right sample row plus the
/// layout that produced it. Keeping them together means mappings always resolve
/// against the right edge ranges, even right after the processor settings change.
#[derive(Debug, Clone)]
pub struct CaptureFrame {
    pub layout: SampleLayout,
    pub samples: Vec<Rgb<u8>>,
}

#[derive(Clone)]
pub struct CaptureResults {
    inner: Arc<Mutex<Option<Arc<CaptureFrame>>>>,
}

impl CaptureResults {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(None)),
        }
    }

    pub fn latest(&self) -> Option<Arc<CaptureFrame>> {
        self.inner.lock().ok()?.clone()
    }

    fn publish(&self, frame: Arc<CaptureFrame>) {
        if let Ok(mut latest) = self.inner.lock() {
            *latest = Some(frame);
        }
    }
}

pub enum CaptureCommand {
    UpdateProcessor(ProcessorConfig),
    Stop,
}

pub struct CaptureSlot {
    pub results: CaptureResults,
    pub commands: mpsc::Sender<CaptureCommand>,
    handle: Option<JoinHandle<()>>,
}

impl CaptureSlot {
    pub fn stop(&mut self) {
        let _ = self.commands.send(CaptureCommand::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for CaptureSlot {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Owns a webcam and its [`FrameProcessor`].
///
/// `nokhwa::Camera` is not `Send`, so construct this on the thread that will
/// call [`process_next_frame`](Self::process_next_frame) / [`run`](Self::run),
/// or use [`WebCapture::start`] to spawn that thread for you.
pub struct WebCapture {
    camera: Camera,
    processor: FrameProcessor,
    results: CaptureResults,
    rgb_buffer: Vec<u8>,
    logged_format: bool,
    frame_count: u32,
    fps_timer: Instant,
    total_capture_time: Duration,
    total_process_time: Duration,
}

impl WebCapture {
    pub fn new(
        camera_index: u32,
        fps: u32,
        processor: FrameProcessor,
    ) -> Result<Self, NokhwaError> {
        Self::new_with_results(camera_index, fps, processor, CaptureResults::new())
    }

    pub fn start(
        id: &str,
        camera_index: u32,
        fps: u32,
        processor: FrameProcessor,
    ) -> Result<CaptureSlot, NokhwaError> {
        let (init_tx, init_rx) = mpsc::sync_channel(1);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let results = CaptureResults::new();
        let thread_results = results.clone();
        let thread_name = format!("webcam-capture-{id}");

        let handle = std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let mut capture = match WebCapture::new_with_results(
                    camera_index,
                    fps,
                    processor,
                    thread_results,
                ) {
                    Ok(capture) => capture,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };

                let _ = init_tx.send(Ok(()));
                if let Err(e) = capture.run(cmd_rx) {
                    eprintln!("webcam capture stopped: {e}");
                }
            })
            .expect("failed to spawn webcam-capture thread");

        init_rx
            .recv()
            .expect("webcam-capture thread exited before init")?;

        Ok(CaptureSlot {
            results,
            commands: cmd_tx,
            handle: Some(handle),
        })
    }

    fn new_with_results(
        camera_index: u32,
        fps: u32,
        processor: FrameProcessor,
        results: CaptureResults,
    ) -> Result<Self, NokhwaError> {
        let index = CameraIndex::Index(camera_index);
        let requested =
            RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
        let mut camera = Camera::new(index, requested)?;
        camera.set_frame_rate(fps)?;
        camera.open_stream()?;

        Ok(Self {
            camera,
            processor,
            results,
            rgb_buffer: Vec::new(),
            logged_format: false,
            frame_count: 0,
            fps_timer: Instant::now(),
            total_capture_time: Duration::ZERO,
            total_process_time: Duration::ZERO,
        })
    }

    pub fn results(&self) -> CaptureResults {
        self.results.clone()
    }

    pub fn process_next_frame(&mut self) -> Result<Arc<CaptureFrame>, NokhwaError> {
        let capture_start = Instant::now();
        let frame = self.camera.frame()?;
        let capture_duration = capture_start.elapsed();

        self.frame_count += 1;
        let width = frame.resolution().width();
        let height = frame.resolution().height();

        // `frame.buffer()` is the camera's native format (MJPEG, YUYV, NV12, ...),
        // not RGB. Decode into a reused RGB888 buffer before sampling.
        let rgb_len = width as usize * height as usize * BufferReader::BYTES_PER_PIXEL;
        if self.rgb_buffer.len() != rgb_len {
            self.rgb_buffer.resize(rgb_len, 0);
        }
        if !self.logged_format {
            println!(
                "camera source format: {:?} {}x{}",
                frame.source_frame_format(),
                width,
                height
            );
            self.logged_format = true;
        }
        frame.decode_image_to_buffer::<RgbFormat>(&mut self.rgb_buffer)?;
        let buffer = BufferReader::new(&self.rgb_buffer, width, height);

        let process_start = Instant::now();
        let frame_out = Arc::new(CaptureFrame {
            layout: self.processor.layout(),
            samples: self.processor.process_frame(&buffer),
        });
        let process_duration = process_start.elapsed();

        self.results.publish(Arc::clone(&frame_out));

        self.total_capture_time += capture_duration;
        self.total_process_time += process_duration;
        self.log_fps_if_needed(rgb_len);

        Ok(frame_out)
    }

    pub fn run(&mut self, commands: mpsc::Receiver<CaptureCommand>) -> Result<(), NokhwaError> {
        loop {
            while let Ok(command) = commands.try_recv() {
                match command {
                    CaptureCommand::Stop => return Ok(()),
                    CaptureCommand::UpdateProcessor(config) => self.processor.apply_config(&config),
                }
            }
            self.process_next_frame()?;
        }
    }

    fn log_fps_if_needed(&mut self, buffer_len: usize) {
        let elapsed = self.fps_timer.elapsed().as_secs_f64();
        if elapsed < 1.0 {
            return;
        }

        let fps = self.frame_count as f64 / elapsed;
        let avg_capture_ms =
            (self.total_capture_time.as_secs_f64() / self.frame_count as f64) * 1000.0;
        let avg_process_ms =
            (self.total_process_time.as_secs_f64() / self.frame_count as f64) * 1000.0;
        let total_frame_ms = avg_capture_ms + avg_process_ms;

        println!(
            "FPS: {:.2} | Capture: {:.2}ms | Process: {:.2}ms | Total: {:.2}ms | Size: {}",
            fps, avg_capture_ms, avg_process_ms, total_frame_ms, buffer_len
        );

        self.frame_count = 0;
        self.total_capture_time = Duration::ZERO;
        self.total_process_time = Duration::ZERO;
        self.fps_timer = Instant::now();
    }
}
