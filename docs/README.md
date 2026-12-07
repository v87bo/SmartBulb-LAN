# SmartBulb-LAN Documentation

Lean, single-source technical documentation for contributors, security auditors, and AI/MCP integrators.

| Document | Purpose |
| :--- | :--- |
| **[ARCHITECTURE.md](ARCHITECTURE.md)** | Master technical architecture: module map, Tuya LAN/BLE/Cloud protocols, `EnvelopeV1` hybrid vault, `src/platform/` cross-OS boundary, Zero-File 2FA AI/MCP consent model, `--demo` virtual v3.5 lab, and `--ui-audit` v3 invariants. |
| **[screenshots/](screenshots/)** | Curated Dark & Light UI screenshots captured directly from offline demo data (zero private IPs, keys, or secrets). |
| **[rfcs/tuya-cloud-pulse-sse.md](rfcs/tuya-cloud-pulse-sse.md)** | Open RFC proposal: replacing legacy MQTT 3.1.1 (`:8883`) & heavy Pulsar SDKs with multiplexed port-443 HTTP/2 SSE + `Last-Event-ID`. |
| **[rfcs/tuya-omnipulse-v2.md](rfcs/tuya-omnipulse-v2.md)** | Open RFC proposal: Tuya OmniPulse v2 (OSCORE + EDHOC + CBOR, Group-Atomic HLC-LWW δ-CRDT, Home-Anchor Merkle coalescing, and progressive HTTP/3→HTTP/2 transport). |

For end-user setup, downloads, and CLI commands, see the root **[README.md](../README.md)** (English) or **[README.pt-BR.md](../README.pt-BR.md)** (Português).
