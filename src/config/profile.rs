use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Dynamic device capability & DP schema profile — auto-synchronized from official BYOK Cloud (`specifications`),
/// local LAN (`DP_QUERY`), or Bluetooth LE (`CMD_DEVICE_STATUS 0x0003`), so the UI and commands adapt automatically
/// to any Tuya-compatible smart bulb model (RGBCW v2, RGBCW v1, CCT white, or single-white bulbs).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceProfile {
    pub schema_source: String,    // "default", "qr", "dev", "cloud", "lan", "ble"
    pub last_sync_source: String, // "none", "qr", "dev", "cloud", "lan", "ble"
    pub category: String,         // e.g. "dj" (light), "dd" (strip), "xdd" (ceiling)
    pub product_key: String,
    #[serde(default)]
    pub product_name: String,     // Commercial product name from Cloud (e.g. "Smart LED Bulb RGBCW 9W")
    #[serde(default)]
    pub model: String,            // Manufacturer model code or offline hardware hint
    #[serde(default)]
    pub detected_name: String,    // Last device name reported by Cloud / Tuya Dev

    // Dynamic local/BLE DP IDs (auto-detected v2: 20..26,34 or v1: 1..7 or custom from Cloud schema)
    pub dp_power: String,
    pub dp_work_mode: String,
    pub dp_bright: String,
    pub dp_temp: String,
    pub dp_colour: String,
    pub dp_scene: String,
    pub dp_countdown: String,
    pub dp_dnd: String,

    // Dynamic Cloud status/command codes
    pub code_power: String,
    pub code_work_mode: String,
    pub code_bright: String,
    pub code_temp: String,
    pub code_colour: String,
    pub code_scene: String,
    pub code_countdown: String,
    pub code_dnd: String,

    // Dynamic hardware capabilities (auto-enables/disables UI controls for RGBCW vs CCT vs White-only bulbs)
    pub has_white_bright: bool,
    pub has_white_temp: bool,
    pub has_colour: bool,
    pub has_scene: bool,
    pub has_countdown: bool,
    pub has_dnd: bool,
    pub work_modes: Vec<String>,

    // Dynamic numeric ranges
    pub bright_min: u32,
    pub bright_max: u32,
    pub temp_min: u32,
    pub temp_max: u32,
    pub colour_s_max: u32,
    pub colour_v_min: u32,
    pub colour_v_max: u32,
    pub scene_min: u8,
    pub scene_max: u8,
    pub countdown_max: u32,

    // Summary of all discovered DPs
    pub known_dps: Vec<String>,
}

impl Default for DeviceProfile {
    fn default() -> Self {
        Self {
            schema_source: "default".to_string(),
            last_sync_source: "none".to_string(),
            category: "dj".to_string(),
            product_key: String::new(),
            product_name: String::new(),
            model: String::new(),
            detected_name: String::new(),
            dp_power: "20".to_string(),
            dp_work_mode: "21".to_string(),
            dp_bright: "22".to_string(),
            dp_temp: "23".to_string(),
            dp_colour: "24".to_string(),
            dp_scene: "25".to_string(),
            dp_countdown: "26".to_string(),
            dp_dnd: "34".to_string(),
            code_power: "switch_led".to_string(),
            code_work_mode: "work_mode".to_string(),
            code_bright: "bright_value_v2".to_string(),
            code_temp: "temp_value_v2".to_string(),
            code_colour: "colour_data_v2".to_string(),
            code_scene: "scene_data_v2".to_string(),
            code_countdown: "countdown_1".to_string(),
            code_dnd: "do_not_disturb".to_string(),
            has_white_bright: true,
            has_white_temp: true,
            has_colour: true,
            has_scene: true,
            has_countdown: true,
            has_dnd: true,
            work_modes: vec![
                "white".to_string(),
                "colour".to_string(),
                "scene".to_string(),
                "music".to_string(),
            ],
            bright_min: 10,
            bright_max: 1000,
            temp_min: 0,
            temp_max: 1000,
            colour_s_max: 1000,
            colour_v_min: 10,
            colour_v_max: 1000,
            scene_min: 1,
            scene_max: 8,
            countdown_max: 86400,
            known_dps: Vec::new(),
        }
    }
}

impl DeviceProfile {
    pub fn is_v1(&self) -> bool {
        self.dp_power == "1" || self.bright_max <= 255
    }

    /// True if structural specifications were synced from an official Cloud source (`Cloud QR`, `Tuya Dev`, or legacy `cloud`)
    /// and must remain locked against accidental overwrite by offline LAN/BLE inference.
    pub fn is_cloud_locked(&self) -> bool {
        matches!(self.schema_source.as_str(), "qr" | "dev" | "cloud")
    }

    /// Best human-readable model/product label detected from Cloud (`product_name` / `model`)
    /// or offline LAN/BLE fallback (`product_key` + capability class).
    pub fn model_display(&self) -> String {
        let pn = self.product_name.trim();
        let md = self.model.trim();
        if !pn.is_empty() && !md.is_empty() {
            if pn.to_ascii_lowercase().contains(&md.to_ascii_lowercase()) {
                pn.to_string()
            } else if md.to_ascii_lowercase().contains(&pn.to_ascii_lowercase()) {
                md.to_string()
            } else {
                format!("{pn} ({md})")
            }
        } else if !pn.is_empty() {
            pn.to_string()
        } else if !md.is_empty() {
            let pk = self.product_key.trim();
            if !pk.is_empty() && !md.contains(pk) {
                format!("{md} (PID: {pk})")
            } else {
                md.to_string()
            }
        } else if !self.product_key.trim().is_empty() {
            let kind = match self.category.as_str() {
                "dd" => "LED Strip",
                "xdd" => "Ceiling Light",
                "fwd" => "Ambient Light",
                "dc" => "String Light",
                _ => {
                    if self.has_colour && self.has_white_temp {
                        "RGBCW Bulb"
                    } else if self.has_colour {
                        "RGB Bulb"
                    } else if self.has_white_temp {
                        "CCT Bulb"
                    } else {
                        "Smart Bulb"
                    }
                }
            };
            format!("{kind} (PID: {})", self.product_key.trim())
        } else {
            String::new()
        }
    }

    /// Compact model label capped to `max_chars` so fixed-width Win32 header slots never clip/overflow.
    pub fn model_display_short(&self, max_chars: usize) -> String {
        let full = self.model_display();
        if full.chars().count() <= max_chars || max_chars < 4 {
            return full;
        }
        let mut s: String = full.chars().take(max_chars - 3).collect();
        s = s.trim_end().to_string();
        s.push_str("...");
        s
    }

    /// Extract commercial name, model, product_id, and category from a Cloud device detail JSON
    /// (works for both Tuya Developer OpenAPI `/v2.0/cloud/thing/{id}` and Cloud QR `/devices/detail`).
    pub fn apply_cloud_identity(&mut self, detail: &Value) {
        if let Some(cat) = detail.get("category").and_then(|v| v.as_str()).map(str::trim) {
            if !cat.is_empty() {
                self.category = cat.to_string();
            }
        }
        if let Some(pk) = detail
            .get("product_id")
            .or_else(|| detail.get("productId"))
            .or_else(|| detail.get("productKey"))
            .and_then(|v| v.as_str())
            .map(str::trim)
        {
            if !pk.is_empty() {
                self.product_key = pk.to_string();
            }
        }
        if let Some(pn) = detail
            .get("product_name")
            .or_else(|| detail.get("productName"))
            .and_then(|v| v.as_str())
            .map(str::trim)
        {
            if !pn.is_empty() {
                self.product_name = pn.to_string();
            }
        }
        if let Some(md) = detail
            .get("model")
            .or_else(|| detail.get("modelName"))
            .or_else(|| detail.get("product_model"))
            .and_then(|v| v.as_str())
            .map(str::trim)
        {
            if !md.is_empty() {
                self.model = md.to_string();
            }
        }
        let custom_name = detail
            .get("custom_name")
            .or_else(|| detail.get("customName"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let raw_name = detail
            .get("name")
            .or_else(|| detail.get("device_name"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let best_name = if !custom_name.is_empty() {
            custom_name
        } else {
            raw_name
        };
        if !best_name.is_empty() {
            self.detected_name = best_name.to_string();
        }
    }

    /// Record offline LAN/BLE identity hints (`productKey`, protocol/MCU model hint) WITHOUT
    /// overwriting an official Cloud `product_name` or manufacturer `model`.
    pub fn apply_local_identity(&mut self, product_key: &str, model_hint: &str) {
        let pk = product_key.trim();
        if !pk.is_empty() && (self.product_key.trim().is_empty() || !self.is_cloud_locked()) {
            self.product_key = pk.to_string();
        }
        let hint = model_hint.trim();
        if !hint.is_empty() && self.product_name.trim().is_empty() && self.model.trim().is_empty() {
            self.model = hint.to_string();
        }
    }

    pub fn summary(&self) -> String {
        let mut caps = Vec::new();
        if self.has_white_bright { caps.push("Bright"); }
        if self.has_white_temp { caps.push("CCT"); }
        if self.has_colour { caps.push("RGB"); }
        if self.has_scene { caps.push("Scenes"); }
        if self.has_countdown { caps.push("Timer"); }
        if self.has_dnd { caps.push("DND"); }
        let ver = if self.is_v1() { "v1" } else { "v2" };
        let src = if self.schema_source == "default" {
            self.last_sync_source.as_str()
        } else {
            self.schema_source.as_str()
        };
        let src_label = match src {
            "qr" => "CLOUD QR".to_string(),
            "dev" => "TUYA DEV".to_string(),
            other => other.to_ascii_uppercase(),
        };
        format!(
            "Profile {} ({}) | Bright:{}..{} Temp:{}..{} | [{}]",
            ver,
            src_label,
            self.bright_min,
            self.bright_max,
            self.temp_min,
            self.temp_max,
            caps.join("+")
        )
    }

    /// Update dynamic profile from official Cloud `specifications` (preserving `"cloud"` as generic default source).
    pub fn update_from_cloud_schema(&mut self, spec: &Value, detail: &Value) {
        self.update_from_cloud_schema_with_source(spec, detail, "cloud");
    }

    /// Update dynamic profile from official Cloud `specifications` tagged with its exact source (`"qr"` or `"dev"`).
    pub fn update_from_cloud_schema_with_source(&mut self, spec: &Value, detail: &Value, source: &str) {
        self.apply_cloud_identity(detail);
        if let Some(cat) = spec
            .get("category")
            .or_else(|| detail.get("category"))
            .and_then(|v| v.as_str())
        {
            if !cat.is_empty() {
                self.category = cat.to_string();
            }
        }

        // Parse functions + status specs to discover exact capabilities, v1/v2 codes & min/max scales
        let mut funcs = Vec::new();
        if let Some(f) = spec.get("functions").and_then(|v| v.as_array()) {
            funcs.extend(f.iter());
        }
        if let Some(st) = spec.get("status").and_then(|v| v.as_array()) {
            funcs.extend(st.iter());
        }
        if !funcs.is_empty() {
            let mut has_br = false;
            let mut has_tp = false;
            let mut has_col = false;
            let mut has_scn = false;
            let mut has_cd = false;
            let mut has_dnd = false;
            let mut saw_v2 = false;
            let mut saw_v1 = false;
            let mut saw_br_max = false;
            let mut saw_tp_max = false;
            let mut saw_col_s_max = false;
            let mut saw_col_v_max = false;
            let mut klist: Vec<String> = Vec::new();

            for item in funcs {
                let Some(code) = item.get("code").and_then(|v| v.as_str()) else { continue };
                if !klist.iter().any(|c| c == code) {
                    klist.push(code.to_string());
                }
                let vals_json: Value = match item.get("values") {
                    Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
                    Some(v @ Value::Object(_)) => v.clone(),
                    _ => Value::Null,
                };
                match code {
                    "switch_led" | "switch" | "switch_1" => {
                        self.code_power = code.to_string();
                    }
                    "work_mode" => {
                        self.code_work_mode = code.to_string();
                        if let Some(rng) = vals_json.get("range").and_then(|v| v.as_array()) {
                            let modes: Vec<String> = rng
                                .iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect();
                            if !modes.is_empty() {
                                self.work_modes = modes;
                            }
                        }
                    }
                    "bright_value_v2" => {
                        has_br = true;
                        saw_v2 = true;
                        self.code_bright = code.to_string();
                        if let Some(mn) = vals_json.get("min").and_then(|v| v.as_u64()) {
                            self.bright_min = (mn.min(u32::MAX as u64) as u32).max(1);
                        }
                        if let Some(mx) = vals_json.get("max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.bright_max = mx.min(u32::MAX as u64) as u32;
                                saw_br_max = true;
                            }
                        }
                    }
                    "bright_value" => {
                        has_br = true;
                        saw_v1 = true;
                        self.code_bright = code.to_string();
                        if let Some(mn) = vals_json.get("min").and_then(|v| v.as_u64()) {
                            self.bright_min = (mn.min(u32::MAX as u64) as u32).max(1);
                        }
                        if let Some(mx) = vals_json.get("max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.bright_max = mx.min(u32::MAX as u64) as u32;
                                saw_br_max = true;
                            }
                        }
                    }
                    "temp_value_v2" => {
                        has_tp = true;
                        saw_v2 = true;
                        self.code_temp = code.to_string();
                        if let Some(mn) = vals_json.get("min").and_then(|v| v.as_u64()) {
                            self.temp_min = mn.min(u32::MAX as u64) as u32;
                        }
                        if let Some(mx) = vals_json.get("max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.temp_max = mx.min(u32::MAX as u64) as u32;
                                saw_tp_max = true;
                            }
                        }
                    }
                    "temp_value" => {
                        has_tp = true;
                        saw_v1 = true;
                        self.code_temp = code.to_string();
                        if let Some(mn) = vals_json.get("min").and_then(|v| v.as_u64()) {
                            self.temp_min = mn.min(u32::MAX as u64) as u32;
                        }
                        if let Some(mx) = vals_json.get("max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.temp_max = mx.min(u32::MAX as u64) as u32;
                                saw_tp_max = true;
                            }
                        }
                    }
                    "colour_data_v2" | "colour_data" => {
                        has_col = true;
                        if code == "colour_data_v2" { saw_v2 = true; } else { saw_v1 = true; }
                        self.code_colour = code.to_string();
                        if let Some(mx) = vals_json.pointer("/s/max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.colour_s_max = mx.min(u32::MAX as u64) as u32;
                                saw_col_s_max = true;
                            }
                        }
                        if let Some(mn) = vals_json.pointer("/v/min").and_then(|v| v.as_u64()) {
                            self.colour_v_min = (mn.min(u32::MAX as u64) as u32).max(10);
                        }
                        if let Some(mx) = vals_json.pointer("/v/max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.colour_v_max = mx.min(u32::MAX as u64) as u32;
                                saw_col_v_max = true;
                            }
                        }
                    }
                    "scene_data_v2" | "scene_data" => {
                        has_scn = true;
                        if code == "scene_data_v2" { saw_v2 = true; } else { saw_v1 = true; }
                        self.code_scene = code.to_string();
                        if let Some(mn) = vals_json.pointer("/scene_num/min").and_then(|v| v.as_u64()) {
                            self.scene_min = u8::try_from(mn).unwrap_or(255).max(1);
                        }
                        if let Some(mx) = vals_json.pointer("/scene_num/max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.scene_max = u8::try_from(mx).unwrap_or(255).max(1);
                            }
                        }
                    }
                    "countdown_1" | "countdown" => {
                        has_cd = true;
                        self.code_countdown = code.to_string();
                        if let Some(mx) = vals_json.get("max").and_then(|v| v.as_u64()) {
                            if mx > 0 {
                                self.countdown_max = mx.min(u32::MAX as u64) as u32;
                            }
                        }
                    }
                    "do_not_disturb" => {
                        has_dnd = true;
                        self.code_dnd = code.to_string();
                    }
                    _ => {}
                }
            }

            if saw_v2 {
                self.dp_power = "20".to_string();
                self.dp_work_mode = "21".to_string();
                self.dp_bright = "22".to_string();
                self.dp_temp = "23".to_string();
                self.dp_colour = "24".to_string();
                self.dp_scene = "25".to_string();
                self.dp_countdown = "26".to_string();
            } else if saw_v1 {
                self.dp_power = "1".to_string();
                self.dp_work_mode = "2".to_string();
                self.dp_bright = "3".to_string();
                self.dp_temp = "4".to_string();
                self.dp_colour = "5".to_string();
                self.dp_scene = "6".to_string();
                self.dp_countdown = "7".to_string();
                if !saw_br_max { self.bright_max = 255; }
                if !saw_tp_max { self.temp_max = 255; }
                if !saw_col_s_max { self.colour_s_max = 255; }
                if !saw_col_v_max { self.colour_v_max = 255; }
            }

            self.has_white_bright = has_br;
            self.has_white_temp = has_tp;
            self.has_colour = has_col;
            self.has_scene = has_scn;
            self.has_countdown = has_cd;
            self.has_dnd = has_dnd;
            if !klist.is_empty() {
                self.known_dps = klist;
            }
            self.schema_source = source.to_string();
            self.last_sync_source = source.to_string();
        }
    }

    /// Infer & adapt dynamic device profile directly from live DPs read over LAN (`DP_QUERY`) or BLE (`CMD_DEVICE_STATUS`).
    /// Works 100% offline with zero Cloud dependency.
    /// When a manufacturer profile was already synced from Cloud (`Cloud QR` / `Tuya Dev` / legacy `cloud`), it is LOCKED and
    /// never overwritten by LAN/BLE (even after clearing Cloud keys) unless the user explicitly calls `force_infer_from_live_dps`.
    pub fn infer_from_live_dps(&mut self, dps: &Map<String, Value>, source: &str) {
        if dps.is_empty() {
            return;
        }
        self.last_sync_source = source.to_string();
        if self.is_cloud_locked() {
            return;
        }

        let looks_v2 = dps.contains_key("20")
            || dps.contains_key("21")
            || dps.contains_key("22")
            || dps.contains_key("24");
        let looks_v1 = !looks_v2
            && (dps.contains_key("1")
                || dps.contains_key("2")
                || dps.contains_key("3")
                || dps.contains_key("5"));

        if looks_v2 {
            self.dp_power = "20".to_string();
            self.dp_work_mode = "21".to_string();
            self.dp_bright = "22".to_string();
            self.dp_temp = "23".to_string();
            self.dp_colour = "24".to_string();
            self.dp_scene = "25".to_string();
            self.dp_countdown = "26".to_string();
            if self.code_bright == "bright_value" { self.code_bright = "bright_value_v2".to_string(); }
            if self.code_temp == "temp_value" { self.code_temp = "temp_value_v2".to_string(); }
            if self.code_colour == "colour_data" { self.code_colour = "colour_data_v2".to_string(); }
            if self.code_scene == "scene_data" { self.code_scene = "scene_data_v2".to_string(); }
            if self.bright_max <= 255 {
                self.bright_min = 10;
                self.bright_max = 1000;
            }
            if self.temp_max <= 255 {
                self.temp_min = 0;
                self.temp_max = 1000;
            }
            if self.colour_v_max <= 255 {
                self.colour_s_max = 1000;
                self.colour_v_min = 10;
                self.colour_v_max = 1000;
            }
        } else if looks_v1 {
            self.dp_power = "1".to_string();
            self.dp_work_mode = "2".to_string();
            self.dp_bright = "3".to_string();
            self.dp_temp = "4".to_string();
            self.dp_colour = "5".to_string();
            self.dp_scene = "6".to_string();
            self.dp_countdown = "7".to_string();
            self.code_bright = "bright_value".to_string();
            self.code_temp = "temp_value".to_string();
            self.code_colour = "colour_data".to_string();
            self.code_scene = "scene_data".to_string();
            self.bright_min = 10;
            self.bright_max = 255;
            self.temp_min = 0;
            self.temp_max = 255;
            self.colour_s_max = 255;
            self.colour_v_min = 10;
            self.colour_v_max = 255;
        }

        if let Some(br) = dps.get(&self.dp_bright).and_then(|v| v.as_u64()) {
            if br > 255 && self.bright_max < 1000 {
                self.bright_max = 1000;
            }
        }
        if let Some(tp) = dps.get(&self.dp_temp).and_then(|v| v.as_u64()) {
            if tp > 255 && self.temp_max < 1000 {
                self.temp_max = 1000;
            }
        }
        // Offline scale detection from colour_data hex length (works 100% without Cloud login!):
        // 12 hex chars (HHHHSSSSVVVV) = v2 (0..1000); 14 hex chars (RRGGBBHHHHSSVV) = v1 (0..255).
        if let Some(hex_col) = dps.get(&self.dp_colour).and_then(|v| v.as_str()) {
            let hlen = hex_col.trim().len();
            if hlen == 12 && self.colour_v_max <= 255 {
                self.colour_s_max = 1000;
                self.colour_v_min = 10;
                self.colour_v_max = 1000;
                if self.bright_max <= 255 {
                    self.bright_max = 1000;
                }
                if self.temp_max <= 255 {
                    self.temp_max = 1000;
                }
            } else if hlen == 14 {
                self.colour_s_max = 255;
                self.colour_v_min = 10;
                self.colour_v_max = 255;
                if self.bright_max > 255 && self.is_v1() {
                    self.bright_max = 255;
                }
            }
        }

        if dps.len() >= 2 {
            let first_local_infer = self.schema_source == "default";
            if first_local_infer {
                self.has_white_bright = dps.contains_key(&self.dp_bright);
                self.has_white_temp = dps.contains_key(&self.dp_temp);
                self.has_colour = dps.contains_key(&self.dp_colour);
                self.has_scene = dps.contains_key(&self.dp_scene);
                self.has_countdown = dps.contains_key(&self.dp_countdown);
                self.has_dnd = dps.contains_key(&self.dp_dnd);
            } else {
                // Monotonic merge on subsequent partial DP reports so a partial push never disables existing UI controls.
                self.has_white_bright |= dps.contains_key(&self.dp_bright);
                self.has_white_temp |= dps.contains_key(&self.dp_temp);
                self.has_colour |= dps.contains_key(&self.dp_colour);
                self.has_scene |= dps.contains_key(&self.dp_scene);
                self.has_countdown |= dps.contains_key(&self.dp_countdown);
                self.has_dnd |= dps.contains_key(&self.dp_dnd);
            }
            self.schema_source = source.to_string();

            let mut modes = Vec::new();
            if self.has_white_bright || self.has_white_temp { modes.push("white".to_string()); }
            if self.has_colour { modes.push("colour".to_string()); }
            if self.has_scene { modes.push("scene".to_string()); }
            if !modes.is_empty() {
                self.work_modes = modes;
            }

            let mut merged_keys: Vec<String> = if first_local_infer {
                Vec::new()
            } else {
                self.known_dps.clone()
            };
            for k in dps.keys() {
                let tag = format!("DP {k}");
                if !merged_keys.contains(&tag) {
                    merged_keys.push(tag);
                }
            }
            merged_keys.sort_by_key(|s| {
                s.strip_prefix("DP ")
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(9999)
            });
            self.known_dps = merged_keys;
        }
    }

    /// Explicitly unlock and re-detect `DeviceProfile` from live LAN/BLE DPs (user-requested action).
    pub fn force_infer_from_live_dps(&mut self, dps: &Map<String, Value>, source: &str) {
        if dps.is_empty() {
            return;
        }
        self.schema_source = "default".to_string();
        self.infer_from_live_dps(dps, source);
    }
}
