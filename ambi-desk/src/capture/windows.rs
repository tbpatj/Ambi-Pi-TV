//! Windows: DXGI Desktop Duplication, shrunk on the GPU.
//!
//! Each frame the desktop texture is copied into a texture with a full mip
//! chain and the GPU builds the mips (each level a box-filtered half of the
//! one above). Only the smallest level that is still at least the requested
//! size is read back to the CPU, then resized to exactly that size, so a 4K
//! desktop costs a few hundred KB of readback instead of 33 MB.
//!
//! Duplication is lost on resolution changes, UAC prompts, full-screen
//! exclusive games and the like; the capture thread then rebuilds it.

use super::{DisplayInfo, Frame, LatestFrame, bgra_to_rgb, pick_level, resize_area};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1,
    IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

/// How long one AcquireNextFrame waits, so the stop flag is seen promptly.
const ACQUIRE_TIMEOUT_MS: u32 = 100;
/// Wait before rebuilding a lost duplication (e.g. a UAC prompt is up).
const REBUILD_DELAY: Duration = Duration::from_millis(500);

/// An output (monitor) and the adapter (GPU) driving it.
struct Output {
    adapter: IDXGIAdapter1,
    output: IDXGIOutput,
    info: DisplayInfo,
}

fn outputs() -> Result<Vec<Output>, String> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|e| format!("DXGI unavailable: {e}"))?;
    let mut found = Vec::new();
    for a in 0.. {
        let adapter = match unsafe { factory.EnumAdapters1(a) } {
            Ok(adapter) => adapter,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(e) => return Err(format!("can't list GPUs: {e}")),
        };
        for o in 0.. {
            let output = match unsafe { adapter.EnumOutputs(o) } {
                Ok(output) => output,
                Err(_) => break,
            };
            let Ok(desc) = (unsafe { output.GetDesc() }) else {
                continue;
            };
            if !desc.AttachedToDesktop.as_bool() {
                continue;
            }
            let r = desc.DesktopCoordinates;
            let name_len = desc.DeviceName.iter().position(|&c| c == 0).unwrap_or(32);
            let device = String::from_utf16_lossy(&desc.DeviceName[..name_len]);
            let device = device.trim_start_matches(r"\\.\").to_string();
            let (width, height) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
            found.push(Output {
                adapter: adapter.clone(),
                output,
                info: DisplayInfo {
                    index: found.len(),
                    name: format!("{device} ({width}x{height})"),
                    id: device,
                    width,
                    height,
                    // The primary monitor's top-left is the desktop origin.
                    primary: r.left == 0 && r.top == 0,
                },
            });
        }
    }
    Ok(found)
}

pub fn list_displays() -> Result<Vec<DisplayInfo>, String> {
    Ok(outputs()?.into_iter().map(|o| o.info).collect())
}

pub struct Capturer {
    latest: LatestFrame,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub display: DisplayInfo,
}

impl Capturer {
    /// Capture `display` (index from [`list_displays`]; `None` = primary)
    /// at `width`x`height` (`None` = native size), at most `fps`.
    pub fn start(
        display: Option<usize>,
        size: Option<(u32, u32)>,
        fps: u32,
    ) -> Result<Self, String> {
        let latest = LatestFrame::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (init_tx, init_rx) = mpsc::sync_channel(1);
        let thread_latest = latest.clone();
        let thread_stop = Arc::clone(&stop);
        // D3D objects stay on this thread for their whole life.
        let thread = std::thread::Builder::new()
            .name("screen-capture".into())
            .spawn(move || {
                let mut grabber = match Grabber::new(display, size) {
                    Ok(grabber) => grabber,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                let _ = init_tx.send(Ok(grabber.info.clone()));
                grabber.run(fps, &thread_latest, &thread_stop);
            })
            .map_err(|e| format!("can't start the capture thread: {e}"))?;
        let info = init_rx
            .recv()
            .map_err(|_| "capture thread exited during setup".to_string())??;
        Ok(Self {
            latest,
            stop,
            thread: Some(thread),
            display: info,
        })
    }

    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.latest.get()
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Lives on the capture thread: the D3D device, the duplication and the
/// textures sized for the current desktop.
struct Grabber {
    display: Option<usize>,
    /// Requested output size; `None` = native.
    size: Option<(u32, u32)>,
    info: DisplayInfo,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    /// Desktop-sized, full mip chain, GPU only.
    mips: ID3D11Texture2D,
    mips_view: ID3D11ShaderResourceView,
    /// CPU-readable copy of one mip level.
    staging: ID3D11Texture2D,
    level: u32,
    level_size: (u32, u32),
}

fn texture_desc(width: u32, height: u32) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: 0,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    }
}

impl Grabber {
    fn new(display: Option<usize>, size: Option<(u32, u32)>) -> Result<Self, String> {
        let all = outputs()?;
        let chosen = match display {
            Some(i) => all
                .into_iter()
                .nth(i)
                .ok_or_else(|| format!("no display {i}; see --list-displays"))?,
            None => {
                let mut all = all;
                let i = all.iter().position(|o| o.info.primary).unwrap_or(0);
                if all.is_empty() {
                    return Err("no displays found".into());
                }
                all.swap_remove(i)
            }
        };

        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                &chosen.adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|e| format!("can't create a Direct3D 11 device: {e}"))?;
        let device = device.ok_or("Direct3D returned no device")?;
        let context = context.ok_or("Direct3D returned no device context")?;

        let output1: IDXGIOutput1 = chosen
            .output
            .cast()
            .map_err(|e| format!("display doesn't support duplication: {e}"))?;
        let (duplication, textures) = Self::duplicate(&device, &output1, size)?;
        let (mips, mips_view, staging, level, level_size) = textures;
        Ok(Self {
            display,
            size,
            info: chosen.info,
            context,
            duplication,
            mips,
            mips_view,
            staging,
            level,
            level_size,
        })
    }

    /// Start duplicating `output` and make textures for its current size.
    #[allow(clippy::type_complexity)]
    fn duplicate(
        device: &ID3D11Device,
        output: &IDXGIOutput1,
        size: Option<(u32, u32)>,
    ) -> Result<
        (
            IDXGIOutputDuplication,
            (
                ID3D11Texture2D,
                ID3D11ShaderResourceView,
                ID3D11Texture2D,
                u32,
                (u32, u32),
            ),
        ),
        String,
    > {
        let duplication = unsafe { output.DuplicateOutput(device) }.map_err(|e| {
            format!("can't duplicate the display ({e}); another app may be capturing it")
        })?;
        let desc = unsafe { duplication.GetDesc() };
        let (w, h) = (desc.ModeDesc.Width, desc.ModeDesc.Height);

        let mut mips_desc = texture_desc(w, h);
        mips_desc.MipLevels = 0; // full chain
        mips_desc.BindFlags = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32;
        mips_desc.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32;
        let mut mips = None;
        unsafe { device.CreateTexture2D(&mips_desc, None, Some(&mut mips)) }
            .map_err(|e| format!("can't create the scaling texture: {e}"))?;
        let mips = mips.ok_or("no scaling texture")?;
        let mut view = None;
        unsafe { device.CreateShaderResourceView(&mips, None, Some(&mut view)) }
            .map_err(|e| format!("can't create the scaling view: {e}"))?;
        let view = view.ok_or("no scaling view")?;

        let (level, (lw, lh)) = pick_level(w, h, size.unwrap_or((w, h)));
        let mut staging_desc = texture_desc(lw, lh);
        staging_desc.Usage = D3D11_USAGE_STAGING;
        staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }
            .map_err(|e| format!("can't create the readback texture: {e}"))?;
        let staging = staging.ok_or("no readback texture")?;
        Ok((duplication, (mips, view, staging, level, (lw, lh))))
    }

    fn rebuild(&mut self) -> Result<(), String> {
        let fresh = Self::new(self.display, self.size)?;
        *self = fresh;
        Ok(())
    }

    fn run(&mut self, fps: u32, latest: &LatestFrame, stop: &AtomicBool) {
        let interval = Duration::from_secs_f64(1.0 / fps.clamp(1, 240) as f64);
        let mut last = Instant::now() - interval;
        let mut logged = None::<String>;
        while !stop.load(Ordering::Relaxed) {
            // Throttle to `fps`. Duplication keeps accumulating changes while
            // we wait, so the next frame is the newest picture.
            let wait = interval.saturating_sub(last.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
            match self.grab() {
                Ok(Some(frame)) => {
                    last = Instant::now();
                    latest.set(frame);
                    logged = None;
                }
                Ok(None) => {} // screen unchanged
                Err(e) => {
                    if logged.as_deref() != Some(e.as_str()) {
                        eprintln!("screen capture: {e}; retrying");
                        logged = Some(e);
                    }
                    std::thread::sleep(REBUILD_DELAY);
                    if let Err(e) = self.rebuild()
                        && logged.as_deref() != Some(e.as_str())
                    {
                        eprintln!("screen capture: {e}");
                        logged = Some(e);
                    }
                }
            }
        }
    }

    /// One frame, or `None` if nothing changed within the timeout.
    fn grab(&mut self) -> Result<Option<Frame>, String> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe {
            self.duplication
                .AcquireNextFrame(ACQUIRE_TIMEOUT_MS, &mut info, &mut resource)
        } {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                return Err("display mode changed".into());
            }
            Err(e) => return Err(format!("frame grab failed: {e}")),
        }
        // Only the mouse moved: no new desktop image.
        if info.LastPresentTime == 0 {
            let _ = unsafe { self.duplication.ReleaseFrame() };
            return Ok(None);
        }
        let copied = resource
            .ok_or_else(|| "no desktop image".to_string())
            .and_then(|r| r.cast::<ID3D11Texture2D>().map_err(|e| e.to_string()))
            .map(|desktop| unsafe {
                self.context
                    .CopySubresourceRegion(&self.mips, 0, 0, 0, 0, &desktop, 0, None);
            });
        // Release as soon as the desktop is copied so Windows can reuse it.
        let _ = unsafe { self.duplication.ReleaseFrame() };
        copied?;

        unsafe {
            self.context.GenerateMips(&self.mips_view);
            self.context
                .CopySubresourceRegion(&self.staging, 0, 0, 0, 0, &self.mips, self.level, None);
        }
        let (lw, lh) = (self.level_size.0 as usize, self.level_size.1 as usize);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|e| format!("readback failed: {e}"))?;
        let stride = mapped.RowPitch as usize;
        // SAFETY: Map succeeded, so pData points at `RowPitch * height`
        // readable bytes until Unmap, and we copy them out before that.
        let rgb = unsafe {
            let bgra = std::slice::from_raw_parts(mapped.pData as *const u8, stride * lh);
            let rgb = bgra_to_rgb(bgra, lw, lh, stride);
            self.context.Unmap(&self.staging, 0);
            rgb
        };
        let (dw, dh) = self.size.unwrap_or((self.info.width, self.info.height));
        Ok(Some(Frame {
            width: dw,
            height: dh,
            rgb: resize_area(&rgb, lw, lh, dw as usize, dh as usize),
        }))
    }
}
