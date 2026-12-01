---
name: Config LEDs interpolator
overview: Load a unified config, spawn N webcam+processor pairs, interpolate their sample rows onto addressable and non-addressable LED strips (with the old lerp bugs fixed), write GPIO only on a real Pi, and keep pixels/config/samples in shared AppState so a later websocket/RTC layer can stream and mutate them.
todos:
  - id: config
    content: Add serde AppConfig (captures + devices), load/save config.json, sample file
    status: completed
  - id: processor-layout
    content: Fix edge order to Top/Bottom/Left/Right, SampleLayout, mutable processor params + capture command channel
    status: completed
  - id: interpolator
    content: Implement inclusive-span RGB lerp mapper with clamp + reverse LED ranges
    status: completed
  - id: led-strips
    content: "LedStrip + LedOutput trait: NullOutput, optional rs_ws281x and rppal PWM behind feature rpi"
    status: completed
  - id: platform
    content: Runtime Raspberry Pi model check + feature-gated backend selection
    status: completed
  - id: app-state
    content: AppState from config, 60Hz tick, snapshot/update_device (partial patch) and other mutation hooks, replace main loop
    status: completed
  - id: live-spawn
    content: AppState add/remove capture and LedStrip at runtime; persist to config; startup uses the same paths
    status: completed
  - id: manual-control
    content: Per-strip control_mode Follow vs Manual so websocket can freeze pixels and write specific LEDs above capture/settings
    status: completed
  - id: source-list
    content: Per-device sources[] with mappings on each source plus selected_source; select_source swaps input and mappings on the next tick
    status: completed
isProject: false
---

# Config-driven captures, LED strips, and interpolator

The old C++ app is a 60 Hz loop: one capture, N devices, JSON on disk, GPIO only on the Pi `functioning-leds` branch. This pass ports that runtime core into Rust without the HTTP server. Shared in-memory state is the source of truth so a later websocket/RTC layer can read and write the same objects.

```mermaid
flowchart LR
  configJson[config.json] --> appState[AppState]
  appState --> captures[WebCapture threads]
  captures --> samples[CaptureResults]
  samples --> interpolator[ColorInterpolator]
  appState --> strips[LedStrip]
  interpolator --> strips
  strips --> pixels[pixel buffer]
  pixels --> gpio[Ws281x or PWM]
  pixels --> preview[NullOutput]
  gpio --> piPins[Pi GPIO pins]
  preview --> laterWs[future websocket or RTC]
```



## 1. Unified config

Add a single serde file (default `config.json`, override with `AMBI_PI_CONFIG`) instead of the old three-file split. Load at startup; keep a copy on `AppState` so later API updates can mutate it and write back to disk.

Shape:

```json
{
  "captures": [
    {
      "id": "tv",
      "camera_index": 0,
      "fps": 30,
      "processor": {
        "iterations": { "x": 60, "y": 40 },
        "sample_size": { "x": 40, "y": 40 },
        "padding": { "x": 0, "y": 0 },
        "deadzone": { "threshold": 70, "decrease": 38.0, "power": 3.0 }
      }
    }
  ],
  "devices": [
    {
      "id": "strip-1",
      "name": "TV strip",
      "type": "addressable",
      "pin": 18,
      "led_count": 120,
      "brightness": 255,
      "powered": true,
      "selected_source": "tv-hdmi",
      "sources": [
        {
          "id": "tv-hdmi",
          "type": "capture",
          "capture_id": "tv",
          "mappings": [
            { "led_start": 0, "led_end": 59, "map_start": 0, "map_end": 59 }
          ]
        },
        {
          "id": "solid-red",
          "type": "solid",
          "color": [255, 0, 0],
          "mappings": [
            { "led_start": 0, "led_end": 119, "map_start": 0, "map_end": 0 }
          ]
        }
      ]
    }
  ]
}
```

Non-addressable devices use `"type": "non_addressable"` and `"pins": { "r": 17, "g": 27, "b": 22 }` instead of `pin` / `led_count`.

Ship a sample `config.json` in the repo. Missing file → create from defaults and keep running.

Types live in a new `[src/config.rs](ambi-pi-server/src/config.rs)`. Reuse serde (already in `[Cargo.toml](ambi-pi-server/Cargo.toml)`).

## 2. AppState as the live program

Replace the isolated loop in [`src/main.rs`](ambi-pi-server/src/main.rs) with:

1. Load config
2. Build empty `AppState`
3. For each config entry, call the same `add_capture` / `add_device` used at runtime
4. Tick devices at ~60 Hz: pull latest samples → interpolate → write pixel buffer → `output.render()`

`AppState` holds (id-keyed maps, not Vecs, so add/remove is cheap):

- `config: Arc<RwLock<AppConfig>>`
- `captures: HashMap<String, CaptureSlot>` (`CaptureResults` + command channel + join handle)
- `devices: HashMap<String, LedStrip>`
- `on_pi: bool`

Public methods now (used by main; later by HTTP/WS): `snapshot()`, `add_capture`, `remove_capture`, `add_device`, `remove_device`, `update_capture`, `update_device`, `add_source`, `remove_source`, `select_source`, `device_pixels(id)`, `capture_samples(id)`. Every mutation updates **running objects and `config.json`**.

Capture-thread commands (needed because `nokhwa::Camera` is not `Send`): `UpdateProcessor(ProcessorParams)`, `UpdateDeadzone`, `Stop`. Add `FrameProcessor::set_params` so TV settings can change without restarting the camera.

## 2b. Spawn and remove on the fly

Yes. Startup is not a special path — it is just applying config through these methods. The later web API will call the same ones.

**Captures**

- `add_capture(CaptureConfig)` spawns a new `"webcam-capture-{id}"` thread via the existing `WebCapture::start` pattern (camera is created on that thread because it is not `Send`).
- `remove_capture(id)` sends `Stop`, joins the thread, drops the slot. Devices still pointing at that `capture_id` skip interpolation that tick (black / last pixels) until retargeted.
- `update_capture` patches processor/deadzone over the command channel. Changing `camera_index` or `fps` is a stop + respawn of that one slot.

**LED strips**

- `add_device(DeviceConfig)` allocates the pixel buffer, picks `Ws281x` / `PwmRgb` / `Null` from platform, and inserts into the map. The next 60 Hz tick starts writing it.
- `remove_device(id)` fills black, `render()`s once, drops the GPIO backend, removes from the map.
- `update_device(id, patch)` is the settings path. It takes a partial `DevicePatch` (only set fields change) and applies it to the live strip **and** `config.json`. Same method the later API will call.

**`update_device` in place (no GPIO rebuild)**

- `name`, `brightness`, `powered`
- `selected_source` (same as `select_source`)
- `sources` / mappings (replace or patch a named source)
- `control_mode` is runtime-only and is **not** part of this patch (use `set_control_mode`)

**`update_device` rebuilds that strip only** when hardware identity changes: `type`, `pin` / `pins`, or `led_count`. Internally that is still remove+add of this one device (black frame on the old pin, new buffer/backend). `id` cannot change.

Unknown id → error. Pin conflicts after a pin patch → reject and leave the live strip unchanged.

Reject duplicate ids, two captures on the same `camera_index`, and two devices on the same GPIO pin. Tick iterates whatever is currently in the maps (behind a mutex so a future WS thread can add while main is rendering).

## 2c. Sources and selected_source

Each strip owns `sources: Vec<Source>` plus `selected_source: String` (source id, not an index). Mappings live **on the source**, not on the device, so a capture vs an animation vs a solid can each have its own LED-to-sample layout.

Follow-mode tick:

1. Resolve `sources` by `selected_source`
2. Pull that source's color row (capture samples, solid, later animation)
3. Interpolate with **that source's mappings** into `pixels`
4. `render()`

`select_source(device_id, source_id)` only changes the pointer. Next tick uses the new input and mappings. No strip rebuild, no GPIO re-init.

`add_source` / `remove_source` / `update_source` persist on the device. Removing the selected source falls back to the first remaining source, or black if the list is empty. Duplicate source ids on one device are rejected.

`control_mode: Manual` still wins over whichever source is selected.

## 3. Fix processor output layout

Current order in `[frame_processor.rs](ambi-pi-server/src/frame_processing/frame_processor.rs)` is Left, Right, Top, Bottom. Old mappings and the future API assume a 1×N row of **Top, Bottom, Left, Right**:

- Top: `0 .. iterations.x`
- Bottom: `iterations.x .. 2x`
- Left: `2x .. 2x+y`
- Right: `2x+y .. 2x+2y`

Change the `par_iter` input order to match. Expose `SampleLayout` from processor params so config/API can publish named ranges instead of magic indexes.

## 4. LED devices and easy writes

Replace the unused stub in `[src/device/](ambi-pi-server/src/device/)` (empty `mod.rs`, unlinked `rgb.rs`) with real types.

Use `image::Rgb<u8>` everywhere — no packed `r<<16|g<<8|b` ints (that is where the old interpolator bit-shift bug lived).

`LedStrip`:

- `pixels: Vec<Rgb<u8>>` always present, even on Mac/desktop
- `set_led(i, rgb)`, `fill(rgb)`, `set_pixels(&[Rgb])`, `render()`
- `control_mode: Follow | Manual` (see §4b)
- `powered` / `brightness` applied at render
- Addressable: one color per LED
- Non-addressable: one RGB, derived by averaging the mapped sample range

`LedOutput` trait:

- `NullOutput` — buffer only (every non-Pi build; also used when compiled for Pi but not running on one)
- `Ws281xOutput` — addressable GPIO (`rs_ws281x`, same C lib as old `rpi_ws281x`)
- `PwmRgbOutput` — non-addressable 3-pin PWM (`rppal`)

## 4b. Manual LED control (websocket takeover)

Per strip, not global. Name: `control_mode` (`Follow` | `Manual`) — clearer than `overriding`.

- **Follow** (default): each tick applies the **selected source** (its input + its mappings) into `pixels`, then `render()`.
- **Manual**: tick does **not** apply capture/settings. `pixels` stay as last written. `set_led` / `fill` / `set_pixels` still work, so a websocket can drive specific LEDs. `render()` still runs so GPIO/preview stay live.

`set_led` / `fill` / `set_pixels` auto-enter `Manual` so a WS client does not need two messages. `set_control_mode(Follow)` resumes the selected source on the next tick.

`powered: false` still wins in both modes (output black). Brightness still applies at render. `Manual` is **runtime-only** — not written to `config.json`, so a restart returns to Follow.

AppState: `set_control_mode(id, mode)`, `set_led(id, index, rgb)`, `set_pixels(id, &[Rgb])`. Snapshot includes `control_mode` so clients know who owns the strip.

## 5. Interpolator (fixed lerp)

New `[src/device/interpolator.rs](ambi-pi-server/src/device/interpolator.rs)` maps a short 1D sample row onto a longer (or shorter) LED span. Same function for capture output and, later, animation rows.

Old bugs to not copy:

- Packed-int `interpolate()`: `(int)x << 16 | (int)y << 8 | (int)z` does not parenthesize shifts; lerp in RGB channel space instead
- Exclusive span `abs(mapE-mapS)` without `+1` compressed mappings; use inclusive count
- OOB indexes wrapped to column `0`; clamp to the mapping segment
- Upsample lerped, downsample snapped; one remap for both
- Downsample loop missing `ledCount` guard

Correct remap for a mapping `(led_start, led_end, map_start, map_end)`:

```text
led_n  = abs(led_end - led_start) + 1
map_n  = abs(map_end - map_start) + 1
for i in 0..led_n:
    t = if led_n == 1 { 0.0 } else { i / (led_n - 1) }
    sample_pos = map_start_min + t * (map_n - 1)
    color = lerp(samples[floor], samples[ceil], frac)
    write pixels[led_start + i * sign]
```

Clamp sample indexes to `[0, samples.len())` and LED indexes to the strip. Reverse `led_end < led_start` still supported.

Each source on a strip is one of:

- `Capture { capture_id, mappings }` — implemented now
- `Solid { color, mappings }` — implemented now
- `Animation { animation_id, mappings }` — type + mappings now; playback later

The interpolator always takes `&[Rgb<u8>]` plus the **selected source's mappings**. Switching `selected_source` is how we change capture device or animation without touching pin/`led_count`.

## 6. Pi vs everything else

Do **not** pull GPIO crates on Mac. Use a cargo feature plus a runtime model check (better than `#ifdef` alone: aarch64 Linux is not always a Pi).

```toml
[features]
default = []
rpi = ["dep:rs_ws281x", "dep:rppal"]

[dependencies]
rs_ws281x = { version = "0.5", optional = true }
rppal = { version = "0.22", optional = true }
```

Build on a Pi: `cargo build --release --features rpi`.

Runtime: read `/proc/device-tree/model` (fallback `/sys/firmware/devicetree/base/model`) for `"Raspberry Pi"`. Select backend:

- Pi **and** `--features rpi` → write configured pin(s)
- otherwise → `NullOutput`, pixels still update every frame

`[src/platform.rs](ambi-pi-server/src/platform.rs)` owns this. Hardware init failures log and fall back to null so desktop/dev never crash.

## 7. Transparency for the next web layer

Not implementing HTTP/WS/RTC now. Make data trivially streamable:

- LED pixels live in `LedStrip` and are readable without GPIO
- Capture samples already in `CaptureResults`
- Config is `serde` and round-trips
- `AppState::snapshot()` returns a clone-friendly struct: config + per-device pixels + per-capture samples + `on_pi`

Later, websocket/RTC serializes `snapshot()` and calls `add_*` / `remove_*` / `update_*` / `select_source` / `set_led` / `set_control_mode`. Pixel writes take over the strip via `Manual` until Follow is restored. `select_source` swaps input and mappings without leaving Follow.

## Out of scope (next)

- HTTP API, websocket, WebRTC
- PNG animation playback, presets, sleep/no-signal
- Mapping editor helpers (`show-length` / `show-mapping`)
- Frontend type alignment (`LEDDevice` vs mapping-based config)

