//! Line-delimited JSON-RPC client for mpv.
//!
//! Platform differences are confined to the connect/read functions here.
//! Unix uses a domain socket; Windows uses a named pipe.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufWriter, Write};
#[cfg(unix)]
use std::io::{BufRead, BufReader};
#[cfg(windows)]
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{MpvIpcError, MpvIpcResult};

#[cfg(unix)]
type Conn = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Conn = std::fs::File;

#[cfg(windows)]
mod win_pipe {
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    extern "system" {
        fn PeekNamedPipe(
            pipe: *mut core::ffi::c_void,
            buf: *mut core::ffi::c_void,
            size: u32,
            read: *mut u32,
            avail: *mut u32,
            left: *mut u32,
        ) -> i32;
    }

    /// Bytes currently readable in the pipe; None when the handle is invalid.
    pub fn available(f: &std::fs::File) -> Option<u32> {
        let mut avail: u32 = 0;
        let ok = unsafe {
            PeekNamedPipe(
                f.as_raw_handle() as *mut core::ffi::c_void,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut avail,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            None
        } else {
            Some(avail)
        }
    }
}

/// Read mpv output line by line; None when the connection drops.
struct LineReader {
    #[cfg(unix)]
    inner: BufReader<Conn>,
    #[cfg(windows)]
    conn: Conn,
    #[cfg(windows)]
    buf: Vec<u8>,
}

impl LineReader {
    fn new(conn: Conn) -> Self {
        #[cfg(unix)]
        {
            Self {
                inner: BufReader::new(conn),
            }
        }
        #[cfg(windows)]
        {
            Self {
                conn,
                buf: Vec::with_capacity(8192),
            }
        }
    }

    fn next_line(&mut self) -> Option<String> {
        #[cfg(unix)]
        {
            let mut s = String::new();
            loop {
                match self.inner.read_line(&mut s) {
                    Ok(0) => return None,
                    Ok(_) => {
                        let t = s.trim_end_matches(['\r', '\n']);
                        if t.is_empty() {
                            s.clear();
                            continue;
                        }
                        return Some(t.to_string());
                    }
                    Err(_) => return None,
                }
            }
        }
        #[cfg(windows)]
        {
            loop {
                if let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = self.buf.drain(..=pos).collect();
                    let t = String::from_utf8_lossy(&line);
                    let t = t.trim_end_matches(['\r', '\n']);
                    if !t.is_empty() {
                        return Some(t.to_string());
                    }
                    continue;
                }
                match win_pipe::available(&self.conn) {
                    Some(0) => thread::sleep(Duration::from_millis(3)),
                    Some(_) => {
                        let mut tmp = [0u8; 8192];
                        match self.conn.read(&mut tmp) {
                            Ok(0) | Err(_) => return None,
                            Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                        }
                    }
                    None => return None,
                }
            }
        }
    }
}

#[cfg(unix)]
fn connect_once(path: &str) -> std::io::Result<Conn> {
    std::os::unix::net::UnixStream::connect(path)
}

#[cfg(windows)]
fn connect_once(path: &str) -> std::io::Result<Conn> {
    std::fs::OpenOptions::new().read(true).write(true).open(path)
}

/// Retry for up to 5 seconds: the socket may not exist right after spawn.
fn connect_with_retry(path: &str) -> MpvIpcResult<Conn> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match connect_once(path) {
            Ok(c) => return Ok(c),
            Err(e) => {
                if Instant::now() >= deadline {
                    return Err(MpvIpcError::Connect(format!(
                        "{}: {}",
                        path, e
                    )));
                }
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

/// Shared IPC client handle.
pub struct MpvClient {
    writer: Mutex<BufWriter<Conn>>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Value>>>,
    alive: AtomicBool,
}

impl MpvClient {
    /// Connect and start the read thread; events come back via `event_tx`.
    pub fn connect(
        path: &str,
        event_tx: Sender<Value>,
    ) -> MpvIpcResult<Arc<Self>> {
        let conn = connect_with_retry(path)?;
        let read_conn = conn.try_clone().map_err(|e| {
            MpvIpcError::Io(format!("copy IPC handle: {e}"))
        })?;

        let client = Arc::new(Self {
            writer: Mutex::new(BufWriter::new(conn)),
            next_id: AtomicU64::new(0),
            pending: Mutex::new(HashMap::new()),
            alive: AtomicBool::new(true),
        });

        let weak = Arc::downgrade(&client);
        thread::spawn(move || {
            let mut reader = LineReader::new(read_conn);
            while let Some(line) = reader.next_line() {
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let Some(c) = weak.upgrade() else { break };
                if let Some(rid) = v.get("request_id").and_then(|x| x.as_u64())
                {
                    let tx =
                        c.pending.lock().ok().and_then(|mut p| p.remove(&rid));
                    if let Some(tx) = tx {
                        let _ = tx.send(v);
                    }
                    continue;
                }
                if v.get("event").is_some() {
                    let _ = event_tx.send(v);
                }
            }
            if let Some(c) = weak.upgrade() {
                c.alive.store(false, Ordering::Relaxed);
                if let Ok(mut p) = c.pending.lock() {
                    for (_, tx) in p.drain() {
                        let _ = tx.send(json!({"error": "mpv closed"}));
                    }
                }
            }
        });

        Ok(client)
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    fn send_value(&self, v: &Value) -> MpvIpcResult<()> {
        let line = serde_json::to_string(v)
            .map_err(|e| MpvIpcError::Json(e.to_string()))?;
        let mut w = self
            .writer
            .lock()
            .map_err(|_| MpvIpcError::LockPoisoned)?;
        w.write_all(line.as_bytes())
            .and_then(|_| w.write_all(b"\n"))
            .and_then(|_| w.flush())
            .map_err(|e| {
                self.alive.store(false, Ordering::Relaxed);
                MpvIpcError::Io(format!("write IPC: {e}"))
            })
    }

    /// Send a command and wait up to 2 seconds for its response.
    pub fn command(&self, args: Vec<Value>) -> MpvIpcResult<Value> {
        if !self.is_alive() {
            return Err(MpvIpcError::Disconnected);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| MpvIpcError::LockPoisoned)?
            .insert(id, tx);
        if let Err(e) =
            self.send_value(&json!({"command": args, "request_id": id}))
        {
            if let Ok(mut p) = self.pending.lock() {
                p.remove(&id);
            }
            return Err(e);
        }

        let v = match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(mut p) = self.pending.lock() {
                    p.remove(&id);
                }
                return Err(MpvIpcError::Timeout);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Ok(mut p) = self.pending.lock() {
                    p.remove(&id);
                }
                return Err(MpvIpcError::Disconnected);
            }
        };
        if v.get("error").and_then(|e| e.as_str()) == Some("success") {
            Ok(v.get("data").cloned().unwrap_or(Value::Null))
        } else {
            let err = v
                .get("error")
                .and_then(|e| e.as_str())
                .unwrap_or("unknown error");
            Err(MpvIpcError::Mpv(err.to_string()))
        }
    }

    fn simple(&self, name: &str, args: Vec<Value>) -> MpvIpcResult<()> {
        let mut all = Vec::with_capacity(args.len() + 1);
        all.push(json!(name));
        all.extend(args);
        self.command(all).map(|_| ())
    }

    pub fn set_property(
        &self,
        name: &str,
        value: Value,
    ) -> MpvIpcResult<()> {
        self.simple("set_property", vec![json!(name), value])
    }

    pub fn get_property(&self, name: &str) -> Option<Value> {
        self.command(vec![json!("get_property"), json!(name)])
            .ok()
            .filter(|v| !v.is_null())
    }

    pub fn observe_property(
        &self,
        id: u64,
        name: &str,
    ) -> MpvIpcResult<()> {
        self.simple("observe_property", vec![json!(id), json!(name)])
    }

    pub fn osd_overlay(&self, id: u64, data: &str) -> MpvIpcResult<()> {
        // res_x=0 lets mpv derive width from the video aspect ratio.
        self.simple(
            "osd-overlay",
            vec![
                json!(id),
                json!("ass-events"),
                json!(data),
                json!(0),
                json!(720),
            ],
        )
    }

    pub fn osd_remove(&self, id: u64) -> MpvIpcResult<()> {
        self.simple(
            "osd-overlay",
            vec![
                json!(id),
                json!("none"),
                json!(""),
                json!(0),
                json!(0),
            ],
        )
    }

    pub fn seek(&self, pos: f64) -> MpvIpcResult<()> {
        self.simple(
            "seek",
            vec![json!(pos), json!("absolute"), json!("exact")],
        )
    }

    pub fn keybind(&self, key: &str, cmd: &str) -> MpvIpcResult<()> {
        self.simple("keybind", vec![json!(key), json!(cmd)])
    }

    /// This mpv build has no keyunbind command: rebinding to `ignore` is
    /// equivalent.
    pub fn keyunbind(&self, key: &str) -> MpvIpcResult<()> {
        self.simple("keybind", vec![json!(key), json!("ignore")])
    }

    /// Don't wait for a response: mpv exits on quit before replying.
    pub fn quit(&self) -> MpvIpcResult<()> {
        self.send_value(&json!({"command": ["quit"]}))
    }

    /// Show an OSD message.
    pub fn show_text(
        &self,
        text: &str,
        duration_ms: u64,
    ) -> MpvIpcResult<()> {
        self.simple("show-text", vec![json!(text), json!(duration_ms)])
    }

    /// Read a numeric property; 0.0 when absent or non-numeric.
    pub fn num_prop(&self, name: &str) -> f64 {
        self.get_property(name)
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    }
}
