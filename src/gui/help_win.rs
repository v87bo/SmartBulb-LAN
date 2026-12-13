//! Bilingual Quick Guide & Credits Window (`EN` + `PT-BR` Markdown rendered via `RICHEDIT50W`).

use super::*;

const HELP_MD_EN: &str = "\
# SmartBulb-LAN — Quick Guide & Credits

Local Wi-Fi LAN (`< 20 ms`), BYOK Tuya Cloud, Bluetooth LE & Zero-File 2FA AI/MCP.

---

## 1. Quick Start (100% Local LAN)
1. Pair your Tuya-compatible smart bulb once in its mobile app on your **2.4 GHz Wi-Fi**.
2. Get your **Device ID** and 16-char **Local Key**: open `Cloud / QR Setup`, enter your own free Tuya Developer project keys (https://developer.tuya.com), click **Detect Servers** and **Fetch Devices & Keys** (or type them manually).
3. Click **Scan LAN** (`UDP 6666/6667/7000` + parallel `TCP 6668` sweep).
4. Keep `Via: LAN` for offline `< 20 ms` control. All fields, sliders & options auto-save!

## 2. Cloud, Bluetooth LE & Pairing
- **Tuya Developer (BYOK):** Free official OpenAPI v2.0 over native Windows TLS 1.3/1.2.
- **QR Login (Optional BYOC):** Inside `Cloud / QR Setup`, supply your own `tuya-device-sharing-sdk` Client ID, Schema & User Code. Zero bundled third-party keys.
- **Pair / BLE:** BLE scanner, GATT diagnostics (`0x1910`) and phone-free Wi-Fi provisioning to your Tuya Developer account via BLE or AP hotspot.
- **Read State vs. Sync Specs:** `Read State` follows `Via:` (live ON/OFF, color, brightness); `Sync Specs` follows `Sync:` (exact DP schema, capabilities, name & model — locked once synced from Cloud).

## 3. Controls, Energy Monitor & Shortcuts
- **Multi-Bulb & Group Control:** Double-click any bulb for full controls, or check `2+` bulbs to control them simultaneously in parallel (with optional `Per-Bulb Via...`).
- **Smart Brightness:** Preserves active mode (`White`, `RGB Color`, or `Animated Scene`) without kicking you back to white. Press `ENTER` in any numeric field to apply.
- **System Tray & Live Sync:** Closing `[X]` hides to the System Tray (`--tray`, ~1–4 MB RAM). Right-click the tray icon for the Quick Control Flyout. `Live Sync` tracks external changes (phone app / Alexa / wall switch) via LAN TCP push + adaptive Cloud Pulse.
- **Energy & Info (`Ctrl+E`):** Tracks live watts (`cur_power` DP or calibrated LED curve), Daily/Weekly/Monthly/Yearly charts, configurable currency cost, 7-day Cloud backfill, and structured technical diagnostics.
- **Raw DP (Advanced — optional):** Not needed for daily use. Sends direct Tuya Data Points (`DP ID` + `Value` as `true`/`false`, integer, text, or JSON — press `ENTER`). Common v2 examples: `20=true` (Power), `21=white` (Mode), `22=500` (Bright 10..1000), `23=0` (Warm 2700K), `26=60` (60s Timer), `34=true` (Do Not Disturb — stays OFF after a power outage). Check your bulb's IDs in `Energy & Info` (`Active DPs`) or `Cloud Tools -> Insights`; avoid guessing unknown IDs.
- **GUI Shortcuts:** `F5` Refresh · `F1` Guide · `Ctrl+T` Dark/Light Theme · `Ctrl+E` Energy & Info · `ESC` Back / Close.
- **Global Hotkeys (opt-in, default OFF):** `Ctrl+Alt+L` Toggle Power · `Ctrl+Alt+Up/Down` Brightness ±15% (hold to ramp smoothly).
- **Start with Windows (opt-in, default OFF):** Standard `Startup\\SmartBulb-LAN.lnk` (`--tray`) with zero Registry writes.

## 4. Security, AI Access (2FA) & Bug Reports
- **Encrypted Vault (`EnvelopeV1`):** Secrets sealed with `AES-256-GCM + AAD` wrapped by Windows DPAPI (or portable `PBKDF2-SHA256 600k` encrypted backups via CLI `export-config --encrypted`).
- **AI / MCP Access (`Options & About` -> `AI Access (2FA)...`):** OFF by default, zero `.tok` files on disk, 60-bit CSPRNG RAM-only code (`Zeroizing`), masked by default, Windows DWM screen-capture shield (`WDA_EXCLUDEFROMCAPTURE`), 5-attempt auto-lockout, and AI Safety Governor (anti-strobe, Flash-wear guard & WAF/429 circuit breaker).
- **Safe Bug Reports:** Click **Save Log** (log bar) or **Save Bug Report...** (`Options & About`), or run CLI `diag-report --save`. Automatically includes environment, last 250 logs (RFC 3339 / RFC 5424) and last 100 Flight Recorder spans with **all IPs, IPv6, MACs, Device IDs, Local Keys, SSIDs, usernames, emails & 2FA codes redacted**.

---

## 5. License, Credits, Support & Disclaimer
- **License:** 100% Free & Open-Source under the **MIT License** — Copyright (c) 2026 **Jaefferson Queiroz**.
- **Repository:** [GitHub — v87bo/SmartBulb-LAN](https://github.com/v87bo/SmartBulb-LAN)
- **Support the Project:** [GitHub Sponsors](https://github.com/sponsors/v87bo) · [Ko-fi](https://ko-fi.com/v87bo) · PayPal / Pix / Contact: `v87bo@proton.me`
- **Disclaimer (MIT \"AS IS\"):** Provided **\"AS IS\"** without warranty of any kind. Not affiliated with Tuya Inc. or any bulb manufacturer. Use at your own risk — the author is not liable for hardware/OTA/Raw DP issues, third-party accounts/quotas, informational-only Energy estimates, or user-approved AI/MCP actions.
- **Pure-Rust Crates:** RustCrypto (`aes`, `aes-gcm`, `cbc`, `md-5`, `sha2`, `hmac`, `p256`, `zeroize`), `ecb`, `getrandom`, `rand_core`, `subtle`, `windows-rs`, `serde`/`serde_json`, `crc32fast`, and `qrcode`. Full notices in `THIRD_PARTY_NOTICES.md`.
- **Protocol References:** TuyaOpen (`tuya-ble-sdk`, `tuya-device-sharing-sdk`), TinyTuya, TuyaAPI, Home Assistant / LocalTuya, and IETF RFC 4279 / 5246 / 8446.
";

const HELP_MD_PT_BR: &str = "\
# SmartBulb-LAN — Guia Rápido & Créditos

Controle local via Wi-Fi LAN (`< 20 ms`), Nuvem Tuya BYOK, Bluetooth LE e acesso IA/MCP 2FA sem arquivos.

---

## 1. Início Rápido (100% LAN Local)
1. Pareie sua lâmpada compatível com Tuya uma vez no app do celular na rede **Wi-Fi 2.4 GHz**.
2. Obtenha o **Device ID** e a **Local Key** (16 caracteres): abra `Nuvem / QR`, informe suas chaves gratuitas do Tuya Developer (https://developer.tuya.com), clique em **Detectar Servidores** e **Buscar Lâmpadas & Chaves** (ou digite manualmente).
3. Clique em **Buscar LAN** (`UDP 6666/6667/7000` + varredura paralela `TCP 6668`).
4. Deixe `Via: LAN` para resposta instantânea `< 20 ms` totalmente offline. Tudo salva automaticamente!

## 2. Nuvem, Bluetooth LE & Pareamento
- **Tuya Developer (BYOK):** OpenAPI v2.0 oficial e gratuita via TLS 1.3/1.2 nativo do Windows.
- **Login QR (BYOC Opcional):** Em `Nuvem / QR`, informe seu próprio Client ID, Schema e User Code do `tuya-device-sharing-sdk`. Zero chaves de terceiros embutidas.
- **Parear / BLE:** Scanner Bluetooth LE, diagnóstico GATT (`0x1910`) e pareamento Wi-Fi direto na sua conta Tuya Developer sem celular (via BLE ou hotspot AP).
- **Ler Estado vs. Sincr. Perfil:** `Ler Estado` segue `Via:` (estado atual, brilho, cor); `Sincr. Perfil` segue `Sync:` (mapa exato de DPs, recursos, nome e modelo — travado após sincronizar da Nuvem).

## 3. Controles, Energia & Atalhos
- **Multi-Lâmpadas & Grupo:** Dê duplo clique em qualquer lâmpada para abrir os controles, ou marque `2+` lâmpadas para controlar em paralelo (com opção `Via / Lâmpada...`).
- **Brilho Inteligente:** Mantém o modo ativo (`Branco`, `Cor RGB` ou `Cena`) sem voltar para branco estático. Aperte `ENTER` em qualquer campo numérico para aplicar.
- **Bandeja do Sistema & Live Sync:** Fechar no `[X]` recolhe para a bandeja (`--tray`, ~1–4 MB de RAM). Clique com o botão direito no ícone para abrir o Painel Rápido. O `Sync` acompanha mudanças feitas pelo celular, Alexa ou interruptor.
- **Energia & Info (`Ctrl+E`):** Potência ao vivo (`cur_power` ou curva LED calibrada), gráficos Diário/Semanal/Mensal/Anual, custo na sua moeda, histórico 7d da Nuvem e tabela técnica estruturada.
- **DP Bruto (Avançado — opcional):** Não é necessário no dia a dia. Envia comandos diretos do protocolo Tuya (`DP ID` + `Valor` em `true`/`false`, número, texto ou JSON — aperte `ENTER`). Exemplos v2 comuns: `20=true` (Liga/Desliga), `21=white` (Modo), `22=500` (Brilho 10..1000), `23=0` (Quente 2700K), `26=60` (Timer 60s), `34=true` (Não Perturbe — não acende sozinha após queda de energia). Veja os DPs da sua lâmpada em `Energia & Info` (`DPs Ativos`) ou `Cloud Tools -> Insights`; evite testar IDs desconhecidos.
- **Atalhos no App:** `F5` Atualizar · `F1` Guia · `Ctrl+T` Tema Claro/Escuro · `Ctrl+E` Energia & Info · `ESC` Voltar / Fechar.
- **Atalhos Globais (opcional, padrão OFF):** `Ctrl+Alt+L` Ligar/Desligar · `Ctrl+Alt+↑/↓` Brilho ±15% (segure para ajustar continuamente).
- **Iniciar com o Windows (opcional, padrão OFF):** Atalho padrão `Startup\\SmartBulb-LAN.lnk` (`--tray`), zero escrita no Registro do Windows.

## 4. Segurança, Acesso IA (2FA) & Relatório de Bugs
- **Cofre Cifrado (`EnvelopeV1`):** Segredos selados em `AES-256-GCM + AAD` protegidos por Windows DPAPI (e backups portáteis `PBKDF2-SHA256 600k` via CLI `export-config --encrypted`).
- **Acesso IA / MCP (`Opções & Sobre` -> `Acesso IA (2FA)...`):** Desligado por padrão, zero arquivos `.tok` em disco, código CSPRNG de 60 bits só em RAM (`Zeroizing`), oculto por padrão, escudo anti-captura DWM (`WDA_EXCLUDEFROMCAPTURE`), bloqueio automático após 5 erros e Guarda de Segurança IA (anti-strobe, proteção de Flash e circuit breaker WAF/429).
- **Relatório Seguro de Bugs:** Clique em **Salvar Log** (barra inferior) ou **Salvar Log de Bug...** (`Opções & Sobre`), ou use `diag-report --save` no CLI. Salva ambiente, últimas 250 linhas de log (RFC 3339 / RFC 5424) e últimos 100 spans do Flight Recorder **removendo automaticamente IPs, IPv6, MACs, Device IDs, Local Keys, SSIDs, nomes de usuário do PC, e-mails e códigos 2FA**.

---

## 5. Licença, Créditos, Apoio & Isenção de Responsabilidade
- **Licença:** 100% Gratuito & Open-Source sob a **Licença MIT** — Copyright (c) 2026 **Jaefferson Queiroz**.
- **Repositório:** [GitHub — v87bo/SmartBulb-LAN](https://github.com/v87bo/SmartBulb-LAN)
- **Apoie o Projeto:** [GitHub Sponsors](https://github.com/sponsors/v87bo) · [Ko-fi](https://ko-fi.com/v87bo) · PayPal / Pix / Contato: `v87bo@proton.me`
- **Isenção de Responsabilidade (MIT \"AS IS\"):** Fornecido **no estado em que se encontra**, sem garantias de qualquer tipo. Sem afiliação com a Tuya Inc. ou fabricantes. Uso por sua conta e risco — o autor não se responsabiliza por danos de hardware/OTA/Raw DP, contas ou cotas de terceiros, estimativas informativas de energia ou ações de IA/MCP autorizadas pelo usuário.
- **Crates Rust:** RustCrypto (`aes`, `aes-gcm`, `cbc`, `md-5`, `sha2`, `hmac`, `p256`, `zeroize`), `ecb`, `getrandom`, `rand_core`, `subtle`, `windows-rs`, `serde`/`serde_json`, `crc32fast` e `qrcode`. Avisos completos em `THIRD_PARTY_NOTICES.md`.
- **Referências de Protocolo:** TuyaOpen (`tuya-ble-sdk`, `tuya-device-sharing-sdk`), TinyTuya, TuyaAPI, Home Assistant / LocalTuya e IETF RFC 4279 / 5246 / 8446.
";

fn active_help_markdown() -> &'static str {
    if i18n::active_lang() == Lang::PtBr {
        HELP_MD_PT_BR
    } else {
        HELP_MD_EN
    }
}

fn active_help_title() -> &'static str {
    if i18n::active_lang() == Lang::PtBr {
        "Guia Rápido & Créditos — SmartBulb-LAN"
    } else {
        "Quick Guide & Credits — SmartBulb-LAN"
    }
}

/// Re-renders the open Quick Guide & Credits viewer live when theme (Dark/Light) or language (EN/PT-BR) changes.
pub(super) unsafe fn refresh_help_window_content() {
    let hw = G_HELP_HWND.load(Ordering::Acquire) as HWND;
    if hw.is_null() || IsWindow(hw) == 0 {
        return;
    }
    let wt = to_wide(active_help_title());
    SetWindowTextW(hw, wt.as_ptr());

    let h_view = G_HELP_EDIT.load(Ordering::Acquire) as HWND;
    if !h_view.is_null() && IsWindow(h_view) != 0 {
        let md = active_help_markdown();
        let rtf = markdown_to_rtf(md, is_light_theme());
        let plain = markdown_to_plain(md);
        apply_rich_content(h_view, &rtf, &plain);
    }
}

unsafe extern "system" fn help_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            if allow_audit_minmaxinfo(lparam) {
                return 0;
            }
            if lparam != 0 {
                let p = G_SCALE_PCT.load(Ordering::Relaxed);
                let wa = monitor_work_area_for_window(hwnd);
                let work_w = (wa.right - wa.left).max(360);
                let work_h = (wa.bottom - wa.top).max(260);
                let mmi = &mut *(lparam as *mut MINMAXINFO);
                mmi.ptMinTrackSize.x = sc(460, p).min(work_w - 32).max(320);
                mmi.ptMinTrackSize.y = sc(320, p).min(work_h - 32).max(240);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CREATE => {
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            let p = G_SCALE_PCT.load(Ordering::Relaxed);
            let pad = sc(10, p);
            let font = G_FONT_MONO.load(Ordering::Relaxed) as HFONT;
            let h_view = create_rich_viewer(
                hwnd,
                pad,
                pad,
                (cr.right - cr.left - pad * 2).max(100),
                (cr.bottom - cr.top - pad * 2).max(100),
                ID_HELP_EDIT,
                font,
                p,
            );
            G_HELP_EDIT.store(h_view as usize, Ordering::Release);
            let md = active_help_markdown();
            let rtf = markdown_to_rtf(md, is_light_theme());
            let plain = markdown_to_plain(md);
            apply_rich_content(h_view, &rtf, &plain);
            0
        }
        WM_SIZE => {
            let h_edit = G_HELP_EDIT.load(Ordering::Acquire) as HWND;
            if !h_edit.is_null() {
                let mut cr = RECT::default();
                GetClientRect(hwnd, &mut cr);
                let pad = sc(10, G_SCALE_PCT.load(Ordering::Relaxed));
                MoveWindow(
                    h_edit,
                    pad,
                    pad,
                    (cr.right - cr.left - pad * 2).max(100),
                    (cr.bottom - cr.top - pad * 2).max(100),
                    1,
                );
            }
            0
        }
        WM_NOTIFY => {
            if handle_rich_notify(hwnd, lparam) {
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => {
            let hdc = wparam as HDC;
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            let br = CreateSolidBrush(col_bg());
            FillRect(hdc, &cr, br);
            DeleteObject(br);
            1
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Relaxed) as LRESULT
        }
        WM_CLOSE => {
            restore_parent_focus(ptr::null_mut());
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_HELP_HWND.store(0, Ordering::Release);
            G_HELP_EDIT.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_help_window(owner: HWND) {
    let existing = G_HELP_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        refresh_help_window_content();
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbHelpWinClass");
    if !G_HELP_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(help_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: app_icon,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: app_icon_sm,
        };
        if RegisterClassExW(&wc) != 0 {
            G_HELP_REG.store(true, Ordering::Release);
        }
    }
    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let real_owner = resolve_main_owner(owner);
    let wa = monitor_work_area_for_window(real_owner);
    let work_w = (wa.right - wa.left).max(360);
    let work_h = (wa.bottom - wa.top).max(280);
    let w = sc(760, p).min(work_w - 32).max(320.min(work_w));
    let h = sc(560, p).min(work_h - 32).max(240.min(work_h));
    let (x, y) = clamp_rect_to_work_area(
        wa.left + (work_w - w) / 2,
        wa.top + (work_h - h) / 2,
        w,
        h,
        wa,
    );

    let title = to_wide(active_help_title());
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN;
    let hw = CreateWindowExW(
        0,
        cls_name.as_ptr(),
        title.as_ptr(),
        style,
        x,
        y,
        w,
        h,
        real_owner,
        ptr::null_mut(),
        hinst,
        ptr::null_mut(),
    );
    if !hw.is_null() {
        G_HELP_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
