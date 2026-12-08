# pl-mpv-ipc

Chinese version: [README.zh-CN.md](README.zh-CN.md)

A small Rust crate for controlling an mpv process through JSON IPC and for
running the subtitle probe used when a playlist opens.

It wraps line-delimited JSON commands, request/response matching, property
access, event streaming for Unix sockets and Windows named pipes, and one
high-level subtitle candidate probe.

The low-level client connects to an existing mpv process. The optional
`start_probe` helper starts a hidden mpv process, connects to it, and
returns a `ProbeSession`. The session owns that mpv process and IPC
client. The caller can probe, keep using the same client, or stop it.

## Scope

- Connect to an existing mpv IPC endpoint.
- Send JSON commands and wait for matching responses.
- Read and write mpv properties.
- Observe properties and receive mpv events.
- Support Unix domain sockets and Windows named pipes.
- Retry connection for up to 5 seconds after mpv starts.
- Use a 2-second timeout for each command response.
- Start a hidden probe instance and let the caller stop it.
- Probe embedded text subtitle tracks through mpv IPC.
- Return candidate tracks, previews, notes, and default selection.

## Non-goals

- The low-level client never launches mpv.
- No app-specific subtitle source discovery.
- No built-in app config or private data.
- No built-in app paths; callers pass paths as arguments.
- No Tauri, `plcore`, or application logging dependency.
- No hidden global state inside the crate.

## Dependency

```toml
[dependencies]
pl-mpv-ipc = { git = "https://github.com/dozr83/pl-mpv-ipc.git" }
```

## Public API

The crate root re-exports the public surface:

```rust
pub use ass::{AssAlign, AssText}; // ASS text helper
pub use client::MpvClient; // shared IPC client
pub use endpoint::endpoint; // endpoint name helper
pub use error::{MpvIpcError, MpvIpcResult}; // result alias
pub use subtitle_layout::{
    max_spacer, // spacer clamp
    SubtitleLayout, // subtitle geometry
    SubtitleStyle, // text or bar style
};
pub use subtitle::{
    start_probe, // starts hidden mpv and IPC
    ProbeSession, // owns a probe session
    SubtitleCandidate, // one subtitle candidate
    SubtitleProbe, // all subtitle results
};
```

### Endpoint

```rust
// Build a unique IPC endpoint name.
pub fn endpoint(prefix: &str, tag: u64) -> String
```

Builds a unique IPC endpoint name.

- Unix: `/tmp/<prefix>-<tag>.sock`
- Windows: `\\.\pipe\<prefix>-<tag>`

The caller must pass the same endpoint to mpv with
`--input-ipc-server=<endpoint>` and to `MpvClient::connect`.

### Error type

```rust
pub enum MpvIpcError {
    Connect(String), // TCP or socket connect failed
    Io(String), // socket or pipe I/O failed
    Json(String), // JSON encode or decode failed
    Timeout, // request timed out
    Disconnected, // IPC connection closed
    LockPoisoned, // internal mutex was poisoned
    Mpv(String), // mpv returned an error
}

pub type MpvIpcResult<T> = Result<T, MpvIpcError>; // crate result
```

`MpvIpcError` implements `Display` and `std::error::Error`.

### Client

```rust
pub struct MpvClient // shared IPC client handle
```

`MpvClient` is safe to share through `Arc`.

```rust
pub fn connect(
    endpoint: &str, // IPC endpoint from endpoint()
    event_tx: Sender<Value>, // event channel sender
) -> MpvIpcResult<Arc<MpvClient>> // connected client
```

Connects to mpv and starts the internal reader thread.

The reader thread:

- consumes command responses by `request_id`;
- forwards messages with an `event` field to `event_tx`;
- marks the client as disconnected when the connection drops.

### Commands and properties

```rust
pub fn is_alive(&self) -> bool // IPC link is usable

pub fn command(
    &self,
    args: Vec<Value>, // command and arguments
) -> MpvIpcResult<Value> // raw mpv response

pub fn get_property(
    &self,
    name: &str, // property name
) -> Option<Value> // None when missing

pub fn set_property(
    &self,
    name: &str, // property name
    value: Value, // new value
) -> MpvIpcResult<()> // result

pub fn observe_property(
    &self,
    id: u64, // observation id
    name: &str, // property name
) -> MpvIpcResult<()> // result

pub fn num_prop(
    &self,
    name: &str, // property name
) -> f64 // 0.0 when missing
```

`get_property` returns `None` when mpv reports no useful value.
`num_prop` returns `0.0` for missing or non-numeric values.

### Playback helpers

```rust
pub fn seek(&self, pos: f64) -> MpvIpcResult<()> // seek in seconds

pub fn osd_overlay(
    &self,
    id: u64, // overlay id
    data: &str, // ASS text
) -> MpvIpcResult<()> // result

pub fn osd_remove(
    &self,
    id: u64, // overlay id
) -> MpvIpcResult<()> // remove overlay

pub fn keybind(
    &self,
    key: &str, // key name
    cmd: &str, // mpv command
) -> MpvIpcResult<()> // result

pub fn keyunbind(&self, key: &str) -> MpvIpcResult<()> // ignore key

pub fn show_text(
    &self,
    text: &str, // text to show
    duration_ms: u64, // display time
) -> MpvIpcResult<()> // result

pub fn quit(&self) -> MpvIpcResult<()> // fire and forget
```

`keyunbind` rebinds the key to `ignore` because this mpv build may not
provide a separate `keyunbind` command.

`quit` sends the command without waiting for a response because mpv may
exit before it can reply.

`osd_overlay` sends one `osd-overlay` command with `res_x=0` and
`res_y=720`. `res_x=0` lets mpv derive the width from the video
aspect ratio. `res_y=720` is the virtual canvas height. `data` holds
the text and ASS tags for content, color, font size, alignment, and
position. Call `osd_remove(id)` only to clear the overlay. For a
custom canvas, send the raw `osd-overlay` command through
`client.command(...)`.

### ASS text helper

```rust
pub struct AssText { /* private */ }

impl AssText {
    pub fn new(text: &str) -> Self // text content
    // Sets position and anchor point.
    pub fn at(self, x: i32, y: i32, align: AssAlign) -> Self
    pub fn font_size(self, size: u32) -> Self // font size
    pub fn color(self, hex: &str) -> Self // text color
    pub fn outline(self, width: u32, hex: &str) -> Self // width/color
    pub fn build(self) -> String // data for osd_overlay
}

pub enum AssAlign {
    TopLeft, // \an7
    TopCenter, // \an8
    TopRight, // \an9
    MiddleLeft, // \an4
    Center, // \an5
    MiddleRight, // \an6
    BottomLeft, // \an1
    BottomCenter, // \an2
    BottomRight, // \an3
}
```

`AssText` builds only common text tags: position and anchor, font
size, text color, and outline. It writes no shadow (`\shad0`). Unset
fields use mpv defaults. `build()` returns the `data` string for
`osd_overlay`; it does not send a command. For bars or custom ASS
tags, send the raw `osd-overlay` command through `client.command(...)`.

### Subtitle layout helper

```rust
pub struct SubtitleLayout { /* private */ }

impl SubtitleLayout {
    pub fn new(text: &str) -> Self // text content
    pub fn font_size(self, size: f64) -> Self // 60 on 720 canvas
    pub fn aspect(self, ratio: f64) -> Self // width from video ratio
    pub fn x_pct(self, pct: f64) -> Self // 0=left, 50=center
    pub fn bottom_gap(self, px: f64) -> Self // raise bottom; 720 px
    pub fn spacer_lines(self, n: f64) -> Self // count; up 1.25 * font
    pub fn top_gap(self, px: f64) -> Self // floor for bar top; 0=off
    pub fn style(self, style: SubtitleStyle) -> Self // text style
    pub fn build(self) -> String // data for osd_overlay
}

pub enum SubtitleStyle {
    Plain, // white text + black outline
    Black, // black text + white outline
    WhiteBg { // white bar + black text
        width_pct: f64, // % of canvas width
        height_pct: f64, // % of canvas height; 0 = 20%
    },
}

pub fn max_spacer(font_size: f64, bottom_gap: f64) -> f64;
```

All coordinates use the 720-high virtual canvas. Width is
`max(round(720 * aspect), 640)`, so 16:9 gives 1280x720. These are
not screen pixels. `aspect` does not set the video aspect; it tells
the layout how wide the 720-high canvas is. Pass the actual video
width/height ratio from mpv.

`font_size(60)` means 60 units on that 720-high canvas (about 8.3%
of its height). mpv scales the whole canvas to the real screen, so
this is not screen pixels.
`bottom_gap` and `top_gap` are also 720-canvas units.
`spacer_lines` is a count; each line moves the block up by
`font_size * 1.25`.
`width_pct` and `height_pct` are percentages of the canvas, not the
screen.

Horizontal position is set by `x_pct` (default 50 = center; 0 is
left, 100 is right). Vertical position is controlled by `bottom_gap`
and `spacer_lines`; both move the block up. Text is bottom-anchored,
so extra lines grow upward and the bottom edge stays fixed. WhiteBg
does not clip text to the bar; text taller than the bar extends above
it. `top_gap` only applies to WhiteBg. It is a floor for the bar top
y: if the calculated top is above `top_gap` (a smaller y), the bar is
pushed down to `top_gap`. `0` disables it; it is not a normal top
margin.

Let `x = res_x * x_pct / 100`. Plain/Black use a bottom-center anchor
at `(x, y)`, where `y = 720 - bottom_gap - spacer * step`, clamped by
`max_spacer`. WhiteBg uses `bar_w = res_x * width_pct / 100`,
`bar_h = 720 * height_pct / 100`, `left = x - bar_w / 2`, and
`top = max(720 - bottom_gap - spacer * step - bar_h, top_gap)`.
The bar uses a top-left anchor at `(left, top)`. Text uses a
bottom-center anchor at `(x, top + bar_h)`. `height_pct = 0` means
20%.

`Plain`/`Black` and `WhiteBg` share the same 720 canvas, x center,
bottom edge, and spacer step. The difference is the payload:

- `Plain`/`Black`: one text event. No bar. The text bottom is the
  shared bottom edge.
- `WhiteBg`: bar plus text. They start from the same bottom y. The
  bar top is `bottom - bar_h`, then clamped by `top_gap`; the text
  bottom is `bar_top + bar_h`, so a clamp moves both down. Bar width
  and height are fixed percentages and do not measure the text. Text
  taller than the bar grows above it instead of resizing the bar.

Callers do not pass raw bar left/top or text x/y. `WhiteBg` computes
them from `x_pct`, `bottom_gap`, `spacer_lines`, and the bar
percentages, then returns one `data` string.

`build()` returns `data` for `osd_overlay`. Use `max_spacer` to clamp
the `w`/`s` adjustment. For other layouts, send raw commands.

### Subtitle probe

```rust
pub enum DetectedLang {
    EnglishOnly, // pure English
    Bilingual, // Chinese + English
    NoEnglish, // no English
    Unknown, // probed but inconclusive
}

pub struct SubtitleCandidate {
    pub index: usize, // candidate order
    pub source_kind: String, // embedded / same_dir / playlang
    pub label: String, // display label
    pub path: String, // subtitle file path
    pub sid: u64, // mpv track id
    pub declared_lang: Option<String>, // raw metadata; display only
    pub detected_lang: Option<DetectedLang>, // probe; selection
    pub zh_sid: u64, // paired track id
    pub cue_count: usize, // sampled cue count
    pub truncated: bool, // preview was cut short
    pub selectable: bool, // can be selected
    pub preview: Vec<String>, // sample lines
    pub default: bool, // recommended candidate
}

pub struct SubtitleProbe {
    pub candidates: Vec<SubtitleCandidate>, // all candidates
    pub notes: Vec<String>, // probe notes
}

pub struct ProbeSession { /* private */ } // owns hidden mpv

impl ProbeSession {
    // Shares the client for the same hidden mpv.
    pub fn client(&self) -> &Arc<MpvClient>

    // Sends IPC commands; switches tracks for previews.
    pub fn probe(
        &self,
        lang_order: &[String], // language order
        external: &[SubtitleCandidate], // local SRT candidates
    ) -> MpvIpcResult<SubtitleProbe> // full result

    // Stops hidden mpv and closes IPC.
    pub fn stop(self) -> MpvIpcResult<()>
}

// Side effect: starts mpv and opens IPC; caller stops it.
pub fn start_probe(
    mpv_path: &str, // mpv executable
    config_dir: Option<&str>, // optional config dir
    video_path: &str, // video to probe
) -> MpvIpcResult<ProbeSession> // live session
```

`source_kind` is the subtitle origin. `declared_lang` is the raw
metadata tag and is display-only; it is never used for automatic
selection. `detected_lang` is the normalized result from probing the
subtitle text; only this field drives automatic selection. `None`
means the text was not probed; `Some(DetectedLang::Unknown)` means it
was probed but the language was inconclusive. For external
candidates, the caller must fill `detected_lang` if they should
participate in automatic selection.

`start_probe` starts hidden mpv with `--no-video`, `--ao=null`, and
`--pause=yes`, then opens its IPC endpoint. It returns a live
`ProbeSession`. The process stays alive after probing.

`session.probe(...)` waits for the video, reads tracks, switches
`sid` and `secondary-sid` internally for previews, then returns all
candidates. The caller does not manage track switching.

`session.client()` shares the client for the same mpv. Use it for more
commands before stopping.

Call `session.stop()` when done. Dropping the session also stops mpv.
There is no built-in delay or auto-close. The caller controls lifetime.

MePlayer can keep the session while the picker is open, use its client
if needed, then stop it before normal playback.

## Examples

### Scenario: connect and run commands

```rust
use pl_mpv_ipc::{endpoint, MpvClient, MpvIpcError, MpvIpcResult};
use serde_json::json; // JSON values
use std::sync::mpsc; // event channel

fn run() -> MpvIpcResult<()> { // result and error type
    let ep = endpoint("myapp", 1); // unique endpoint
    // Start mpv with --input-ipc-server=<ep>.
    let (tx, _rx) = mpsc::channel(); // event channel
    let client = MpvClient::connect(&ep, tx)?; // connect

    println!("alive: {}", client.is_alive()); // link state
    let args = vec![json!("get_property"), json!("path")]; // args
    let raw = client.command(args)?; // raw response
    client.set_property("pause", json!(true))?; // pause
    let pause = client.get_property("pause"); // Option<Value>
    client.observe_property(1, "time-pos")?; // observe
    let time = client.num_prop("time-pos"); // f64
    println!("{raw:?} {pause:?} {time}");
    Ok(())
}

fn show(err: MpvIpcError) { // error type
    println!("{err}"); // Display is implemented
}
```

### Scenario: control playback

Uses the client from the previous scenario.

```rust
client.seek(12.5)?; // seek in seconds
client.show_text("Hello", 1000)?; // show OSD text
client.keybind("q", "quit")?; // bind key
client.keyunbind("q")?; // restore key
client.quit()?; // fire and forget
```

### Scenario: show overlay text

This example uses the same values as the app's top-left text overlay:
position `(20, 15)`, font size `50`, white text, and a black outline
of width `25`. It only shows text; it is not tied to a UI area.

```rust
use pl_mpv_ipc::{AssAlign, AssText}; // ASS text helper

let data = AssText::new("Hello") // text content
    .at(20, 15, AssAlign::TopLeft) // \an7\pos(20,15)
    .font_size(50) // \fs50
    .color("#FFFFFF") // white text
    .outline(25, "#000000") // \bord25; 50/2
    .build(); // data for osd_overlay

client.osd_overlay(2, &data)?; // one command
client.osd_remove(2)?; // clear when needed
```

`AssText` and `SubtitleLayout` are separate helpers. `at` places
arbitrary text at an absolute canvas point; `spacer_lines` is part of
the bottom-anchored subtitle layout. Use one per overlay event; across
different slots, both can run: text in 2, subtitle in 1.

### Scenario: show a plain subtitle

This is the normal subtitle path: bottom-center text with a black
outline, no white bar. The vertical position is computed first, then
one `data` string is sent.

```rust
use pl_mpv_ipc::{SubtitleLayout, SubtitleStyle};

let data = SubtitleLayout::new("Hello") // text content
    .font_size(60) // \fs60 on 720-high canvas
    .aspect(16.0 / 9.0) // 16:9 -> 1280x720
    .x_pct(50.0) // \an2 x = 1280 * 50% = 640
    .bottom_gap(0) // no extra bottom gap
    .spacer_lines(1) // reserve 1 line = 75
    .style(SubtitleStyle::Plain) // white text + black outline
    .build(); // \an2\pos(640,645)...

client.osd_overlay(1, &data)?; // subtitle slot
client.osd_remove(1)?; // clear when needed
```

`Plain` writes `\bord3\shad0\fs60`, so the text bottom is
`y = max(720 - 0 - 1 * 75, 75) = 645`. Extra lines grow upward.
`spacer_lines` is clamped by `max_spacer(60, 0)`, which is `8` here.

### Scenario: show a white-bar subtitle

This example uses a 16:9 video. `aspect` does not change the video;
it only tells the layout that the 720-high canvas is 1280 wide.
`x_pct(50.0)` centers text horizontally. `bottom_gap` and
`spacer_lines` move the block up.

```rust
use pl_mpv_ipc::{SubtitleLayout, SubtitleStyle};

let data = SubtitleLayout::new("Hello") // text content
    .font_size(60) // 60 units on 720-high canvas
    .aspect(16.0 / 9.0) // width 1280; pass video ratio
    .x_pct(50.0) // text x = 1280 * 50% = 640
    .bottom_gap(0) // text bottom moves up by 0
    .spacer_lines(1) // reserve 1 line: up 75; y=645
    .top_gap(0) // 0 = no top clamp; bar y=501
    // WhiteBg: bar bottom = text bottom = 645
    .style(SubtitleStyle::WhiteBg { // white bar
        width_pct: 90.0, // 90% of 1280 = 1152
        height_pct: 20.0, // 20% of 720 = 144
    })
    .build(); // data for osd_overlay

client.osd_overlay(1, &data)?; // subtitle slot
client.osd_remove(1)?; // clear when needed
```

Position inputs are `x_pct`, `bottom_gap`, and `spacer_lines`.
The two vertical values start from the bottom and move the block up:
`y = 720 - bottom_gap - spacer * step`. Here `step = 60 * 1.25 = 75`,
so `spacer_lines(1)` moves the bottom edge from 720 to 645.
This example puts the bar at `(64, 501)`, size `1152x144`.
The bar bottom and text bottom are both `645`; the bar top is
`645 - 144 = 501`. Text is bottom-center at `(640, 645)`.
Plain/Black would use `(640, 645)` without a bar. More lines grow
upward; the bottom edge stays fixed. WhiteBg does not clip text to
the bar.
Here the bar top is 501, so `top_gap(0)` does nothing. If a TV crops
the top, set 40 to keep the bar top at least 40 units down.

### Scenario: probe subtitles

```rust
use pl_mpv_ipc::start_probe; // starts hidden mpv
use serde_json::json; // JSON values

let external = Vec::new(); // no local SRT
let lang_order = vec!["en".to_string(), "zh".to_string()];
let session = start_probe("mpv", None, "video.mkv")?; // start
let result = session.probe(&lang_order, &external)?; // probe
// result is SubtitleProbe with all candidates.
session.client().set_property("pause", json!(true))?; // reuse
session.stop()?; // stop when done
```

## Implemented behavior notes

- Commands time out after 2 seconds.
- Connection retry lasts up to 5 seconds.
- Pending requests are woken when mpv closes the IPC connection.
- Events are plain `serde_json::Value` objects from mpv.
- `start_probe` leaves hidden mpv running.
- `probe` changes tracks internally to collect previews.
- `stop` and `Drop` stop hidden mpv and close IPC.
- The caller controls when to reuse the client or stop the session.
- The crate keeps no application-specific strings or paths.

## License

This project is licensed under the MIT License. See `LICENSE`.
