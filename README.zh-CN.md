# pl-mpv-ipc

英文版本：[README.md](README.md)

一个通过 JSON IPC 控制 mpv 进程，并提供播放列表打开时所需字幕探测
能力的小型 Rust crate。

它封装了按行分隔的 JSON 命令、请求/响应匹配、属性读写，以及
Unix socket 和 Windows named pipe 的事件流，也提供一个高层字幕候选探测接口。

底层客户端只连接已经存在的 mpv 进程。`start_probe` 辅助函数会启动
隐藏 mpv、建立 IPC 连接，并返回 `ProbeSession`。这个 session 持有 mpv
进程和 IPC client。调用方可以探测、继续复用同一个 client，或者停止它。

## 范围

- 连接到已有的 mpv IPC endpoint。
- 发送 JSON 命令并等待匹配的响应。
- 读写 mpv 属性。
- 观察属性并接收 mpv 事件。
- 支持 Unix domain socket 和 Windows named pipe。
- mpv 启动后最多重试连接 5 秒。
- 每个命令响应超时为 2 秒。
- 启动隐藏探测实例，由调用方决定何时停止。
- 通过 mpv IPC 探测内嵌文本字幕轨。
- 返回候选轨道、预览、提示和默认选择。

## 非目标

- 底层客户端不会启动 mpv。
- 不做应用特定的本地字幕来源发现。
- 不内置应用配置或私有数据。
- 不内置应用路径；调用方把路径作为参数传入。
- 不依赖 Tauri、`plcore` 或应用日志。
- crate 内部不保存隐藏的全局状态。

## 依赖

```toml
[dependencies]
pl-mpv-ipc = { git = "https://github.com/dozr83/pl-mpv-ipc.git" }
```

## 公开接口

crate 根重新导出公开接口：

```rust
pub use ass::{AssAlign, AssText}; // ASS 文本工具
pub use client::MpvClient; // 共享 IPC 客户端
pub use endpoint::endpoint; // endpoint 生成
pub use error::{MpvIpcError, MpvIpcResult}; // 错误与结果别名
pub use subtitle_layout::{
    max_spacer, // 间距上限
    SubtitleLayout, // 字幕布局
    SubtitleStyle, // 文字或白底
};
pub use subtitle::{
    start_probe, // 启动隐藏 mpv 并建立 IPC
    ProbeSession, // 持有探测会话
    SubtitleCandidate, // 单个字幕候选
    SubtitleProbe, // 全部字幕结果
};
```

### IPC endpoint

```rust
// 生成唯一的 IPC endpoint 名称。
pub fn endpoint(prefix: &str, tag: u64) -> String
```

生成唯一的 IPC endpoint 名称。

- Unix: `/tmp/<prefix>-<tag>.sock`
- Windows: `\\.\pipe\<prefix>-<tag>`

调用方必须把同一个 endpoint 传给 mpv 的
`--input-ipc-server=<endpoint>` 和 `MpvClient::connect`。

### 错误类型

```rust
pub enum MpvIpcError {
    Connect(String), // 连接失败
    Io(String), // socket 或 pipe I/O 失败
    Json(String), // JSON 编解码失败
    Timeout, // 请求超时
    Disconnected, // IPC 连接已关闭
    LockPoisoned, // 内部锁已损坏
    Mpv(String), // mpv 返回错误
}

pub type MpvIpcResult<T> = Result<T, MpvIpcError>; // 结果别名
```

`MpvIpcError` 实现了 `Display` 和 `std::error::Error`。

### 客户端

```rust
pub struct MpvClient // 可共享的 IPC 客户端句柄
```

`MpvClient` 可以通过 `Arc` 安全共享。

```rust
pub fn connect(
    endpoint: &str, // endpoint() 生成的 IPC endpoint
    event_tx: Sender<Value>, // 事件通道发送端
) -> MpvIpcResult<Arc<MpvClient>> // 已连接的客户端
```

连接到 mpv 并启动内部读取线程。

读取线程会：

- 根据 `request_id` 消费命令响应；
- 将带 `event` 字段的消息转发给 `event_tx`；
- 连接断开时把客户端标记为已断开。

### 命令与属性

```rust
pub fn is_alive(&self) -> bool // IPC 连接可用

pub fn command(
    &self,
    args: Vec<Value>, // 命令及参数
) -> MpvIpcResult<Value> // mpv 原始响应

pub fn get_property(
    &self,
    name: &str, // 属性名
) -> Option<Value> // 缺失时为 None

pub fn set_property(
    &self,
    name: &str, // 属性名
    value: Value, // 新值
) -> MpvIpcResult<()> // 结果

pub fn observe_property(
    &self,
    id: u64, // 观察 id
    name: &str, // 属性名
) -> MpvIpcResult<()> // 结果

pub fn num_prop(
    &self,
    name: &str, // 属性名
) -> f64 // 缺失时为 0.0
```

当 mpv 没有返回有效值时，`get_property` 返回 `None`。  
缺失值或非数字值时，`num_prop` 返回 `0.0`。

### 播放辅助接口

```rust
pub fn seek(&self, pos: f64) -> MpvIpcResult<()> // 按秒跳转

pub fn osd_overlay(
    &self,
    id: u64, // overlay 编号
    data: &str, // ASS 文本
) -> MpvIpcResult<()> // 结果

pub fn osd_remove(
    &self,
    id: u64, // overlay id
) -> MpvIpcResult<()> // 移除 overlay

pub fn keybind(
    &self,
    key: &str, // 按键名
    cmd: &str, // mpv 命令
) -> MpvIpcResult<()> // 结果

pub fn keyunbind(&self, key: &str) -> MpvIpcResult<()> // 忽略按键

pub fn show_text(
    &self,
    text: &str, // 显示文本
    duration_ms: u64, // 显示时长
) -> MpvIpcResult<()> // 结果

pub fn quit(&self) -> MpvIpcResult<()> // 发送后不等待
```

当前 mpv 构建可能没有单独的 `keyunbind` 命令，因此
`keyunbind` 会把按键重新绑定为 `ignore`。

`quit` 只发送命令，不等待响应，因为 mpv 可能在回复前退出。

`osd_overlay` 只发一条 `osd-overlay` 命令，内部固定使用
`res_x=0` 和 `res_y=720`。`res_x=0` 让 mpv 按视频比例自动算宽度，
`res_y=720` 是虚拟画布高度。`data` 里放文字和 ASS 标签，标签控制
内容、颜色、字号、对齐和位置。需要清掉时再调用 `osd_remove(id)`。
要自定义画布，直接用 `client.command(...)` 发原始 `osd-overlay` 命令。

### ASS 文本工具

```rust
pub struct AssText { /* 私有字段 */ }

impl AssText {
    pub fn new(text: &str) -> Self // 文字内容
    // 设置位置和对齐点。
    pub fn at(self, x: i32, y: i32, align: AssAlign) -> Self
    pub fn font_size(self, size: u32) -> Self // 字号
    pub fn color(self, hex: &str) -> Self // 文字颜色
    pub fn outline(self, width: u32, hex: &str) -> Self // 宽度 + 颜色
    pub fn build(self) -> String // 给 osd_overlay 的 data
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

`AssText` 只生成常用文字标签：位置和对齐、字号、文字颜色、描边。
不写阴影（`\shad0`）。没设置的字段交给 mpv 默认值。`build()`
返回给 `osd_overlay` 的 `data` 字符串，不会自己发命令。背景条或
特殊 ASS 标签，仍然用 `client.command(...)` 发原始命令。

### 字幕布局工具

```rust
pub struct SubtitleLayout { /* 私有字段 */ }

impl SubtitleLayout {
    pub fn new(text: &str) -> Self // 文字内容
    pub fn font_size(self, size: f64) -> Self // 60 在 720 高画布上是 60
    pub fn aspect(self, ratio: f64) -> Self // 画布宽度；传视频宽高比
    pub fn x_pct(self, pct: f64) -> Self // 0=左，50=居中
    pub fn bottom_gap(self, px: f64) -> Self // 从底部上移；720 画布单位
    pub fn spacer_lines(self, n: f64) -> Self // 行数；上移 1.25×字号
    pub fn top_gap(self, px: f64) -> Self // 白条顶部 y 下限；0=不限制
    pub fn style(self, style: SubtitleStyle) -> Self // 文字样式
    pub fn build(self) -> String // 给 osd_overlay 的 data
}

pub enum SubtitleStyle {
    Plain, // 白字 + 黑描边
    Black, // 黑字 + 白描边
    WhiteBg { // 白底 + 黑字
        width_pct: f64, // 占画布宽度 %
        height_pct: f64, // 占画布高度 %；0 = 20%
    },
}

pub fn max_spacer(font_size: f64, bottom_gap: f64) -> f64;
```

所有坐标都在 720 高的虚拟画布上，不是屏幕像素。宽度为
`max(round(720 × aspect), 640)`，16:9 时是 1280x720。
`aspect` 不是设置视频宽高比，只是告诉布局 720 高的画布有多宽；
调用时传 mpv 读到的实际视频宽高比。

`font_size(60)` 表示在 720 高画布上是 60 单位，约占画布高度的
8.3%。mpv 会把整张画布缩放到实际屏幕，所以它不是屏幕像素。
`bottom_gap`、`top_gap`
也是 720 画布单位；`spacer_lines` 是行数，每行让字幕整体上移
`font_size × 1.25`。`width_pct`、`height_pct` 是画布宽高的
百分比，不是屏幕百分比。

水平位置由 `x_pct` 设置（默认 50=居中；0=左，100=右）。
垂直位置由 `bottom_gap` 和 `spacer_lines` 控制，两个都是往上移。
文字底部对齐，所以行数变多时向上生长，底边不动。WhiteBg 不会把
文字裁在白条内；文字比白条高时会伸到白条上方。`top_gap` 只对
WhiteBg 生效。它是白条顶部 y 的下限：算出的顶部如果高于它
（y 更小），白条就往下压到 `top_gap`。`0` 表示不启用，不是普通
上边距。

设 `x = res_x × x_pct / 100`。Plain/Black 使用底部居中对齐，
坐标是 `(x, y)`，其中 `y = 720 - bottom_gap - spacer × step`，
并由 `max_spacer` 限制。WhiteBg 的白条宽度为
`res_x × width_pct / 100`，高度为 `720 × height_pct / 100`，
左边为 `x - bar_w / 2`，
顶部为 `max(720 - bottom_gap - spacer × step - bar_h, top_gap)`。
白条使用左上角对齐，坐标是 `(left, top)`。文字使用底部居中对齐，
坐标是 `(x, top + bar_h)`。`height_pct = 0` 表示 20%。

`Plain`/`Black` 和 `WhiteBg` 共用同一个 720 画布、水平中心、
底边基准和行距。区别在生成的内容：

- `Plain`/`Black`：只有一条文字事件，不画白条；文字底边就是
  共用的底部 y。
- `WhiteBg`：白条加文字。两者从同一个底部 y 开始。白条顶部是
  `底部 y - bar_h`，再被 `top_gap` 限制；文字底边是
  `白条顶部 + bar_h`，所以被限制时两者一起下移。白条宽高是固定
  百分比，不测量文字；文字比  白条高时向上伸出，不会把白条撑大。

调用方不传白条 left/top，也不传文字 x/y。`WhiteBg` 会根据
`x_pct`、`bottom_gap`、`spacer_lines` 和白条百分比自动算好，
最后返回一条 `data` 字符串。

`build()` 返回给 `osd_overlay` 的 `data`。`max_spacer` 用来限制
`w`/`s` 调整范围。其他布局直接发原始命令。

### 字幕探测

```rust
pub enum DetectedLang {
    EnglishOnly, // 纯英文
    Bilingual, // 中英双语
    NoEnglish, // 没有英文
    Unknown, // 探测了但判断不出
}

pub struct SubtitleCandidate {
    pub index: usize, // 候选序号
    pub source_kind: String, // embedded / same_dir / playlang
    pub label: String, // 显示名称
    pub path: String, // 字幕文件路径
    pub sid: u64, // mpv 轨道 id
    pub declared_lang: Option<String>, // 原始元数据；只展示
    pub detected_lang: Option<DetectedLang>, // 内容探测；用于选轨
    pub zh_sid: u64, // 配对轨道 id
    pub cue_count: usize, // 采样字幕条数
    pub truncated: bool, // 预览被截断
    pub selectable: bool, // 是否可选
    pub preview: Vec<String>, // 字幕预览行
    pub default: bool, // 推荐候选
}

pub struct SubtitleProbe {
    pub candidates: Vec<SubtitleCandidate>, // 全部候选
    pub notes: Vec<String>, // 探测提示
}

pub struct ProbeSession { /* 私有字段 */ } // 持有隐藏 mpv

impl ProbeSession {
    // 共享同一个隐藏 mpv 的 client。
    pub fn client(&self) -> &Arc<MpvClient>

    // 会发 IPC 命令；内部切换轨道读取预览。
    pub fn probe(
        &self,
        lang_order: &[String], // 语言顺序
        external: &[SubtitleCandidate], // 本地 SRT 候选
    ) -> MpvIpcResult<SubtitleProbe> // 完整结果

    // 停止隐藏 mpv 并关闭 IPC。
    pub fn stop(self) -> MpvIpcResult<()>
}

// 副作用：启动 mpv 并建立 IPC；由调用方停止。
pub fn start_probe(
    mpv_path: &str, // mpv 可执行文件
    config_dir: Option<&str>, // 可选配置目录
    video_path: &str, // 待探测视频
) -> MpvIpcResult<ProbeSession> // 存活会话
```

`source_kind` 是字幕来源。`declared_lang` 是元数据原始标签，只用于
展示，永远不参与自动选轨。`detected_lang` 是字幕正文探测后的规范结果，
自动选轨只看这个字段。`None` 表示没探测；`Some(DetectedLang::Unknown)`
表示探测了但判断不出语言。外部候选如果要参与自动选轨，调用方必须
自己填 `detected_lang`。

`start_probe` 会用 `--no-video`、`--ao=null` 和 `--pause=yes` 启动隐藏
mpv，然后建立 IPC 连接。它返回存活的 `ProbeSession`。探测结束后进程
仍然存活。

`session.probe(...)` 等待视频加载，读取轨道，内部切换 `sid` 和
`secondary-sid` 读取预览，然后返回全部候选。调用方不用管轨道切换。

`session.client()` 共享同一个 mpv 的 client。停止前可以用它继续发命令。

结束时调用 `session.stop()`。直接丢弃 session 也会停止 mpv。
crate 没有固定延迟，也不会自动关闭。生命周期由调用方决定。

MePlayer 可以在字幕选择器打开期间持有 session，需要时复用它的
client，然后在正常播放前停止它。

## 示例

### 场景：连接并发送命令

```rust
use pl_mpv_ipc::{endpoint, MpvClient, MpvIpcError, MpvIpcResult};
use serde_json::json; // JSON 值
use std::sync::mpsc; // 事件通道

fn run() -> MpvIpcResult<()> { // 结果与错误类型
    let ep = endpoint("myapp", 1); // 唯一 endpoint
    // 启动 mpv 时传入 --input-ipc-server=<ep>。
    let (tx, _rx) = mpsc::channel(); // 事件通道
    let client = MpvClient::connect(&ep, tx)?; // 连接

    println!("alive: {}", client.is_alive()); // IPC 状态
    let args = vec![json!("get_property"), json!("path")]; // 参数
    let raw = client.command(args)?; // 原始响应
    client.set_property("pause", json!(true))?; // 暂停
    let pause = client.get_property("pause"); // Option<Value>
    client.observe_property(1, "time-pos")?; // 观察
    let time = client.num_prop("time-pos"); // f64
    println!("{raw:?} {pause:?} {time}");
    Ok(())
}

fn show(err: MpvIpcError) { // 错误类型
    println!("{err}"); // 已实现 Display
}
```

### 场景：控制播放

使用上一个场景中的 `client`。

```rust
client.seek(12.5)?; // 按秒跳转
client.show_text("Hello", 1000)?; // 显示 OSD 文本
client.keybind("q", "quit")?; // 绑定按键
client.keyunbind("q")?; // 恢复按键
client.quit()?; // 发送后不等待
```

### 场景：显示 overlay 文字

这个示例用的参数和程序左上角文字一致：位置 `(20, 15)`、字号
`50`、白字、黑色描边宽度 `25`。这里只表示显示文字，不绑定具体
界面区域。

```rust
use pl_mpv_ipc::{AssAlign, AssText}; // ASS 文本工具

let data = AssText::new("Hello") // 文字内容
    .at(20, 15, AssAlign::TopLeft) // \an7\pos(20,15)
    .font_size(50) // \fs50
    .color("#FFFFFF") // 白字
    .outline(25, "#000000") // \bord25；50/2
    .build(); // 给 osd_overlay 的 data

client.osd_overlay(2, &data)?; // 一条命令
client.osd_remove(2)?; // 需要时清除
```

`AssText` 和 `SubtitleLayout` 是两个独立工具。`at` 用来把任意文字
放到画布绝对坐标；`spacer_lines` 属于底部对齐的字幕布局。一条
overlay 事件里用其中一个；不同编号可以同时用：文字用 2，字幕用 1。

### 场景：显示普通字幕

这是正常字幕路径：底部居中、白字黑描边、不画白底。位置先算好，
最后统一发一条 `data`。

```rust
use pl_mpv_ipc::{SubtitleLayout, SubtitleStyle};

let data = SubtitleLayout::new("Hello") // 文字内容
    .font_size(60) // \fs60；720 高画布
    .aspect(16.0 / 9.0) // 16:9 -> 1280x720
    .x_pct(50.0) // \an2 x = 1280 × 50% = 640
    .bottom_gap(0) // 底部额外间距 0
    .spacer_lines(1) // 预留 1 行 = 75
    .style(SubtitleStyle::Plain) // 白字 + 黑描边
    .build(); // \an2\pos(640,645)...

client.osd_overlay(1, &data)?; // 字幕编号
client.osd_remove(1)?; // 需要时清除
```

`Plain` 写 `\bord3\shad0\fs60`，文字底部是
`y = max(720 - 0 - 1 × 75, 75) = 645`。行数变多时向上长。
`spacer_lines` 会被 `max_spacer(60, 0)` 限制，这里是 `8`。

### 场景：显示白底字幕

这个例子按 16:9 视频算。`aspect` 不改变视频宽高比，只告诉布局
720 高的画布有多宽，所以 16:9 得到 1280 宽。`x_pct(50.0)` 让文字
水平居中；`bottom_gap` 和 `spacer_lines` 控制往上移多少。

```rust
use pl_mpv_ipc::{SubtitleLayout, SubtitleStyle};

let data = SubtitleLayout::new("Hello") // 文字内容
    .font_size(60) // 720 高画布上的 60 单位
    .aspect(16.0 / 9.0) // 宽度 1280；传视频宽高比
    .x_pct(50.0) // 文字 x = 1280 × 50% = 640
    .bottom_gap(0) // 文字底部上移 0 单位
    .spacer_lines(1) // 预留 1 行：上移 75；y=645
    .top_gap(0) // 0=不限制；白条实际 y=501
    // 白底：白条底边 = 文字底边 = 645
    .style(SubtitleStyle::WhiteBg { // 白底
        width_pct: 90.0, // 1280 的 90% = 1152
        height_pct: 20.0, // 720 的 20% = 144
    })
    .build(); // 给 osd_overlay 的 data

client.osd_overlay(1, &data)?; // 字幕编号
client.osd_remove(1)?; // 需要时清除
```

位置输入是 `x_pct`、`bottom_gap`、`spacer_lines`。两个垂直值都从
底部算，往上移动：`y = 720 - bottom_gap - spacer × step`。这里
`step = 60 × 1.25 = 75`，所以 `spacer_lines(1)` 把底边从 720
上移到 645。这个例子把白条放在 `(64, 501)`，大小 `1152x144`。
白条底边和文字底边都是 `645`；白条顶部是 `645 - 144 = 501`。
文字底部居中在 `(640, 645)`。
Plain/Black 不画白条，文字也在 `(640, 645)`。行数变多时文字向上
长，底边不动。WhiteBg 不会把文字裁在白条内。
这里白条顶部是 501，所以 `top_gap(0)` 不起作用。电视裁掉顶部时，
可以设 40，让白条顶部至少离画布顶 40 单位。

### 场景：探测字幕

```rust
use pl_mpv_ipc::start_probe; // 启动隐藏 mpv
use serde_json::json; // JSON 值

let external = Vec::new(); // 无本地 SRT
let lang_order = vec!["en".to_string(), "zh".to_string()];
let session = start_probe("mpv", None, "video.mkv")?; // 启动
let result = session.probe(&lang_order, &external)?; // 探测
// result 是 SubtitleProbe，包含全部候选。
session.client().set_property("pause", json!(true))?; // 复用
session.stop()?; // 用完停止
```

## 已实现的行为说明

- 命令响应超过 2 秒会超时。
- 连接重试最多持续 5 秒。
- mpv 关闭 IPC 连接时，挂起请求会被唤醒。
- 事件是来自 mpv 的原始 `serde_json::Value` 对象。
- `start_probe` 启动后隐藏 mpv 会继续存活。
- `probe` 内部切换轨道收集预览。
- `stop` 和 `Drop` 会停止隐藏 mpv 并关闭 IPC。
- 调用方决定继续复用 client 还是停止 session。
- crate 不保存应用特定字符串或路径。

## 协议

本项目采用 MIT 协议。详见 `LICENSE`。
