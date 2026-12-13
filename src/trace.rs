//! Always-on RAM-Only Causal Flight Recorder (`src/trace.rs` — 0 disk writes, auto-redacted).
//!
//! Records structured causal spans (`trace_id` -> `span_id`, monotonic microsecond timestamps)
//! across architectural stages (`ui.geometry`, `core.state`, `wire.codec`, `os.boundary`,
//! `hw.ack`, `ui.commit`, `ai.bridge`, `sim.bulb`) into a bounded in-RAM ring buffer (`256` spans
//! by default ~32 KB, expandable to `2048` with `--trace`) and exports NDJSON or bug-report tails.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Default bounded ring-buffer capacity (~32 KB in RAM, 0 bytes written to disk).
pub const DEFAULT_RING_CAPACITY: usize = 256;
/// Extended ring-buffer capacity when `--trace` is explicitly requested.
pub const EXTENDED_RING_CAPACITY: usize = 2048;

static TRACE_ENABLED: AtomicBool = AtomicBool::new(true);
static RING_CAP: AtomicUsize = AtomicUsize::new(DEFAULT_RING_CAPACITY);
static SEQ_GEN: AtomicU64 = AtomicU64::new(1);
static TRACE_ID_GEN: AtomicU64 = AtomicU64::new(1);
static SPAN_ID_GEN: AtomicU64 = AtomicU64::new(1);
static EPOCH: OnceLock<Instant> = OnceLock::new();
static RING: OnceLock<Mutex<VecDeque<TraceEvent>>> = OnceLock::new();

#[derive(Clone, Debug, Serialize)]
pub struct TraceEvent {
    pub seq: u64,
    pub trace_id: u64,
    pub span_id: u64,
    pub parent_span: u64,
    pub ts_us: u64,
    pub dur_us: u64,
    pub stage: &'static str,
    pub op: String,
    pub ok: bool,
    pub detail: String,
}

fn ring() -> &'static Mutex<VecDeque<TraceEvent>> {
    RING.get_or_init(|| Mutex::new(VecDeque::with_capacity(256)))
}

fn now_us() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Enables or disables the in-RAM Causal Flight Recorder.
pub fn enable_tracing(enabled: bool) {
    if enabled {
        let _ = EPOCH.get_or_init(Instant::now);
    }
    TRACE_ENABLED.store(enabled, Ordering::Release);
}

/// Enables extended-capacity tracing (`2048` spans) when `--trace` is passed on startup.
pub fn enable_extended_tracing() {
    RING_CAP.store(EXTENDED_RING_CAPACITY, Ordering::Release);
    enable_tracing(true);
}

#[inline]
fn current_ring_capacity() -> usize {
    RING_CAP
        .load(Ordering::Relaxed)
        .clamp(DEFAULT_RING_CAPACITY, EXTENDED_RING_CAPACITY)
}

/// Fast-path inline check (~0.5ns relaxed atomic load; zero allocation when disabled).
#[inline]
pub fn is_tracing_enabled() -> bool {
    TRACE_ENABLED.load(Ordering::Relaxed)
}

/// Allocates a new monotonically increasing causal `trace_id`.
pub fn next_trace_id() -> u64 {
    TRACE_ID_GEN.fetch_add(1, Ordering::Relaxed)
}

/// Allocates a new monotonically increasing `span_id`.
pub fn next_span_id() -> u64 {
    SPAN_ID_GEN.fetch_add(1, Ordering::Relaxed)
}

/// Scrubs common secret `key=value` tokens and CWE-117 control chars WITHOUT truncating length.
pub fn redact_secret_kv(raw: &str) -> String {
    let mut out = crate::diagnostics::sanitize_log_message(raw);
    for marker in [
        "local_key=",
        "key=",
        "secret=",
        "password=",
        "passphrase=",
        "token=",
        "access_secret=",
        "refresh_token=",
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = out[search_from..].to_ascii_lowercase().find(marker) {
            let start = search_from + rel + marker.len();
            let end = out[start..]
                .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | '"' | '\'' | '}' | ')'))
                .map(|i| start + i)
                .unwrap_or(out.len());
            if end > start {
                out.replace_range(start..end, "***");
                search_from = start + 3;
            } else {
                search_from = start;
            }
        }
    }
    out
}

/// Automatically scrubs common secret key=value tokens and CWE-117 control chars before storing trace details in RAM.
pub fn redact_trace_detail(raw: &str) -> String {
    let out = redact_secret_kv(raw);
    if out.chars().count() > 240 {
        let cut: String = out.chars().take(237).collect();
        format!("{cut}...")
    } else {
        out
    }
}

/// Records one span if tracing is active; no-op with zero heap allocation when disabled.
pub fn record_span(
    trace_id: u64,
    parent_span: u64,
    stage: &'static str,
    op: impl Into<String>,
    dur_us: u64,
    ok: bool,
    detail: impl AsRef<str>,
) -> u64 {
    if !is_tracing_enabled() {
        return 0;
    }
    let span_id = next_span_id();
    let ev = TraceEvent {
        seq: SEQ_GEN.fetch_add(1, Ordering::Relaxed),
        trace_id: if trace_id == 0 { next_trace_id() } else { trace_id },
        span_id,
        parent_span,
        ts_us: now_us(),
        dur_us,
        stage,
        op: op.into(),
        ok,
        detail: redact_trace_detail(detail.as_ref()),
    };
    let cap = current_ring_capacity();
    if let Ok(mut q) = ring().lock() {
        while q.len() >= cap {
            q.pop_front();
        }
        q.push_back(ev);
    }
    span_id
}

/// RAII span timer: zero-cost no-op when tracing is off.
pub struct TraceGuard {
    active: bool,
    trace_id: u64,
    span_id: u64,
    parent_span: u64,
    stage: &'static str,
    op: String,
    started: Option<Instant>,
    finished: bool,
}

impl TraceGuard {
    pub fn start(trace_id: u64, parent_span: u64, stage: &'static str, op: impl Into<String>) -> Self {
        if !is_tracing_enabled() {
            return Self {
                active: false,
                trace_id: 0,
                span_id: 0,
                parent_span: 0,
                stage,
                op: String::new(),
                started: None,
                finished: true,
            };
        }
        Self {
            active: true,
            trace_id: if trace_id == 0 { next_trace_id() } else { trace_id },
            span_id: next_span_id(),
            parent_span,
            stage,
            op: op.into(),
            started: Some(Instant::now()),
            finished: false,
        }
    }

    pub fn trace_id(&self) -> u64 {
        self.trace_id
    }

    pub fn span_id(&self) -> u64 {
        self.span_id
    }

    pub fn finish(mut self, ok: bool, detail: impl AsRef<str>) {
        if self.active && !self.finished {
            self.finished = true;
            let dur_us = self
                .started
                .map(|t| t.elapsed().as_micros() as u64)
                .unwrap_or(0);
            let ev = TraceEvent {
                seq: SEQ_GEN.fetch_add(1, Ordering::Relaxed),
                trace_id: self.trace_id,
                span_id: self.span_id,
                parent_span: self.parent_span,
                ts_us: now_us(),
                dur_us,
                stage: self.stage,
                op: std::mem::take(&mut self.op),
                ok,
                detail: redact_trace_detail(detail.as_ref()),
            };
            let cap = current_ring_capacity();
            if let Ok(mut q) = ring().lock() {
                while q.len() >= cap {
                    q.pop_front();
                }
                q.push_back(ev);
            }
        }
    }
}

impl Drop for TraceGuard {
    fn drop(&mut self) {
        if self.active && !self.finished {
            self.finished = true;
            let dur_us = self
                .started
                .map(|t| t.elapsed().as_micros() as u64)
                .unwrap_or(0);
            let ev = TraceEvent {
                seq: SEQ_GEN.fetch_add(1, Ordering::Relaxed),
                trace_id: self.trace_id,
                span_id: self.span_id,
                parent_span: self.parent_span,
                ts_us: now_us(),
                dur_us,
                stage: self.stage,
                op: std::mem::take(&mut self.op),
                ok: true,
                detail: String::new(),
            };
            let cap = current_ring_capacity();
            if let Ok(mut q) = ring().lock() {
                while q.len() >= cap {
                    q.pop_front();
                }
                q.push_back(ev);
            }
        }
    }
}

/// Snapshots recorded trace events after `since_seq` (up to `limit`) and formats them as NDJSON.
pub fn snapshot_events(since_seq: u64, limit: usize) -> (Vec<TraceEvent>, String) {
    let cap = limit.clamp(1, EXTENDED_RING_CAPACITY);
    let events: Vec<TraceEvent> = ring()
        .lock()
        .map(|q| {
            let matching: Vec<TraceEvent> = q.iter().filter(|e| e.seq > since_seq).cloned().collect();
            if matching.len() > cap {
                matching[matching.len() - cap..].to_vec()
            } else {
                matching
            }
        })
        .unwrap_or_default();
    let mut ndjson = String::new();
    for ev in &events {
        if let Ok(line) = serde_json::to_string(ev) {
            ndjson.push_str(&line);
            ndjson.push('\n');
        }
    }
    (events, ndjson)
}

/// Clears all buffered flight-recorder events.
pub fn clear_trace() {
    if let Ok(mut q) = ring().lock() {
        q.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trace_redaction_and_ring_capture() {
        assert_eq!(
            redact_trace_detail("connect local_key=0123456789abcdef token=abc123 ok=true"),
            "connect local_key=*** token=*** ok=true"
        );
        assert_eq!(
            redact_trace_detail("auth password=MySecret!123, secret=xyz"),
            "auth password=***, secret=***"
        );

        clear_trace();
        enable_tracing(true);
        let tid = next_trace_id();
        let g = TraceGuard::start(tid, 0, "wire.codec", "v35_set_dps");
        let sp = g.span_id();
        g.finish(true, "local_key=secret1234567890 dps={20:true}");
        record_span(tid, sp, "hw.ack", "ack_ok", 420, true, "ret=0");

        let (events, ndjson) = snapshot_events(0, 50);
        assert!(events.len() >= 2);
        assert!(!ndjson.contains("secret1234567890"));
        assert!(ndjson.contains("\"stage\":\"wire.codec\""));
        assert!(ndjson.contains("\"stage\":\"hw.ack\""));
        assert!(is_tracing_enabled());
        clear_trace();
    }
}
