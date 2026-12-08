//! Subtitle probing over mpv IPC.
//!
//! Embedded text tracks come from the hidden mpv instance. Local subtitle
//! candidates are supplied by the caller through `ProbeSession::probe`.

use serde_json::{json, Value};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use crate::client::MpvClient;
use crate::endpoint::endpoint;
use crate::error::{MpvIpcError, MpvIpcResult};
use pl_subtitle_text::{classify_lines, DetectedLang};

/// One candidate subtitle.
#[derive(Debug, Clone)]
pub struct SubtitleCandidate {
    pub index: usize,
    /// Where the subtitle came from: embedded / same_dir / playlang.
    pub source_kind: String,
    pub label: String,
    pub path: String,
    pub sid: u64,
    /// Raw metadata language tag; display only, never used for selection.
    pub declared_lang: Option<String>,
    /// Language detected from subtitle text; only this drives auto-selection.
    pub detected_lang: Option<DetectedLang>,
    pub zh_sid: u64,
    pub cue_count: usize,
    pub truncated: bool,
    pub selectable: bool,
    pub preview: Vec<String>,
    pub default: bool,
}

#[derive(Debug, Clone)]
pub struct SubtitleProbe {
    pub candidates: Vec<SubtitleCandidate>,
    pub notes: Vec<String>,
}

/// Owns the hidden mpv process and its IPC client.
pub struct ProbeSession {
    client: Arc<MpvClient>,
    child: Option<Child>,
    video_path: String,
}

impl ProbeSession {
    /// Shares the client for the same hidden mpv.
    pub fn client(&self) -> &Arc<MpvClient> {
        &self.client
    }

    /// Reads tracks, switches them for previews, and returns candidates.
    pub fn probe(
        &self,
        lang_order: &[String],
        external: &[SubtitleCandidate],
    ) -> MpvIpcResult<SubtitleProbe> {
        if !self.client.is_alive() {
            return Err(MpvIpcError::Disconnected);
        }
        let mut notes = Vec::new();
        let mut list = external.to_vec();
        let tracks = wait_tracks(&self.client, &self.video_path);

        if let Some(tracks) = tracks.as_ref() {
            let embedded: Vec<SubtitleCandidate> = tracks
                .iter()
                .filter(|t| {
                    track_str(t, "type") == "sub"
                        && !t
                            .get("external")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                })
                .map(embedded_candidate)
                .collect();
            list.splice(0..0, embedded);
        } else {
            notes.push("no matching video tracks".to_string());
        }

        for (i, c) in list.iter_mut().enumerate() {
            c.index = i;
        }

        if let Some(tracks) = tracks.as_ref() {
            if !tracks.is_empty() {
                probe_embedded(&self.client, &mut list);
            }
        }

        let default = list
            .iter()
            .enumerate()
            .filter(|(_, c)| c.selectable && c.detected_lang.is_some())
            .min_by_key(|(_, c)| default_rank(c, lang_order))
            .map(|(i, _)| i);
        let zh_sid = list
            .iter()
            .filter_map(|c| {
                candidate_zh_score(c).map(|score| (score, c.sid))
            })
            .min_by_key(|(score, sid)| (*score, *sid))
            .map(|(_, sid)| sid)
            .unwrap_or(0);
        for c in list.iter_mut() {
            c.zh_sid = zh_sid;
        }
        if let Some(i) = default {
            list[i].default = true;
            if let Some(tracks) = tracks.as_ref() {
                if !tracks.is_empty() && self.client.is_alive() {
                    apply_final_selection(
                        &self.client,
                        &list[i],
                        zh_sid,
                    );
                }
            }
        }

        Ok(SubtitleProbe {
            candidates: list,
            notes,
        })
    }

    /// Stops the hidden mpv and closes IPC.
    pub fn stop(mut self) -> MpvIpcResult<()> {
        let _ = self.client.quit();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok(())
    }
}

impl Drop for ProbeSession {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Starts hidden mpv with `--no-video`, `--ao=null`, and `--pause=yes`.
pub fn start_probe(
    mpv_path: &str,
    config_dir: Option<&str>,
    video_path: &str,
) -> MpvIpcResult<ProbeSession> {
    let tag = (std::process::id() as u64) * 1000
        + PROBE_SEQ.fetch_add(1, Ordering::Relaxed)
        + 1;
    let ep = endpoint("pl-mpv-ipc-probe", tag);
    #[cfg(unix)]
    let _ = std::fs::remove_file(&ep);

    let mut cmd = Command::new(mpv_path);
    if let Some(dir) = config_dir {
        cmd.arg(format!("--config-dir={}", dir));
    }
    cmd.arg(format!("--input-ipc-server={}", ep));
    cmd.arg("--no-video");
    cmd.arg("--ao=null");
    cmd.arg("--pause=yes");
    cmd.arg(video_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let child = cmd.spawn().map_err(|e| {
        MpvIpcError::Connect(format!("spawn mpv: {e}"))
    })?;
    let (tx, _rx) = mpsc::channel();
    let client = match MpvClient::connect(&ep, tx) {
        Ok(c) => c,
        Err(e) => {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };

    Ok(ProbeSession {
        client,
        child: Some(child),
        video_path: video_path.to_string(),
    })
}

fn same_path(a: &str, b: &str) -> bool {
    !a.is_empty() && std::path::Path::new(a) == std::path::Path::new(b)
}

fn wait_tracks(
    client: &MpvClient,
    video_path: &str,
) -> Option<Vec<Value>> {
    for _ in 0..20 {
        if !client.is_alive() {
            return None;
        }
        let path = client
            .get_property("path")
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_default();
        if same_path(&path, video_path) {
            if let Some(tracks) = client
                .get_property("track-list")
                .and_then(|v| v.as_array().cloned())
            {
                if tracks.iter().any(|t| {
                    matches!(track_str(t, "type"), "video" | "audio")
                }) {
                    return Some(tracks);
                }
            }
        } else if !path.is_empty() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

fn track_id(t: &Value) -> u64 {
    t.get("id").and_then(|v| v.as_u64()).unwrap_or(0)
}

fn track_str<'a>(t: &'a Value, key: &str) -> &'a str {
    t.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn is_text_track(t: &Value) -> bool {
    let codec = track_str(t, "codec").to_ascii_lowercase();
    !matches!(
        codec.as_str(),
        "hdmv_pgs_subtitle"
            | "dvd_subtitle"
            | "dvb_subtitle"
            | "xsub"
    ) && !t.get("image").and_then(|v| v.as_bool()).unwrap_or(false)
}

fn embedded_candidate(t: &Value) -> SubtitleCandidate {
    let sid = track_id(t);
    let raw_lang = track_str(t, "lang");
    let title = track_str(t, "title");
    let codec = track_str(t, "codec");
    let shown_lang = if raw_lang.is_empty() {
        "unknown"
    } else {
        raw_lang
    };
    let shown_title = if title.is_empty() { codec } else { title };
    SubtitleCandidate {
        index: 0,
        source_kind: "embedded".to_string(),
        label: format!(
            "embedded #{} · {} · {}",
            sid, shown_lang, shown_title
        ),
        path: String::new(),
        sid,
        declared_lang: if raw_lang.trim().is_empty() {
            None
        } else {
            Some(raw_lang.to_string())
        },
        detected_lang: None,
        zh_sid: 0,
        cue_count: 0,
        truncated: false,
        selectable: sid > 0 && is_text_track(t),
        preview: Vec::new(),
        default: false,
    }
}

fn sid_prop(client: &MpvClient, name: &str) -> u64 {
    client
        .get_property(name)
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(0)
}

fn select_pair(
    client: &MpvClient,
    main: u64,
    secondary: u64,
) -> MpvIpcResult<()> {
    let old_main = sid_prop(client, "sid");
    let old_secondary = sid_prop(client, "secondary-sid");
    if (main > 0 && old_secondary == main)
        || (secondary > 0 && old_main == secondary)
    {
        let _ = client.set_property("secondary-sid", json!("no"));
        let _ = client.set_property("sid", json!("no"));
    }
    if main > 0 {
        if sid_prop(client, "sid") != main {
            client.set_property("sid", json!(main))?;
        }
    } else {
        let _ = client.set_property("sid", json!("no"));
    }
    if secondary > 0 && secondary != main {
        if sid_prop(client, "secondary-sid") != secondary {
            client.set_property("secondary-sid", json!(secondary))?;
        }
    } else {
        let _ = client.set_property("secondary-sid", json!("no"));
    }
    let _ = client.set_property("secondary-sub-visibility", json!(false));
    Ok(())
}

fn preview_lines(value: Option<Value>) -> Vec<String> {
    let mut out = Vec::new();
    for line in value.and_then(|v| v.as_array().cloned()).unwrap_or_default()
    {
        let text = line
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if text.is_empty() {
            continue;
        }
        out.push(text.to_string());
        if out.len() == 8 {
            break;
        }
    }
    out
}

fn probe_embedded(client: &MpvClient, list: &mut [SubtitleCandidate]) {
    let sids: Vec<u64> = list
        .iter()
        .filter(|c| c.source_kind == "embedded" && c.selectable)
        .map(|c| c.sid)
        .collect();
    if sids.is_empty() {
        return;
    }
    let old_readahead = client
        .get_property("demuxer-readahead-secs")
        .and_then(|v| v.as_f64());
    let _ = client.set_property("demuxer-readahead-secs", json!(30.0));
    let mut previews: std::collections::HashMap<u64, Vec<String>> =
        Default::default();

    for pair in sids.chunks(2) {
        if !client.is_alive() {
            break;
        }
        let main = pair[0];
        let secondary = pair.get(1).copied().unwrap_or(0);
        if select_pair(client, main, secondary).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        let mut main_preview = Vec::new();
        let mut secondary_preview = Vec::new();
        for _ in 0..8 {
            main_preview = preview_lines(client.get_property("sub-lines"));
            if secondary > 0 {
                secondary_preview =
                    preview_lines(client.get_property("secondary-sub-lines"));
            }
            let main_ready = main_preview.len() >= 3;
            let secondary_ready =
                secondary == 0 || secondary_preview.len() >= 3;
            if main_ready && secondary_ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        previews.insert(main, main_preview);
        if secondary > 0 {
            previews.insert(secondary, secondary_preview);
        }
    }
    if let Some(v) = old_readahead {
        let _ = client.set_property("demuxer-readahead-secs", json!(v));
    }

    for item in list.iter_mut().filter(|c| c.source_kind == "embedded") {
        let Some(preview) = previews.get(&item.sid) else {
            continue;
        };
        item.preview = preview.clone();
        if !preview.is_empty() {
            item.detected_lang = Some(classify_lines(preview));
        }
    }
}

fn candidate_zh_score(c: &SubtitleCandidate) -> Option<u8> {
    if c.source_kind != "embedded" || !c.selectable {
        return None;
    }
    match c.detected_lang? {
        DetectedLang::NoEnglish => Some(0),
        DetectedLang::Bilingual => Some(1),
        _ => None,
    }
}

fn lang_rank(detected: DetectedLang, order: &[String]) -> u8 {
    let key = match detected {
        DetectedLang::EnglishOnly => "en",
        DetectedLang::Bilingual => "bi",
        DetectedLang::NoEnglish => "zh",
        DetectedLang::Unknown => "unknown",
    };
    order
        .iter()
        .position(|k| k == key)
        .map(|i| i as u8)
        .unwrap_or(if key == "unknown" { 4 } else { 3 })
}

fn default_rank(c: &SubtitleCandidate, order: &[String]) -> (u8, u8) {
    let source_rank = match c.source_kind.as_str() {
        "playlang" | "same_dir+playlang" => 0,
        "same_dir" => 1,
        _ => 2,
    };
    let lang_rank = c
        .detected_lang
        .map(|detected| lang_rank(detected, order))
        .unwrap_or(5);
    (lang_rank, source_rank)
}

fn apply_final_selection(
    client: &MpvClient,
    main: &SubtitleCandidate,
    zh_sid: u64,
) {
    if main.source_kind == "embedded" {
        let secondary = if zh_sid != main.sid { zh_sid } else { 0 };
        let _ = select_pair(client, main.sid, secondary);
        return;
    }
    if main.path.is_empty() {
        return;
    }
    let already = client
        .get_property("track-list")
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .any(|t| {
            t.get("selected").and_then(|v| v.as_bool()).unwrap_or(false)
                && track_str(t, "external-filename") == main.path
        });
    if !already {
        let _ = client.command(vec![
            json!("sub-add"),
            json!(main.path.clone()),
            json!("select"),
        ]);
    }
    let _ = client.set_property(
        "secondary-sid",
        if zh_sid > 0 {
            json!(zh_sid)
        } else {
            json!("no")
        },
    );
    let _ = client.set_property("secondary-sub-visibility", json!(false));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        source_kind: &str,
        detected_lang: Option<DetectedLang>,
    ) -> SubtitleCandidate {
        SubtitleCandidate {
            index: 0,
            source_kind: source_kind.to_string(),
            label: String::new(),
            path: String::new(),
            sid: 1,
            declared_lang: None,
            detected_lang,
            zh_sid: 0,
            cue_count: 0,
            truncated: false,
            selectable: true,
            preview: Vec::new(),
            default: false,
        }
    }

    #[test]
    fn content_detection_returns_normalized_kinds() {
        assert_eq!(
            classify_lines(&["hello".to_string()]),
            DetectedLang::EnglishOnly
        );
        assert_eq!(
            classify_lines(&["hello\n你好".to_string()]),
            DetectedLang::Bilingual
        );
        assert_eq!(
            classify_lines(&["你好".to_string()]),
            DetectedLang::NoEnglish
        );
        assert_eq!(
            classify_lines(&["123".to_string()]),
            DetectedLang::Unknown
        );
    }

    #[test]
    fn chinese_pairing_uses_detected_language_only() {
        assert_eq!(
            candidate_zh_score(&candidate(
                "embedded",
                Some(DetectedLang::NoEnglish)
            )),
            Some(0)
        );
        assert_eq!(
            candidate_zh_score(&candidate(
                "embedded",
                Some(DetectedLang::Bilingual)
            )),
            Some(1)
        );
        assert_eq!(
            candidate_zh_score(&candidate(
                "embedded",
                Some(DetectedLang::EnglishOnly)
            )),
            None
        );
        assert_eq!(candidate_zh_score(&candidate("embedded", None)), None);
    }

    #[test]
    fn default_ranking_ignores_metadata_and_requires_detection() {
        let order = ["en".to_string(), "bi".to_string(), "zh".to_string()];
        let english_only =
            candidate("embedded", Some(DetectedLang::EnglishOnly));
        let undetected = candidate("embedded", None);
        assert_eq!(default_rank(&english_only, &order), (0, 2));
        assert_eq!(default_rank(&undetected, &order), (5, 2));
    }
}
