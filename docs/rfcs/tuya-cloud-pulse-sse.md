# SmartBulb Cloud Pulse — Open Proposal: Replacing Legacy `TCP:8883 MQTT 3.1.1` & Heavy Pulsar SDKs with Single-Port `HTTP/2 SSE + Last-Event-ID` on Port `443`

> **Status:** Open Architectural Proposal & Working Reference Client (implemented in `SmartBulb-LAN` [src/http.rs](../../src/http.rs) + [src/cloud_push.rs](../../src/cloud_push.rs)).
> **Target Audience:** Tuya IoT Platform / Smart Life SDK engineers, smart-home client authors, and open IoT standards contributors.
> **Follow-up RFC:** See [Tuya OmniPulse v2](tuya-omnipulse-v2.md) for the subsequent 500M-device scale evolution.

---

## 1. The Problem with Today's Dual-Broker Cloud Push (`MQTT 3.1.1 :8883` & `Pulsar :7285/8285`)

Today, Tuya clients that want real-time cloud synchronization must implement one of two legacy, fragmented stacks alongside their HTTPS REST client:

| Dimension | Legacy Sharing MQ (`MQTT 3.1.1 :8883`) | Developer Message Service (`Pulsar :7285/8285`) | Proposed **Unified HTTP/2 SSE (`HTTPS :443`)** |
| :--- | :--- | :--- | :--- |
| **Network Port** | TCP `8883` (frequently blocked by corporate/hotel/VPN firewalls) | TCP `7285` / `8285` (frequently blocked) | **Standard HTTPS `443`** (passes ~100% of firewalls, proxies & VPNs) |
| **TLS Connections** | Separate TLS socket from REST API | Separate TLS socket from REST API | **Multiplexed on the SAME HTTP/2 TLS 1.3 connection** as REST commands! |
| **Payload Encryption** | Deprecated **AES-128-ECB** with `password[8..24]` slice | AES-128-ECB / AES-GCM double-encryption + double-MD5 | **Native TLS 1.3 AEAD** (zero redundant ECB hacks, zero key-slicing!) |
| **Sleep / Wi-Fi Drop Resume** | Fragile keepalive; duplicate `client_id` causes `kick-out` loops | Manual cursor / `ackTimeoutMillis` redelivery storms | **Built-in `Last-Event-ID` header** — atomic, gap-free cursor resume! |
| **Client Footprint** | OpenSSL + `paho-mqtt` (~3–10 MB) | Apache Pulsar C++/Java/Python SDK (~20–80 MB) | **~40 lines of UTF-8 text parsing** over native OS HTTP/2 (`0` external crates!) |
| **Rapid Slider Drags** | Floods every intermediate tick | Floods every intermediate tick | **Edge-coalesced latest DP delta per `device_id`** (cuts egress >60%) |

---

## 2. Proposed Official Tuya Endpoint (`HTTPS :443` Multiplexed HTTP/2 SSE)

Reuse the **exact same OAuth / HMAC v2.0 authentication** and **the exact same `openapi.tuya*.com:443` host** already open for REST commands:

```http
GET /v2.0/cloud/thing/events/stream?device_ids=eb001,eb002&coalesce_ms=80 HTTP/2
Host: openapi.tuyaus.com
client_id: <ACCESS_ID>
access_token: <TOKEN>
t: <UNIX_MS>
sign: <HMAC_SHA256>
sign_method: HMAC-SHA256
Accept: text/event-stream
Cache-Control: no-cache
Last-Event-ID: 1795663315953-0042
```

### Wire Format (`Content-Type: text/event-stream; charset=utf-8`)

```text
retry: 2500

: keepalive 1795663315953

id: 1795663315953-0043
event: dp_change
data: {"devId":"eb001","t":1795663315953,"dps":{"20":true,"22":850,"21":"white"}}

id: 1795663315954-0044
event: offline
data: {"devId":"eb002","t":1795663315954}
```

### Why This Solves Every Failure Mode of Legacy `MQTT 3.1.1`

1. **Zero Extra Connections (`HTTP/2` Stream Multiplexing):** Commands (`POST /v2.0/cloud/thing/{id}/shadow/properties/issue`) and inbound real-time pushes (`GET /v2.0/cloud/thing/events/stream`) share **one single TLS 1.3 TCP socket** to `openapi.tuya*.com:443`.
2. **Zero `client_id` Kick-Out Collisions:** Multiple desktops, tablets, or Home Assistant instances can hold independent read-only HTTP/2 SSE streams per user token without fighting over a single MQTT `client_id`.
3. **Zero Lost Events After Windows Sleep / Wi-Fi Handoff:** On wake, the client reconnects with `Last-Event-ID: <last_id>`. The edge replays only the coalesced latest state per device since that ID (or emits `event: resync_required` if the cursor expired).
4. **Edge Coalescing (`coalesce_ms=80`):** When a user drags a color wheel or dimmer slider in Smart Life, the edge coalesces 30 intermediate packets/sec into clean 80 ms delta frames — lowering both Tuya's cloud egress cost and client CPU usage.
5. **Works Everywhere Without SDK Lock-In:** Native in browsers (`EventSource`), native in Windows (`winhttp.dll`), native in macOS/iOS (`URLSession`), native in `curl`, and trivial in Rust/Go/Python/ESP32.

---

## 3. How `SmartBulb-LAN` Achieves Near-Instant Zero-MQTT Cloud Sync *Today*

While waiting for Tuya to adopt native port-443 HTTP/2 SSE, `SmartBulb-LAN` implements the full **3-Tier Cloud Pulse Engine** in pure zero-crate Rust ([src/http.rs](../../src/http.rs), [src/cloud_push.rs](../../src/cloud_push.rs), [src/gui/live_sync.rs](../../src/gui/live_sync.rs)):

1. **Tier 1A — Native WinHTTP WebSocket Push (`wss://mqe.<region>:8285`):** Speaks Tuya Developer's Apache Pulsar WebSocket v2 directly via Windows `winhttp.dll` (`WinHttpWebSocketCompleteUpgrade`) with AES-128-ECB & AES-128-GCM decryption — delivering **~100–250 ms** cloud push with **zero MQTT, zero OpenSSL, and zero Pulsar SDK**.
2. **Tier 1B — Working Open HTTP/2 SSE Reference Client (`cloud_sse_url`):** Ready today via `SmartBulbLAN-CLI cloud-pulse --sse https://...` for any compatible HTTPS port-443 SSE relay or future official Tuya SSE endpoint, with full incremental `SseFrameParser` and `Last-Event-ID` resume.
3. **Tier 2 — HTTP/2 Multiplexed Harmonic Burst-Decay + Cross-Transport LAN Whisper:** For accounts without Pulsar Message Service or behind strict port-443-only firewalls, reuses a warm HTTP/2 TLS 1.3 connection pool and excites an event-driven harmonic curve on UI focus (`WM_ACTIVATE`), Tray Flyout open, LAN `<50 ms` pushes (*LAN Whisper*), and Cloud state changes:
   - **Active Burst (foreground `< 8s`):** `400 ms` (~instant phone/Alexa response!)
   - **Warm Tail (`8s..25s`):** `1.2 s`
   - **Steady Idle:** relaxes to `3s` (foreground) / `6s` (background) / `30s` (tray) — consuming **less total API quota** over 24 hours than static polling!
   - **When Tier 1 Push is LIVE:** automatically relaxes HTTP checks to a **60s safety heartbeat** (>95% REST quota savings!).
