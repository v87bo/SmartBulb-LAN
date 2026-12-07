//! Native zero-crate multi-language engine (`EN` + `PT-BR`, extensible via exhaustive `match`).
//!
//! - Automatic OS language detection (`"auto"`): reads Windows `GetUserDefaultUILanguage()`
//!   or Unix `LC_ALL` / `LC_MESSAGES` / `LANG`.
//! - Live switching without restarting (`set_active_lang_from_config`).
//! - Compile-time exhaustive `match (lang, key)` guarantees zero missing translations and
//!   zero runtime heap allocations for static UI strings.

use std::sync::atomic::{AtomicU8, Ordering};

/// Supported UI & CLI display languages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    En = 0,
    PtBr = 1,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::PtBr => "pt-br",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::En => "English (EN)",
            Self::PtBr => "Português (PT-BR)",
        }
    }
}

static G_ACTIVE_LANG: AtomicU8 = AtomicU8::new(0);

#[cfg(windows)]
#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

/// Detects the user's preferred OS language (`Lang::PtBr` for any Portuguese locale, else `Lang::En`).
pub fn detect_os_lang() -> Lang {
    #[cfg(windows)]
    {
        // Primary language ID sits in bits 0..9; LANG_PORTUGUESE == 0x16.
        // SAFETY: `GetUserDefaultUILanguage` takes no pointers and always returns a valid LANGID.
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        if (lang_id & 0x03FF) == 0x0016 {
            Lang::PtBr
        } else {
            Lang::En
        }
    }
    #[cfg(not(windows))]
    {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(var) {
                let low = val.trim().to_ascii_lowercase();
                if low.starts_with("pt") {
                    return Lang::PtBr;
                }
                if !low.is_empty() && low != "c" && low != "posix" {
                    return Lang::En;
                }
            }
        }
        Lang::En
    }
}

/// Normalizes a user-provided language setting into `"auto"`, `"en"`, or `"pt-br"`.
pub fn normalize_language_pref(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "en" | "en-us" | "en-gb" | "english" => "en",
        "pt" | "pt-br" | "pt_br" | "pt-pt" | "portuguese" | "portugues" | "português" => "pt-br",
        _ => "auto",
    }
}

/// Resolves a stored config preference (`"auto"`, `"en"`, `"pt-br"`) to a concrete [`Lang`].
pub fn resolve_lang(pref: &str) -> Lang {
    match normalize_language_pref(pref) {
        "en" => Lang::En,
        "pt-br" => Lang::PtBr,
        _ => detect_os_lang(),
    }
}

/// Sets the process-wide active [`Lang`] directly.
pub fn set_active_lang(lang: Lang) {
    G_ACTIVE_LANG.store(lang as u8, Ordering::Release);
}

/// Resolves `pref` (`"auto"`, `"en"`, `"pt-br"`) and activates it immediately.
pub fn set_active_lang_from_config(pref: &str) -> Lang {
    let lang = resolve_lang(pref);
    set_active_lang(lang);
    lang
}

/// Returns the currently active process-wide [`Lang`].
#[inline]
pub fn active_lang() -> Lang {
    if G_ACTIVE_LANG.load(Ordering::Acquire) == (Lang::PtBr as u8) {
        Lang::PtBr
    } else {
        Lang::En
    }
}

/// Exhaustive compile-time checked translation keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKey {
    // Header & shared buttons
    BtnGuide,
    BtnThemeLight,
    BtnThemeDark,
    BtnAiRevoke,
    BtnBackBulbs,
    BtnRefreshAll,
    BtnScanLan,
    BtnCloudQrSetup,
    BtnPairBle,
    BtnAddBulb,
    BtnRename,
    BtnTurnOn,
    BtnTurnOff,
    BtnControls,
    BtnSelectAll,
    BtnDeselectAll,
    BtnSave,
    BtnRemoveSel,
    BtnControlGroup,
    BtnHideLog,
    BtnShowLog,
    BtnLiveSyncOn,
    BtnLiveSyncOff,
    BtnEnergyInfo,
    BtnEnergyOff,
    BtnCloudTools,
    BtnAboutOptions,
    BtnExportCfg,
    BtnImportCfg,

    // Tela 2 controls
    BtnPowerOnBig,
    BtnPowerOffBig,
    BtnReadState,
    BtnSyncSpecs,
    BtnApplyWhite,
    BtnCustomColor,
    BtnColRed,
    BtnColOrange,
    BtnColYellow,
    BtnColGreen,
    BtnColCyan,
    BtnColBlue,
    BtnColPurple,
    BtnColPink,
    BtnApplyScene,
    BtnSetTimer,
    BtnClearTimer,
    BtnSendDp,
    BtnPerBulbVia,
    BtnOpenFullApp,
    BtnExitApp,

    // Tela 1 & Tela 2 section headers
    HdrHomeCard1,
    HdrHomeCard2,
    HdrHomeHint,
    HdrGroupHint,
    HdrActivityLog,
    HdrActivityLogDetail,
    HdrLogHidden,
    HdrDetailConn,
    HdrDetailPower,
    HdrDetailWhite,
    HdrDetailColor,
    HdrDetailScene,
    HdrDetailRaw,
    HdrDetailCard2Title,
    HdrDetailBrightLbl,
    HdrDetailWhiteLbl,
    HdrDetailSceneLbl,
    HdrDetailTimerLbl,
    HdrDetailRawIdLbl,
    HdrDetailRawValLbl,
    HdrDetailTipEnter,
    HdrStatusAllOn,
    HdrStatusAllOff,
    HdrStatusAllOffline,
    HdrStatusBulbOn,
    HdrStatusBulbOff,
    HdrStatusBulbOffline,
    HdrStatusCommunicating,

    // Energy Monitor
    EngWinTitle,
    EngTarget,
    EngAllBulbsTotal,
    EngMonitorOn,
    EngMonitorOff,
    EngTabDaily,
    EngTabWeekly,
    EngTabMonthly,
    EngTabYearly,
    EngKpiLivePower,
    EngKpiPeriodUsage,
    EngKpiPeriodCost,
    EngKpiMonthlyEst,
    EngPaused,
    EngMonitoringDisabled,
    EngDiskPaused,
    EngLblCurrency,
    EngLblRate,
    EngLblRatedW,
    EngLblStandby,
    EngBtnSaveCal,
    EngBtnSyncCloud,
    EngSecChartPrefix,
    EngSecInfoTitle,
    EngBtnRefreshInfo,
    EngBtnCopyInfo,
    EngEmptyRecording,
    EngEmptyPaused,

    // About & Options dialog (Marco 4 zero-bloat preferences)
    AboutWinTitle,
    AboutCardPrefs,
    AboutLblLang,
    AboutLangAuto,
    AboutBtnHotkeysOn,
    AboutBtnHotkeysOff,
    AboutBtnStartupOn,
    AboutBtnStartupOff,
    AboutBtnCopyDiag,
    AboutBtnOpenCfgDir,
    AboutBtnGithub,
    AboutBtnReleases,
    AboutBtnCredits,
    AboutFreeBanner,
    AboutAuthorLine,
    AboutTransportsLine,
    AboutSecurityLine,
    AboutShortcutsHint,
    AboutBtnAiAuth,

    // AI 2FA Authorization Dialog (Marco 4.5 — Zero-File & Capture-Shielded)
    AiAuthWinTitle,
    AiAuthCardTerms,
    AiAuthTermsBody,
    AiAuthTermsUnrestrictedWarn,
    AiAuthChkAccept,
    AiAuthChkAllowCloud,
    AiAuthLblTier,
    AiAuthLblTtl,
    AiAuthBtnActivate,
    AiAuthCardCode,
    AiAuthBtnReveal,
    AiAuthBtnHide,
    AiAuthBtnCopy,
    AiAuthBtnRotate,
    AiAuthBtnRevoke,
    AiAuthCodeHiddenHint,
    AiAuthCodeVisibleHint,
    AiAuthStatusOff,
    AiAuthCaptureShieldOn,

    // System Tray menu
    TrayShowWindow,
    TrayHideWindow,
    TrayQuickFlyout,
    TrayReadState,
    TrayToggleHotkeys,
    TrayCopyDiag,
    TrayAboutOptions,
    TrayExit,

    // Additional localized labels (P6 full PT-BR parity)
    MainWinTitleSuffix,
    HdrMyBulbs,
    HdrSelected,
    HdrRunningPrefix,
    HdrBrightShort,
    HdrWhiteShort,
    LblModelPrefix,
    LblAutoSaveOn,
    PillModeRgb,
    PillModeScene,
    PillModeWhitePrefix,
    PillRgbActive,
    PillSceneActive,
    Card3RgbPrefix,
    Card3ScenesWord,
    Card3TimerWord,
    Card3RawDpSuffix,
    AboutDisplayScalePrefix,
    EngNowPrefix,
    EngPerMonthSuffix,
    EngPeakPrefix,
    EngHistoryPrefix,
    EngPausedChartPrefix,
    EngPeriodDailyTitle,
    EngPeriodWeeklyTitle,
    EngPeriodMonthlyTitle,
    EngPeriodYearlyTitle,
    EngCalibratedPrefix,
    EngBulbsOnSuffix,
    FlyBtnRead,
    FlyBtnAll,
    FlyBtnClear,
    FlyBtnWarm50,
    FlySceneNight,
    FlySceneRead,
    FlySceneWork,
    FlySceneSoft,
    FlyQuickControlsPrefix,
    FlyNoBulbsViaPrefix,
    CtWinTitle,
    CtTargetBulb,
    CtStatusReady,
    CtCard1Title,
    CtCard1Scene,
    CtCard1Hint,
    CtCard2Title,
    CtCard2Hint,
    CtCard2NewName,
    CtCard3Title,
    CtCard3State,
    CtCard3Hint,
    CtCard4Title,
    CtCard5Title,
    CtCard5Window,
    CtCard5Hint,
    CtBtnLoadScenes,
    CtBtnRunScene,
    CtBtnCheckLock,
    CtBtnLockCloud,
    CtBtnUnlockCloud,
    CtBtnRenameBoth,
    CtBtnQueueState,
    CtBtnViewQueue,
    CtBtnInsights,
    CtBtnProbePulse,
}

/// Returns the static localized string for `(lang, key)`.
pub fn tr(lang: Lang, key: TextKey) -> &'static str {
    use Lang::*;
    use TextKey::*;
    match (lang, key) {
        (En, BtnGuide) => "? Guide",
        (PtBr, BtnGuide) => "? Guia",
        (En, BtnThemeLight) => "Light UI",
        (PtBr, BtnThemeLight) => "Claro",
        (En, BtnThemeDark) => "Dark UI",
        (PtBr, BtnThemeDark) => "Escuro",
        (En, BtnAiRevoke) => "Revoke",
        (PtBr, BtnAiRevoke) => "Revogar",
        (En, BtnBackBulbs) => "<- Bulbs",
        (PtBr, BtnBackBulbs) => "<- Lista",
        (En, BtnRefreshAll) => "Refresh All",
        (PtBr, BtnRefreshAll) => "Atualizar",
        (En, BtnScanLan) => "Scan LAN",
        (PtBr, BtnScanLan) => "Buscar LAN",
        (En, BtnCloudQrSetup) => "Cloud / QR Setup",
        (PtBr, BtnCloudQrSetup) => "Nuvem / QR",
        (En, BtnPairBle) => "Pair / BLE",
        (PtBr, BtnPairBle) => "Parear / BLE",
        (En, BtnAddBulb) => "+ Add Bulb",
        (PtBr, BtnAddBulb) => "+ Lâmpada",
        (En, BtnRename) => "Rename",
        (PtBr, BtnRename) => "Renomear",
        (En, BtnTurnOn) => "Turn ON",
        (PtBr, BtnTurnOn) => "Ligar",
        (En, BtnTurnOff) => "Turn OFF",
        (PtBr, BtnTurnOff) => "Desligar",
        (En, BtnControls) => "Controls >",
        (PtBr, BtnControls) => "Controles >",
        (En, BtnSelectAll) => "Select All",
        (PtBr, BtnSelectAll) => "Marcar Tudo",
        (En, BtnDeselectAll) => "Deselect All",
        (PtBr, BtnDeselectAll) => "Desmarcar",
        (En, BtnSave) => "Save",
        (PtBr, BtnSave) => "Salvar",
        (En, BtnRemoveSel) => "Remove Sel",
        (PtBr, BtnRemoveSel) => "Remover",
        (En, BtnControlGroup) => "Control Group (Select 2+)",
        (PtBr, BtnControlGroup) => "Controlar Grupo (2+)",
        (En, BtnHideLog) => "Hide Log",
        (PtBr, BtnHideLog) => "Ocultar",
        (En, BtnShowLog) => "Show Log",
        (PtBr, BtnShowLog) => "Ver Log",
        (En, BtnLiveSyncOn) => "Live Sync: ON",
        (PtBr, BtnLiveSyncOn) => "Sync: ON",
        (En, BtnLiveSyncOff) => "Live Sync: OFF",
        (PtBr, BtnLiveSyncOff) => "Sync: OFF",
        (En, BtnEnergyInfo) => "Energy & Info",
        (PtBr, BtnEnergyInfo) => "Energia & Info",
        (En, BtnEnergyOff) => "Energy: OFF",
        (PtBr, BtnEnergyOff) => "Energia: OFF",
        (En, BtnCloudTools) => "Cloud Tools",
        (PtBr, BtnCloudTools) => "Ações Nuvem",
        (En, BtnAboutOptions) => "Options & About",
        (PtBr, BtnAboutOptions) => "Opções & Sobre",
        (En, BtnExportCfg) => "Export Config",
        (PtBr, BtnExportCfg) => "Exportar",
        (En, BtnImportCfg) => "Import Config",
        (PtBr, BtnImportCfg) => "Importar",

        (En, BtnPowerOnBig) => "TURN ON",
        (PtBr, BtnPowerOnBig) => "LIGAR",
        (En, BtnPowerOffBig) => "TURN OFF",
        (PtBr, BtnPowerOffBig) => "DESLIGAR",
        (En, BtnReadState) => "Read State",
        (PtBr, BtnReadState) => "Ler Estado",
        (En, BtnSyncSpecs) => "Sync Specs",
        (PtBr, BtnSyncSpecs) => "Sincr. Perfil",
        (En, BtnApplyWhite) => "White Mode",
        (PtBr, BtnApplyWhite) => "Modo Branco",
        (En, BtnCustomColor) => "Pick RGB Color...",
        (PtBr, BtnCustomColor) => "Cor RGB Custom...",
        (En, BtnColRed) => "Red",
        (PtBr, BtnColRed) => "Vermelho",
        (En, BtnColOrange) => "Orange",
        (PtBr, BtnColOrange) => "Laranja",
        (En, BtnColYellow) => "Yellow",
        (PtBr, BtnColYellow) => "Amarelo",
        (En, BtnColGreen) => "Green",
        (PtBr, BtnColGreen) => "Verde",
        (En, BtnColCyan) => "Cyan",
        (PtBr, BtnColCyan) => "Ciano",
        (En, BtnColBlue) => "Blue",
        (PtBr, BtnColBlue) => "Azul",
        (En, BtnColPurple) => "Purple",
        (PtBr, BtnColPurple) => "Roxo",
        (En, BtnColPink) => "Pink",
        (PtBr, BtnColPink) => "Rosa",
        (En, BtnApplyScene) => "Apply Scene",
        (PtBr, BtnApplyScene) => "Aplicar Cena",
        (En, BtnSetTimer) => "Set",
        (PtBr, BtnSetTimer) => "Definir",
        (En, BtnClearTimer) => "Clear Timer",
        (PtBr, BtnClearTimer) => "Limpar Timer",
        (En, BtnSendDp) => "Send DP",
        (PtBr, BtnSendDp) => "Enviar DP",
        (En, BtnPerBulbVia) => "Per-Bulb Via...",
        (PtBr, BtnPerBulbVia) => "Via / Lâmpada...",
        (En, BtnOpenFullApp) => "Open Full App",
        (PtBr, BtnOpenFullApp) => "Abrir Painel",
        (En, BtnExitApp) => "Exit App",
        (PtBr, BtnExitApp) => "Sair",

        (En, HdrHomeCard1) => "1. MY SMART BULBS — DISCOVERY, ACCOUNT SETUP & QUICK ACTIONS",
        (PtBr, HdrHomeCard1) => "1. MINHAS LÂMPADAS — DESCOBERTA, CONTA & AÇÕES RÁPIDAS",
        (En, HdrHomeCard2) => "2. DETECTED & SAVED BULBS",
        (PtBr, HdrHomeCard2) => "2. LÂMPADAS SALVAS & DETECTADAS",
        (En, HdrHomeHint) => "Check [ ] to select for Group  |  Double-click to open controls",
        (PtBr, HdrHomeHint) => "Marque [ ] para Grupo  |  Duplo clique abre os controles",
        (En, HdrGroupHint) => "Check 2+ bulbs above for Group Control",
        (PtBr, HdrGroupHint) => "Marque 2+ lâmpadas acima para Controle de Grupo",
        (En, HdrActivityLog) => "ACTIVITY LOG",
        (PtBr, HdrActivityLog) => "REGISTRO",
        (En, HdrActivityLogDetail) => "ACTIVITY LOG (LAN / CLOUD / BLE)",
        (PtBr, HdrActivityLogDetail) => "REGISTRO DE ATIVIDADE (LAN / NUVEM / BLE)",
        (En, HdrLogHidden) => "Log hidden",
        (PtBr, HdrLogHidden) => "Log oculto",
        (En, HdrDetailConn) => "1. BULB CONTROLS & CONNECTION",
        (PtBr, HdrDetailConn) => "1. CONTROLES & CONEXÃO",
        (En, HdrDetailPower) => "2. POWER & BRIGHTNESS",
        (PtBr, HdrDetailPower) => "2. ENERGIA & BRILHO",
        (En, HdrDetailWhite) => "3. WHITE TEMPERATURE (KELVIN)",
        (PtBr, HdrDetailWhite) => "3. TEMPERATURA DO BRANCO (KELVIN)",
        (En, HdrDetailColor) => "4. RGB COLOR",
        (PtBr, HdrDetailColor) => "4. COR RGB",
        (En, HdrDetailScene) => "5. SCENES & COUNTDOWN TIMER",
        (PtBr, HdrDetailScene) => "5. CENAS & TEMPORIZADOR",
        (En, HdrDetailRaw) => "6. RAW DP COMMAND",
        (PtBr, HdrDetailRaw) => "6. COMANDO DP DIRETO",
        (En, HdrDetailCard2Title) => "2. POWER, SMART BRIGHTNESS & WHITE TEMPERATURE",
        (PtBr, HdrDetailCard2Title) => "2. LIGAR/DESLIGAR, BRILHO INTELIGENTE & TEMPERATURA BRANCA",
        (En, HdrDetailBrightLbl) => "Bright (%):",
        (PtBr, HdrDetailBrightLbl) => "Brilho (%):",
        (En, HdrDetailWhiteLbl) => "White:",
        (PtBr, HdrDetailWhiteLbl) => "Branco:",
        (En, HdrDetailSceneLbl) => "Scene:",
        (PtBr, HdrDetailSceneLbl) => "Cena:",
        (En, HdrDetailTimerLbl) => "Timer (min):",
        (PtBr, HdrDetailTimerLbl) => "Timer (min):",
        (En, HdrDetailRawIdLbl) => "Raw DP ID:",
        (PtBr, HdrDetailRawIdLbl) => "DP ID:",
        (En, HdrDetailRawValLbl) => "Value (bool/int/JSON):",
        (PtBr, HdrDetailRawValLbl) => "Valor (bool/int/JSON):",
        (En, HdrDetailTipEnter) => "Tip: press ENTER in numeric fields!",
        (PtBr, HdrDetailTipEnter) => "Dica: aperte ENTER nos números!",
        (En, HdrStatusAllOn) => "BULBS ON",
        (PtBr, HdrStatusAllOn) => "LIGADAS",
        (En, HdrStatusAllOff) => "ALL BULBS OFF",
        (PtBr, HdrStatusAllOff) => "TODAS DESLIGADAS",
        (En, HdrStatusAllOffline) => "ALL OFFLINE",
        (PtBr, HdrStatusAllOffline) => "TODAS OFFLINE",
        (En, HdrStatusBulbOn) => "BULB IS ON",
        (PtBr, HdrStatusBulbOn) => "LÂMPADA LIGADA",
        (En, HdrStatusBulbOff) => "BULB IS OFF / IDLE",
        (PtBr, HdrStatusBulbOff) => "LÂMPADA DESLIGADA",
        (En, HdrStatusBulbOffline) => "BULB OFFLINE",
        (PtBr, HdrStatusBulbOffline) => "LÂMPADA OFFLINE",
        (En, HdrStatusCommunicating) => "COMMUNICATING...",
        (PtBr, HdrStatusCommunicating) => "COMUNICANDO...",

        (En, EngWinTitle) => "Energy Monitor & Bulb Info — Power, Usage & Diagnostics",
        (PtBr, EngWinTitle) => "Monitor de Energia & Info — Consumo, Custo & Diagnóstico",
        (En, EngTarget) => "Target:",
        (PtBr, EngTarget) => "Alvo:",
        (En, EngAllBulbsTotal) => "All Bulbs (Total)",
        (PtBr, EngAllBulbsTotal) => "Todas Lâmpadas (Total)",
        (En, EngMonitorOn) => "Monitor: ON",
        (PtBr, EngMonitorOn) => "Monitor: ON",
        (En, EngMonitorOff) => "Monitor: OFF",
        (PtBr, EngMonitorOff) => "Monitor: OFF",
        (En, EngTabDaily) => "Daily 24h",
        (PtBr, EngTabDaily) => "Diário 24h",
        (En, EngTabWeekly) => "Weekly 7d",
        (PtBr, EngTabWeekly) => "Semanal 7d",
        (En, EngTabMonthly) => "Monthly 30d",
        (PtBr, EngTabMonthly) => "Mensal 30d",
        (En, EngTabYearly) => "Yearly 12m",
        (PtBr, EngTabYearly) => "Anual 12m",
        (En, EngKpiLivePower) => "LIVE POWER",
        (PtBr, EngKpiLivePower) => "POTÊNCIA ATUAL",
        (En, EngKpiPeriodUsage) => "PERIOD USAGE",
        (PtBr, EngKpiPeriodUsage) => "CONSUMO NO PERÍODO",
        (En, EngKpiPeriodCost) => "PERIOD COST",
        (PtBr, EngKpiPeriodCost) => "CUSTO NO PERÍODO",
        (En, EngKpiMonthlyEst) => "MONTHLY EST.",
        (PtBr, EngKpiMonthlyEst) => "PROJEÇÃO MENSAL",
        (En, EngPaused) => "Paused",
        (PtBr, EngPaused) => "Pausado",
        (En, EngMonitoringDisabled) => "Monitoring disabled",
        (PtBr, EngMonitoringDisabled) => "Monitoramento pausado",
        (En, EngDiskPaused) => "Disk logging paused",
        (PtBr, EngDiskPaused) => "Gravação em disco pausada",
        (En, EngLblCurrency) => "Currency:",
        (PtBr, EngLblCurrency) => "Moeda:",
        (En, EngLblRate) => "Rate/kWh:",
        (PtBr, EngLblRate) => "Tarifa:",
        (En, EngLblRatedW) => "Rated W:",
        (PtBr, EngLblRatedW) => "Watts:",
        (En, EngLblStandby) => "Standby:",
        (PtBr, EngLblStandby) => "Standby:",
        (En, EngBtnSaveCal) => "Save Calibration",
        (PtBr, EngBtnSaveCal) => "Salvar Calibração",
        (En, EngBtnSyncCloud) => "Sync Cloud 7d",
        (PtBr, EngBtnSyncCloud) => "Sincr. Nuvem 7d",
        (En, EngSecChartPrefix) => "2. CONSUMPTION CHART",
        (PtBr, EngSecChartPrefix) => "2. GRÁFICO DE CONSUMO",
        (En, EngSecInfoTitle) => "3. BULB TECHNICAL INFO — IP, ID, MAC, SIGNAL & TIME ZONE",
        (PtBr, EngSecInfoTitle) => "3. INFORMAÇÕES TÉCNICAS — IP, ID, MAC, SINAL & FUSO",
        (En, EngBtnRefreshInfo) => "Refresh Info & Signal",
        (PtBr, EngBtnRefreshInfo) => "Atualizar Info",
        (En, EngBtnCopyInfo) => "Copy Info",
        (PtBr, EngBtnCopyInfo) => "Copiar Info",
        (En, EngEmptyRecording) => "Recording usage automatically via Live Sync — click [Sync Cloud 7d] to backfill history.",
        (PtBr, EngEmptyRecording) => "Gravando consumo automaticamente via Live Sync — clique em [Sincr. Nuvem 7d] para importar.",
        (En, EngEmptyPaused) => "Energy monitoring paused — click [Monitor: OFF] to resume (previous history preserved).",
        (PtBr, EngEmptyPaused) => "Monitoramento pausado — clique em [Monitor: OFF] para retomar (histórico mantido).",

        (En, AboutWinTitle) => "Options, Diagnostics & About SmartBulb-LAN",
        (PtBr, AboutWinTitle) => "Opções, Diagnóstico & Sobre o SmartBulb-LAN",
        (En, AboutCardPrefs) => "PREFERENCES & ZERO-BLOAT TOOLS (OPT-IN)",
        (PtBr, AboutCardPrefs) => "PREFERÊNCIAS & FERRAMENTAS OPCIONAIS",
        (En, AboutLblLang) => "Language:",
        (PtBr, AboutLblLang) => "Idioma:",
        (En, AboutLangAuto) => "Auto (OS Default)",
        (PtBr, AboutLangAuto) => "Automático (Sistema)",
        (En, AboutBtnHotkeysOn) => "Global Hotkeys: ON",
        (PtBr, AboutBtnHotkeysOn) => "Atalhos Globais: ON",
        (En, AboutBtnHotkeysOff) => "Global Hotkeys: OFF",
        (PtBr, AboutBtnHotkeysOff) => "Atalhos Globais: OFF",
        (En, AboutBtnStartupOn) => "Start w/ Windows: ON",
        (PtBr, AboutBtnStartupOn) => "Iniciar c/ Windows: ON",
        (En, AboutBtnStartupOff) => "Start w/ Windows: OFF",
        (PtBr, AboutBtnStartupOff) => "Iniciar c/ Windows: OFF",
        (En, AboutBtnCopyDiag) => "Copy Redacted Diagnostics",
        (PtBr, AboutBtnCopyDiag) => "Copiar Diagnóstico Seguro",
        (En, AboutBtnOpenCfgDir) => "Open Config Folder",
        (PtBr, AboutBtnOpenCfgDir) => "Abrir Pasta Config",
        (En, AboutBtnGithub) => "GitHub Repository",
        (PtBr, AboutBtnGithub) => "Repositório GitHub",
        (En, AboutBtnReleases) => "GitHub Releases",
        (PtBr, AboutBtnReleases) => "Versões no GitHub",
        (En, AboutBtnCredits) => "Quick Guide & Credits",
        (PtBr, AboutBtnCredits) => "Guia & Créditos",
        (En, AboutFreeBanner) => "100% Free & Open-Source (MIT License) | Zero telemetry | Zero bundled keys",
        (PtBr, AboutFreeBanner) => "100% Gratuito & Open-Source (MIT) | Zero telemetria | Zero chaves embutidas",
        (En, AboutAuthorLine) => "Author & Maintainer: Jaefferson Queiroz | AI-Assisted Dev: Antigravity",
        (PtBr, AboutAuthorLine) => "Autor & Mantenedor: Jaefferson Queiroz | Dev Assistido por IA: Antigravity",
        (En, AboutTransportsLine) => "Transports: Local LAN (v3.3-v3.5) | BYOK Tuya Dev (TLS 1.3/1.2) | BYOC QR | BLE",
        (PtBr, AboutTransportsLine) => "Rotas: LAN Local (v3.3-v3.5) | BYOK Tuya Dev (TLS 1.3/1.2) | QR BYOC | BLE",
        (En, AboutSecurityLine) => "Security: EnvelopeV1 AES-256-GCM + DPAPI/PBKDF2 | OS CSPRNG | Zeroized keys",
        (PtBr, AboutSecurityLine) => "Segurança: Cofre EnvelopeV1 AES-256-GCM + DPAPI/PBKDF2 | CSPRNG | Zeroize",
        (En, AboutShortcutsHint) => "GUI Shortcuts: F5 Refresh · F1 Guide · Ctrl+T Theme · Ctrl+E Energy · ESC Back/Close\r\nGlobal Hotkeys (if ON): Ctrl+Alt+L Toggle Power · Ctrl+Alt+Up/Down Brightness ±15%",
        (PtBr, AboutShortcutsHint) => "Atalhos GUI: F5 Atualizar · F1 Guia · Ctrl+T Tema · Ctrl+E Energia · ESC Voltar/Fechar\r\nAtalhos Globais (se ON): Ctrl+Alt+L Ligar/Desligar · Ctrl+Alt+↑/↓ Brilho ±15%",
        (En, AboutBtnAiAuth) => "AI Access (2FA)...",
        (PtBr, AboutBtnAiAuth) => "Acesso IA (2FA)...",

        (En, AiAuthWinTitle) => "AI Access Authorization (2FA — Zero Disk Files)",
        (PtBr, AiAuthWinTitle) => "Autorização de Acesso IA (2FA — Zero Arquivos)",
        (En, AiAuthCardTerms) => "1. USER RESPONSIBILITY & CAPABILITY LEVEL",
        (PtBr, AiAuthCardTerms) => "1. RESPONSABILIDADE DO USUÁRIO & NÍVEL DE ACESSO",
        (En, AiAuthTermsBody) => "Granting local AI access allows an authorized client with this temporary RAM-only 2FA code to inspect or operate SmartBulb-LAN within the chosen level. Sessions auto-revoke after 5 wrong attempts or TTL expiry. You remain solely responsible for all actions performed while active.",
        (PtBr, AiAuthTermsBody) => "Conceder acesso local de IA permite que um cliente autorizado com este código 2FA temporário (só em RAM) inspecione ou opere o SmartBulb-LAN no nível escolhido. A sessão revoga sozinha após 5 erros ou fim do prazo. Você é o único responsável por todas as ações executadas enquanto ativo.",
        (En, AiAuthTermsUnrestrictedWarn) => "HIGH RISK (UNRESTRICTED): Allows GUI automation across non-bricking controls. OTA Firmware Update, Unbind & the Safety Governor (anti-strobe/Flash/WAF) stay locked for protection.",
        (PtBr, AiAuthTermsUnrestrictedWarn) => "ALTO RISCO (IRRESTRITO): Libera automação geral da GUI. OTA, Unbind e a Guarda de Segurança (anti-strobe/Flash/WAF) continuam sempre travados para proteção.",
        (En, AiAuthChkAccept) => "I understand and accept full responsibility for granting AI access at this level",
        (PtBr, AiAuthChkAccept) => "Li e assumo total responsabilidade por conceder acesso de IA neste nível",
        (En, AiAuthChkAllowCloud) => "Allow Tuya Cloud calls by AI (limited quota · LAN-only when unchecked)",
        (PtBr, AiAuthChkAllowCloud) => "Permitir chamadas à Nuvem Tuya pela IA (cota limitada · só LAN se desmarcado)",
        (En, AiAuthLblTier) => "Access Level:",
        (PtBr, AiAuthLblTier) => "Nível:",
        (En, AiAuthLblTtl) => "Time Limit:",
        (PtBr, AiAuthLblTtl) => "Validade:",
        (En, AiAuthBtnActivate) => "Activate & Generate 2FA Code",
        (PtBr, AiAuthBtnActivate) => "Ativar & Gerar Código 2FA",
        (En, AiAuthCardCode) => "2. EPHEMERAL 2FA SESSION CODE (RAM-ONLY · LOCKOUT AT 5 ERRORS)",
        (PtBr, AiAuthCardCode) => "2. CÓDIGO 2FA EFÊMERO (SÓ EM RAM · BLOQUEIO EM 5 ERROS)",
        (En, AiAuthBtnReveal) => "Show Code",
        (PtBr, AiAuthBtnReveal) => "Mostrar",
        (En, AiAuthBtnHide) => "Hide Code",
        (PtBr, AiAuthBtnHide) => "Ocultar",
        (En, AiAuthBtnCopy) => "Copy Code",
        (PtBr, AiAuthBtnCopy) => "Copiar",
        (En, AiAuthBtnRotate) => "New Code",
        (PtBr, AiAuthBtnRotate) => "Novo Código",
        (En, AiAuthBtnRevoke) => "Revoke Now",
        (PtBr, AiAuthBtnRevoke) => "Revogar",
        (En, AiAuthCodeHiddenHint) => "Code hidden to protect screen-sharing. Click [Show Code] only when safe to view.",
        (PtBr, AiAuthCodeHiddenHint) => "Código oculto contra compartilhamento de tela. Clique em [Mostrar] só em segurança.",
        (En, AiAuthCodeVisibleHint) => "Pass to your AI via `--token=CODE` or `SMARTBULB_AI_TOKEN`. Zero `.tok` files saved.",
        (PtBr, AiAuthCodeVisibleHint) => "Informe à IA via `--token=CÓDIGO` ou `SMARTBULB_AI_TOKEN`. Zero arquivos `.tok` gravados.",
        (En, AiAuthStatusOff) => "AI BRIDGE IS OFF — Mark the checkbox above and click Activate to generate a 2FA code.",
        (PtBr, AiAuthStatusOff) => "PONTE IA DESLIGADA — Marque o termo acima e clique em Ativar para gerar um código 2FA.",
        (En, AiAuthCaptureShieldOn) => "Screen-Capture Shield Active (Windows DWM WDA_EXCLUDEFROMCAPTURE)",
        (PtBr, AiAuthCaptureShieldOn) => "Escudo Anti-Captura Ativo (Windows DWM WDA_EXCLUDEFROMCAPTURE)",

        (En, TrayShowWindow) => "Open SmartBulb-LAN",
        (PtBr, TrayShowWindow) => "Abrir SmartBulb-LAN",
        (En, TrayHideWindow) => "Hide to System Tray",
        (PtBr, TrayHideWindow) => "Ocultar na Bandeja",
        (En, TrayQuickFlyout) => "Quick Control Panel",
        (PtBr, TrayQuickFlyout) => "Painel Rápido",
        (En, TrayReadState) => "Read Live State",
        (PtBr, TrayReadState) => "Ler Estado Atual",
        (En, TrayToggleHotkeys) => "Global Hotkeys (Ctrl+Alt+L / ↑↓)",
        (PtBr, TrayToggleHotkeys) => "Atalhos Globais (Ctrl+Alt+L / ↑↓)",
        (En, TrayCopyDiag) => "Copy Redacted Diagnostics",
        (PtBr, TrayCopyDiag) => "Copiar Diagnóstico Seguro",
        (En, TrayAboutOptions) => "Options & About...",
        (PtBr, TrayAboutOptions) => "Opções & Sobre...",
        (En, TrayExit) => "Exit SmartBulb-LAN",
        (PtBr, TrayExit) => "Sair do SmartBulb-LAN",

        (En, MainWinTitleSuffix) => "Local Wi-Fi, BYOK Cloud & BLE (Rust)",
        (PtBr, MainWinTitleSuffix) => "Wi-Fi Local, Nuvem BYOK & BLE (Rust)",
        (En, HdrMyBulbs) => "My Bulbs",
        (PtBr, HdrMyBulbs) => "Minhas Lâmpadas",
        (En, HdrSelected) => "Selected",
        (PtBr, HdrSelected) => "Selecionadas",
        (En, HdrRunningPrefix) => "Running:",
        (PtBr, HdrRunningPrefix) => "Executando:",
        (En, HdrBrightShort) => "Bright",
        (PtBr, HdrBrightShort) => "Brilho",
        (En, HdrWhiteShort) => "White",
        (PtBr, HdrWhiteShort) => "Branco",
        (En, LblModelPrefix) => "Model:",
        (PtBr, LblModelPrefix) => "Modelo:",
        (En, LblAutoSaveOn) => "Auto-save ON",
        (PtBr, LblAutoSaveOn) => "Auto-salvar ON",
        (En, PillModeRgb) => "MODE: RGB COLOR",
        (PtBr, PillModeRgb) => "MODO: COR RGB",
        (En, PillModeScene) => "MODE: SCENE",
        (PtBr, PillModeScene) => "MODO: CENA",
        (En, PillModeWhitePrefix) => "MODE: WHITE",
        (PtBr, PillModeWhitePrefix) => "MODO: BRANCO",
        (En, PillRgbActive) => "RGB ACTIVE",
        (PtBr, PillRgbActive) => "RGB ATIVO",
        (En, PillSceneActive) => "SCENE ACTIVE",
        (PtBr, PillSceneActive) => "CENA ATIVA",
        (En, Card3RgbPrefix) => "3. RGB COLOR",
        (PtBr, Card3RgbPrefix) => "3. COR RGB",
        (En, Card3ScenesWord) => "SCENES",
        (PtBr, Card3ScenesWord) => "CENAS",
        (En, Card3TimerWord) => "TIMER",
        (PtBr, Card3TimerWord) => "TIMER",
        (En, Card3RawDpSuffix) => "RAW DP",
        (PtBr, Card3RawDpSuffix) => "DP BRUTO",
        (En, AboutDisplayScalePrefix) => "Display Scale:",
        (PtBr, AboutDisplayScalePrefix) => "Escala da Tela:",
        (En, EngNowPrefix) => "Now:",
        (PtBr, EngNowPrefix) => "Agora:",
        (En, EngPerMonthSuffix) => "/mo",
        (PtBr, EngPerMonthSuffix) => "/mês",
        (En, EngPeakPrefix) => "Peak:",
        (PtBr, EngPeakPrefix) => "Pico:",
        (En, EngHistoryPrefix) => "History:",
        (PtBr, EngHistoryPrefix) => "Histórico:",
        (En, EngPausedChartPrefix) => "Monitoring paused (0 disk writes)",
        (PtBr, EngPausedChartPrefix) => "Monitoramento pausado (0 escritas)",
        (En, EngPeriodDailyTitle) => "DAILY (24H — TODAY)",
        (PtBr, EngPeriodDailyTitle) => "DIÁRIO (24H — HOJE)",
        (En, EngPeriodWeeklyTitle) => "WEEKLY (LAST 7 DAYS)",
        (PtBr, EngPeriodWeeklyTitle) => "SEMANAL (ÚLTIMOS 7 DIAS)",
        (En, EngPeriodMonthlyTitle) => "MONTHLY (LAST 30 DAYS)",
        (PtBr, EngPeriodMonthlyTitle) => "MENSAL (ÚLTIMOS 30 DIAS)",
        (En, EngPeriodYearlyTitle) => "YEARLY (LAST 12 MONTHS)",
        (PtBr, EngPeriodYearlyTitle) => "ANUAL (ÚLTIMOS 12 MESES)",
        (En, EngCalibratedPrefix) => "Calibrated",
        (PtBr, EngCalibratedPrefix) => "Calibrado",
        (En, EngBulbsOnSuffix) => "bulbs ON",
        (PtBr, EngBulbsOnSuffix) => "acesas",
        (En, FlyBtnRead) => "Read",
        (PtBr, FlyBtnRead) => "Ler",
        (En, FlyBtnAll) => "All",
        (PtBr, FlyBtnAll) => "Todas",
        (En, FlyBtnClear) => "Clear",
        (PtBr, FlyBtnClear) => "Limpar",
        (En, FlyBtnWarm50) => "Warm 50%",
        (PtBr, FlyBtnWarm50) => "Quente 50%",
        (En, FlySceneNight) => "Night",
        (PtBr, FlySceneNight) => "Noite",
        (En, FlySceneRead) => "Read",
        (PtBr, FlySceneRead) => "Leitura",
        (En, FlySceneWork) => "Work",
        (PtBr, FlySceneWork) => "Trabalho",
        (En, FlySceneSoft) => "Soft",
        (PtBr, FlySceneSoft) => "Suave",
        (En, FlyQuickControlsPrefix) => "QUICK CONTROLS",
        (PtBr, FlyQuickControlsPrefix) => "CONTROLES RÁPIDOS",
        (En, FlyNoBulbsViaPrefix) => "No bulbs ready for Via:",
        (PtBr, FlyNoBulbsViaPrefix) => "Nenhuma lâmpada para Via:",
        (En, CtWinTitle) => "Cloud Tools — SmartBulb-LAN",
        (PtBr, CtWinTitle) => "Ações Nuvem — SmartBulb-LAN",
        (En, CtTargetBulb) => "Target Bulb:",
        (PtBr, CtTargetBulb) => "Lâmpada:",
        (En, CtStatusReady) => "READY — SELECT A TOOL BELOW",
        (PtBr, CtStatusReady) => "PRONTO — ESCOLHA UMA AÇÃO ABAIXO",
        (En, CtCard1Title) => "1. SMART LIFE TAP-TO-RUN SCENES (CLOUD QR — WHOLE-HOME ROUTINES)",
        (PtBr, CtCard1Title) => "1. CENAS TAP-TO-RUN SMART LIFE (CLOUD QR — ROTINAS DA CASA)",
        (En, CtCard1Scene) => "Scene:",
        (PtBr, CtCard1Scene) => "Cena:",
        (En, CtCard1Hint) => "Lists & triggers Smart Life / Tuya Smart Tap-to-Run automations across all home devices.",
        (PtBr, CtCard1Hint) => "Lista e dispara automações Tap-to-Run do Smart Life / Tuya Smart em toda a casa.",
        (En, CtCard2Title) => "2. CLOUD-LOCK (LAN-ONLY PRIVACY) & CLOUD RENAME (TUYA DEVELOPER)",
        (PtBr, CtCard2Title) => "2. TRAVA DE NUVEM (PRIVACIDADE LAN) & RENOMEIO NA NUVEM (TUYA DEV)",
        (En, CtCard2Hint) => "Blocks app/Alexa while LAN keeps working",
        (PtBr, CtCard2Hint) => "Bloqueia app/Alexa mantendo a LAN ativa",
        (En, CtCard2NewName) => "New Name:",
        (PtBr, CtCard2NewName) => "Novo Nome:",
        (En, CtCard3Title) => "3. OFFLINE STATE QUEUE (THING SHADOW DESIRED — APPLIES ON POWER RETURN)",
        (PtBr, CtCard3Title) => "3. FILA OFFLINE (THING SHADOW — APLICA AO VOLTAR ENERGIA)",
        (En, CtCard3State) => "State:",
        (PtBr, CtCard3State) => "Estado:",
        (En, CtCard3Hint) => "When a wall-switched-off bulb regains power/Wi-Fi, Tuya Cloud applies this state automatically.",
        (PtBr, CtCard3Hint) => "Quando uma lâmpada apagada no interruptor voltar à energia/Wi-Fi, a nuvem aplica este estado.",
        (En, CtCard4Title) => "4. CLOUD PULSE / OMNIPULSE v2 (LIVE SYNC, CRDT & LATENCY PROBE)",
        (PtBr, CtCard4Title) => "4. CLOUD PULSE / OMNIPULSE v2 (LIVE SYNC, CRDT & SONDAGEM DE LATÊNCIA)",
        (En, CtCard5Title) => "5. FORENSIC INSIGHTS & LIVE DIAGNOSTIC OUTPUT",
        (PtBr, CtCard5Title) => "5. INSIGHTS FORENSES & SAÍDA DE DIAGNÓSTICO AO VIVO",
        (En, CtCard5Window) => "Window:",
        (PtBr, CtCard5Window) => "Janela:",
        (En, CtCard5Hint) => "RSSI, ON hours, outages, hidden DPs & Pulse probe",
        (PtBr, CtCard5Hint) => "RSSI, horas ligada, quedas, DPs ocultos e Pulse",
        (En, CtBtnLoadScenes) => "Load Scenes",
        (PtBr, CtBtnLoadScenes) => "Carregar Cenas",
        (En, CtBtnRunScene) => "Run Scene",
        (PtBr, CtBtnRunScene) => "Executar Cena",
        (En, CtBtnCheckLock) => "Check Lock",
        (PtBr, CtBtnCheckLock) => "Ver Trava",
        (En, CtBtnLockCloud) => "Lock Cloud (LAN Only)",
        (PtBr, CtBtnLockCloud) => "Travar Nuvem (Só LAN)",
        (En, CtBtnUnlockCloud) => "Unlock Cloud",
        (PtBr, CtBtnUnlockCloud) => "Destravar Nuvem",
        (En, CtBtnRenameBoth) => "Rename Local + Cloud",
        (PtBr, CtBtnRenameBoth) => "Renomear Local + Nuvem",
        (En, CtBtnQueueState) => "Queue State",
        (PtBr, CtBtnQueueState) => "Agendar Estado",
        (En, CtBtnViewQueue) => "View Queue",
        (PtBr, CtBtnViewQueue) => "Ver Fila",
        (En, CtBtnInsights) => "Run Forensic Insights",
        (PtBr, CtBtnInsights) => "Executar Insights",
        (En, CtBtnProbePulse) => "Probe Pulse",
        (PtBr, CtBtnProbePulse) => "Testar Pulse",
    }
}

/// Shorthand for `tr(active_lang(), key)`.
#[inline]
pub fn t(key: TextKey) -> &'static str {
    tr(active_lang(), key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_i18n_normalization_and_exhaustive_lookup() {
        assert_eq!(normalize_language_pref("auto"), "auto");
        assert_eq!(normalize_language_pref("EN-US"), "en");
        assert_eq!(normalize_language_pref("pt_BR"), "pt-br");
        assert_eq!(normalize_language_pref("Português"), "pt-br");
        assert_eq!(normalize_language_pref("unknown"), "auto");

        assert_eq!(resolve_lang("en"), Lang::En);
        assert_eq!(resolve_lang("pt-br"), Lang::PtBr);

        assert_eq!(tr(Lang::En, TextKey::BtnPowerOnBig), "TURN ON");
        assert_eq!(tr(Lang::PtBr, TextKey::BtnPowerOnBig), "LIGAR");
        assert_eq!(tr(Lang::En, TextKey::EngKpiLivePower), "LIVE POWER");
        assert_eq!(tr(Lang::PtBr, TextKey::EngKpiLivePower), "POTÊNCIA ATUAL");

        set_active_lang(Lang::PtBr);
        assert_eq!(t(TextKey::BtnGuide), "? Guia");
        set_active_lang(Lang::En);
        assert_eq!(t(TextKey::BtnGuide), "? Guide");
    }
}
