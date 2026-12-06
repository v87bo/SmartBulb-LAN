use super::DeviceProfile;
use serde_json::{Map, Value};

/// Extract 0-based scene preset index (0..7) from either LAN/BLE hex ("0546...") or Cloud JSON ({"scene_num":6,...})
pub fn parse_scene_index(val: &Value) -> Option<usize> {
    if let Some(obj) = val.as_object() {
        let n = obj.get("scene_num").and_then(|v| v.as_u64())?;
        return Some((n.saturating_sub(1) as usize).min(SCENE_PRESETS.len() - 1));
    }
    let s = val.as_str()?.trim();
    if s.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(s) {
            if let Some(n) = v.get("scene_num").and_then(|x| x.as_u64()) {
                return Some((n.saturating_sub(1) as usize).min(SCENE_PRESETS.len() - 1));
            }
        }
    }
    if s.len() >= 2 && s.is_char_boundary(2) && s[0..2].chars().all(|c| c.is_ascii_hexdigit()) {
        if let Ok(n) = u8::from_str_radix(&s[0..2], 16) {
            return Some((n as usize).min(SCENE_PRESETS.len() - 1));
        }
    }
    None
}

/// Extract active brightness `(raw_val, is_rgb_unit)` from unit 0 of a scene (Cloud JSON or LAN/BLE hex DP 25)
pub fn parse_scene_brightness_raw(val: &Value) -> Option<(u32, bool)> {
    let parse_obj = |obj: &Map<String, Value>| -> Option<(u32, bool)> {
        let u0 = obj.get("scene_units")?.as_array()?.first()?.as_object()?;
        let v = u0.get("v").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let br = u0.get("bright").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        if v > 0 {
            Some((v, true))
        } else if br > 0 {
            Some((br, false))
        } else {
            None
        }
    };
    if let Some(obj) = val.as_object() {
        return parse_obj(obj);
    }
    let s = val.as_str()?.trim();
    if s.starts_with('{') {
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(s) {
            return parse_obj(&obj);
        }
    }
    if s.is_ascii() && s.len() >= 28 && (s.len() - 2).is_multiple_of(26) {
        let u = &s[2..28];
        let v = u16::from_str_radix(&u[14..18], 16).ok()? as u32;
        let br = u16::from_str_radix(&u[18..22], 16).ok()? as u32;
        if v > 0 {
            return Some((v, true));
        } else if br > 0 {
            return Some((br, false));
        }
    }
    None
}

/// Scale brightness (1..100%) across every unit of a Tuya scene_data_v2 hex string without changing colors or mode
pub fn scale_scene_hex_brightness(hex: &str, brightness_pct: u32, prof: &DeviceProfile) -> String {
    if !hex.is_ascii() || hex.len() < 28 || !(hex.len() - 2).is_multiple_of(26) {
        return hex.to_string();
    }
    let v_target = pct_to_raw(brightness_pct, 1, 100, prof.colour_v_min, prof.colour_v_max) as u16;
    let br_target = pct_to_raw(brightness_pct, 1, 100, prof.bright_min, prof.bright_max) as u16;

    let mut out = String::with_capacity(hex.len());
    out.push_str(&hex[0..2]);
    let mut pos = 2;
    while pos + 26 <= hex.len() {
        let u = &hex[pos..pos + 26];
        let v_orig = u16::from_str_radix(&u[14..18], 16).unwrap_or(0);
        let br_orig = u16::from_str_radix(&u[18..22], 16).unwrap_or(0);
        let v_new = if v_orig > 0 { v_target } else { 0 };
        let br_new = if br_orig > 0 { br_target } else { 0 };
        out.push_str(&u[0..14]);
        out.push_str(&format!("{v_new:04x}{br_new:04x}"));
        out.push_str(&u[22..26]);
        pos += 26;
    }
    out
}

fn raw_to_pct(raw: u64, min_v: u32, max_v: u32, min_pct: u32, max_pct: u32) -> u32 {
    if max_v <= min_v {
        return max_pct;
    }
    let clamped = (raw as f64).clamp(min_v as f64, max_v as f64);
    let frac = (clamped - min_v as f64) / (max_v - min_v) as f64;
    let pct = min_pct as f64 + frac * (max_pct - min_pct) as f64;
    pct.round().clamp(min_pct as f64, max_pct as f64) as u32
}

pub fn pct_to_raw(pct: u32, min_pct: u32, max_pct: u32, min_v: u32, max_v: u32) -> u32 {
    if max_pct <= min_pct || max_v <= min_v {
        return min_v;
    }
    let p = pct.clamp(min_pct, max_pct);
    let frac = (p - min_pct) as f64 / (max_pct - min_pct) as f64;
    let v = min_v as f64 + frac * (max_v - min_v) as f64;
    v.round().clamp(min_v as f64, max_v as f64) as u32
}

#[derive(Clone, Debug, Default)]
pub struct BulbState {
    pub power: bool,
    pub work_mode: String,       // "white", "colour", "scene", "music"
    pub brightness_pct: u32,     // 1..100
    pub temp_pct: u32,           // 0..100 (0=warm 2700K, 100=cool 6500K)
    pub rgb: (u8, u8, u8),
    pub scene_raw: String,
    pub scene_index: Option<usize>,
    pub countdown_sec: u32,
    pub online: Option<bool>,
    pub raw_dps: Map<String, Value>,
    pub use_v1_dps: bool,
}

impl BulbState {
    pub fn initial() -> Self {
        Self {
            power: false,
            work_mode: "white".to_string(),
            brightness_pct: 100,
            temp_pct: 50,
            rgb: (255, 190, 90),
            scene_raw: String::new(),
            scene_index: None,
            countdown_sec: 0,
            online: None,
            raw_dps: Map::new(),
            use_v1_dps: false,
        }
    }

    pub fn update_from_dps_with_profile(&mut self, dps: &Map<String, Value>, prof: &DeviceProfile) {
        for (k, v) in dps {
            self.raw_dps.insert(k.clone(), v.clone());
        }
        self.use_v1_dps = prof.is_v1();

        if let Some(b) = dps
            .get(&prof.dp_power)
            .or_else(|| dps.get("20"))
            .or_else(|| dps.get("1"))
            .and_then(|v| v.as_bool())
        {
            self.power = b;
        }
        if let Some(m) = dps
            .get(&prof.dp_work_mode)
            .or_else(|| dps.get("21"))
            .or_else(|| dps.get("2"))
            .and_then(|v| v.as_str())
        {
            self.work_mode = m.to_string();
        }
        if let Some(br) = dps
            .get(&prof.dp_bright)
            .or_else(|| dps.get("22"))
            .or_else(|| dps.get("3"))
            .and_then(|v| v.as_u64())
        {
            // Only apply white brightness when in white mode (so stale dp_bright doesn't overwrite colour/scene V).
            if self.work_mode == "white" || self.work_mode.is_empty() {
                self.brightness_pct = raw_to_pct(br, prof.bright_min, prof.bright_max, 1, 100);
            }
        }
        if let Some(tp) = dps
            .get(&prof.dp_temp)
            .or_else(|| dps.get("23"))
            .or_else(|| dps.get("4"))
            .and_then(|v| v.as_u64())
        {
            self.temp_pct = raw_to_pct(tp, prof.temp_min, prof.temp_max, 0, 100);
        }
        if let Some(hex) = dps
            .get(&prof.dp_colour)
            .or_else(|| dps.get("24"))
            .or_else(|| dps.get("5"))
            .and_then(|v| v.as_str())
        {
            if hex.len() == 12 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                let full_v_hex = format!("{}{:04x}", &hex[..8], prof.colour_v_max.min(0xFFFF));
                if let Some(rgb) = tuya_hsv_v2_to_rgb_scaled(&full_v_hex, prof.colour_s_max, prof.colour_v_max) {
                    self.rgb = rgb;
                }
                if self.work_mode == "colour" {
                    if let Ok(v_raw) = u16::from_str_radix(&hex[8..12], 16) {
                        self.brightness_pct = raw_to_pct(
                            v_raw as u64,
                            prof.colour_v_min,
                            prof.colour_v_max,
                            1,
                            100,
                        );
                    }
                }
            } else if hex.len() == 14 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&hex[0..2], 16),
                    u8::from_str_radix(&hex[2..4], 16),
                    u8::from_str_radix(&hex[4..6], 16),
                ) {
                    self.rgb = (r, g, b);
                }
                if self.work_mode == "colour" {
                    if let Ok(vv) = u8::from_str_radix(&hex[12..14], 16) {
                        self.brightness_pct = raw_to_pct(vv as u64, 10, 255, 1, 100);
                    }
                }
            }
        }
        if let Some(sc_val) = dps
            .get(&prof.dp_scene)
            .or_else(|| dps.get("25"))
            .or_else(|| dps.get("6"))
        {
            if let Some(s) = sc_val.as_str() {
                self.scene_raw = s.to_string();
            } else {
                self.scene_raw = sc_val.to_string();
            }
            if let Some(idx) = parse_scene_index(sc_val) {
                self.scene_index = Some(idx);
            }
            if self.work_mode == "scene" {
                if let Some((raw_b, is_rgb)) = parse_scene_brightness_raw(sc_val) {
                    self.brightness_pct = if is_rgb {
                        raw_to_pct(raw_b as u64, prof.colour_v_min, prof.colour_v_max, 1, 100)
                    } else {
                        raw_to_pct(raw_b as u64, prof.bright_min, prof.bright_max, 1, 100)
                    };
                }
            }
        }
        if let Some(cd) = dps
            .get(&prof.dp_countdown)
            .or_else(|| dps.get("26"))
            .or_else(|| dps.get("7"))
            .and_then(|v| v.as_u64())
        {
            self.countdown_sec = cd as u32;
        }
    }
}

pub fn rgb_to_tuya_hsv_v2(r: u8, g: u8, b: u8, brightness_override: Option<u32>) -> String {
    rgb_to_tuya_hsv_scaled(r, g, b, brightness_override, 1000, 10, 1000)
}

pub fn rgb_to_tuya_hsv_scaled(
    r: u8,
    g: u8,
    b: u8,
    brightness_override: Option<u32>,
    s_max: u32,
    v_min: u32,
    v_max: u32,
) -> String {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;

    let h = if delta <= 1e-9 {
        0.0
    } else if (max - rf).abs() <= 1e-9 {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if (max - gf).abs() <= 1e-9 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    let h_deg = ((h + 360.0) % 360.0).round() as u16;
    let s = if max <= 1e-9 { 0.0 } else { delta / max };
    let s_scaled = (s * s_max as f64).round().clamp(0.0, s_max as f64) as u16;
    let v_scaled = match brightness_override {
        Some(pct) => pct_to_raw(pct, 1, 100, v_min, v_max) as u16,
        None => (max * v_max as f64).round().clamp(v_min as f64, v_max as f64) as u16,
    };

    format!("{:04x}{:04x}{:04x}", h_deg % 360, s_scaled, v_scaled)
}

pub fn tuya_hsv_v2_to_rgb_scaled(hex12: &str, s_max: u32, v_max: u32) -> Option<(u8, u8, u8)> {
    if !hex12.is_ascii() || hex12.len() < 12 {
        return None;
    }
    let h = (u16::from_str_radix(&hex12[0..4], 16).ok()? as f64) % 360.0;
    let s = (u16::from_str_radix(&hex12[4..8], 16).ok()? as f64 / s_max.max(1) as f64).clamp(0.0, 1.0);
    let v = (u16::from_str_radix(&hex12[8..12], 16).ok()? as f64 / v_max.max(1) as f64).clamp(0.0, 1.0);

    let c = v * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Some((
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ))
}

pub fn tuya_hsv_v2_to_rgb(hex12: &str) -> Option<(u8, u8, u8)> {
    tuya_hsv_v2_to_rgb_scaled(hex12, 1000, 1000)
}

/// 8 Standard Tuya scene_data_v2 presets (RGBCW bulbs)
/// Units format (26 hex chars each): SS GG MM HHHH SSSS VVVV BBBB TTTT
pub struct ScenePreset {
    pub name: &'static str,
    pub data: &'static str,
}

pub const SCENE_PRESETS: &[ScenePreset] = &[
    ScenePreset {
        name: "1 - Night (Soft Warm)",
        data: "000e0d0000000000000000c80000",
    },
    ScenePreset {
        name: "2 - Read (Neutral White)",
        data: "010e0d0000000000000003e801f4",
    },
    ScenePreset {
        name: "3 - Work (Cool Daylight)",
        data: "020e0d0000000000000003e803e8",
    },
    ScenePreset {
        name: "4 - Leisure (Cozy Warm)",
        data: "030e0d00000000000000025800fa",
    },
    ScenePreset {
        name: "5 - Soft (Green/Blue Breathe)",
        data: "04464602007803e803e80000000046460200f003e803e800000000",
    },
    ScenePreset {
        name: "6 - Colorful (RGB Cycle)",
        data: "05464601000003e803e800000000464601007803e803e80000000046460100f003e803e800000000",
    },
    ScenePreset {
        name: "7 - Dazzling (Fast Party)",
        data: "06646401000003e803e800000000646401003c03e803e80000000064640100b403e803e800000000646401012c03e803e800000000",
    },
    ScenePreset {
        name: "8 - Gorgeous (Slow Gradient)",
        data: "07282802001e03e803e800000000282802010e03e803e800000000",
    },
];

pub fn build_power_dps_p(on: bool, prof: &DeviceProfile) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(prof.dp_power.clone(), Value::Bool(on));
    m
}

pub fn build_white_dps_p(brightness_pct: u32, temp_pct: u32, prof: &DeviceProfile) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(prof.dp_power.clone(), Value::Bool(true));
    if !prof.dp_work_mode.is_empty()
        && (prof.work_modes.is_empty() || prof.work_modes.iter().any(|w| w == "white"))
    {
        m.insert(prof.dp_work_mode.clone(), Value::String("white".to_string()));
    }
    if prof.has_white_bright {
        let br = pct_to_raw(brightness_pct, 1, 100, prof.bright_min, prof.bright_max);
        m.insert(prof.dp_bright.clone(), Value::from(br));
    }
    if prof.has_white_temp {
        let tp = pct_to_raw(temp_pct, 0, 100, prof.temp_min, prof.temp_max);
        m.insert(prof.dp_temp.clone(), Value::from(tp));
    }
    m
}

pub fn build_color_dps_p(
    r: u8,
    g: u8,
    b: u8,
    brightness_pct: Option<u32>,
    prof: &DeviceProfile,
) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(prof.dp_power.clone(), Value::Bool(true));
    m.insert(prof.dp_work_mode.clone(), Value::String("colour".to_string()));
    if prof.is_v1() {
        let hex_v2 = rgb_to_tuya_hsv_scaled(r, g, b, brightness_pct, 255, 10, 255);
        let h = u16::from_str_radix(&hex_v2[0..4], 16).unwrap_or(0);
        let s = u16::from_str_radix(&hex_v2[4..8], 16).unwrap_or(255).min(255) as u8;
        let v = u16::from_str_radix(&hex_v2[8..12], 16).unwrap_or(255).min(255) as u8;
        let hex_v1 = format!("{r:02x}{g:02x}{b:02x}{h:04x}{s:02x}{v:02x}");
        m.insert(prof.dp_colour.clone(), Value::String(hex_v1));
    } else {
        let hex_v2 = rgb_to_tuya_hsv_scaled(
            r,
            g,
            b,
            brightness_pct,
            prof.colour_s_max,
            prof.colour_v_min,
            prof.colour_v_max,
        );
        m.insert(prof.dp_colour.clone(), Value::String(hex_v2));
    }
    m
}

pub fn build_scene_dps_scaled(
    scene_index: usize,
    brightness_pct: u32,
    prof: &DeviceProfile,
) -> Map<String, Value> {
    let preset = &SCENE_PRESETS[scene_index.min(SCENE_PRESETS.len() - 1)];
    let scaled = scale_scene_hex_brightness(preset.data, brightness_pct, prof);
    let mut m = Map::new();
    m.insert(prof.dp_power.clone(), Value::Bool(true));
    m.insert(prof.dp_work_mode.clone(), Value::String("scene".to_string()));
    m.insert(prof.dp_scene.clone(), Value::String(scaled));
    m
}

pub fn build_scene_dps_p(scene_index: usize, prof: &DeviceProfile) -> Map<String, Value> {
    let preset = &SCENE_PRESETS[scene_index.min(SCENE_PRESETS.len() - 1)];
    let mut m = Map::new();
    m.insert(prof.dp_power.clone(), Value::Bool(true));
    m.insert(prof.dp_work_mode.clone(), Value::String("scene".to_string()));
    m.insert(prof.dp_scene.clone(), Value::String(preset.data.to_string()));
    m
}

pub fn build_countdown_dps_p(seconds: u32, prof: &DeviceProfile) -> Map<String, Value> {
    let mut m = Map::new();
    let max_s = if prof.countdown_max > 0 { prof.countdown_max } else { 86_400 };
    let clamped = seconds.min(max_s);
    m.insert(prof.dp_countdown.clone(), Value::from(clamped));
    m
}
