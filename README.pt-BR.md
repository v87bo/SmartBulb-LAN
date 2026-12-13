# SmartBulb-LAN (Português — PT-BR)

> **Aplicativo desktop nativo para Windows e CLI multi-plataforma em Rust puro** para controlar lâmpadas inteligentes Wi-Fi e Bluetooth LE padrão Tuya — **100% local via LAN (baixa latência, offline)**, **Nuvem oficial BYOK (`developer.tuya.com`)**, **Bluetooth LE nativo (WinRT)**, **cofre `EnvelopeV1`** e **consentimento 2FA Zero-Arquivo para IA / MCP**.

[![CI](https://github.com/v87bo/SmartBulb-LAN/actions/workflows/ci.yml/badge.svg)](https://github.com/v87bo/SmartBulb-LAN/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/v87bo/SmartBulb-LAN?display_name=tag)](https://github.com/v87bo/SmartBulb-LAN/releases)
[![Licença: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Plataforma: Windows GUI | CLI Multi-SO](https://img.shields.io/badge/Platform-Windows%20GUI%20%7C%20Win%2FLinux%2FmacOS%20CLI-blue.svg)](#download-portátil-windows-x64)
[![Linguagem: Rust 1.88+](https://img.shields.io/badge/Built%20with-Rust%201.88%2B-orange.svg)](#como-compilar-do-código-fonte)
[![GitHub Sponsors](https://img.shields.io/badge/Apoiar-GitHub%20Sponsors-ea4aaa?logo=githubsponsors)](https://github.com/sponsors/v87bo)
[![Ko-fi](https://img.shields.io/badge/Apoiar-Ko--fi-ff5e5b?logo=kofi&logoColor=white)](https://ko-fi.com/v87bo)

**[Read in English](README.md)** · **[Arquitetura Técnica (EN)](docs/ARCHITECTURE.md)** · **[Política de Segurança (EN)](SECURITY.md)** · **[Changelog](CHANGELOG.md)**

---

## Capturas de Tela (Modo Escuro e Claro — Interface Nativa Win32)

<table>
  <tr>
    <td align="center"><strong>Painel — Modo Escuro</strong><br><img src="docs/screenshots/dashboard-dark.png" alt="SmartBulb-LAN Painel Modo Escuro" width="440"></td>
    <td align="center"><strong>Painel — Modo Claro</strong><br><img src="docs/screenshots/dashboard-light.png" alt="SmartBulb-LAN Painel Modo Claro" width="440"></td>
  </tr>
  <tr>
    <td align="center"><strong>Controles de Iluminação — Modo Escuro</strong><br><img src="docs/screenshots/controls-dark.png" alt="SmartBulb-LAN Controles Modo Escuro" width="440"></td>
    <td align="center"><strong>Controles de Iluminação — Modo Claro</strong><br><img src="docs/screenshots/controls-light.png" alt="SmartBulb-LAN Controles Modo Claro" width="440"></td>
  </tr>
  <tr>
    <td align="center"><strong>Monitor de Energia e Diagnóstico</strong><br><img src="docs/screenshots/energy-monitor-dark.png" alt="SmartBulb-LAN Monitor de Energia" width="440"></td>
    <td align="center"><strong>Bandeja Rápida e Diálogo 2FA de Acesso IA</strong><br><img src="docs/screenshots/tray-flyout-dark.png" alt="SmartBulb-LAN Bandeja Rápida" width="200"> <img src="docs/screenshots/ai-2fa-dark.png" alt="SmartBulb-LAN Autorização 2FA IA" width="235"></td>
  </tr>
</table>

> *Quer testar toda a interface sem ter uma lâmpada física? Execute `SmartBulbLAN.exe --demo` para iniciar lâmpadas virtuais Tuya v3.5 locais em `127.0.0.1` sem alterar em nada a sua configuração real!*

---

## Download (Portátil Windows x64)

Baixe o arquivo ZIP portátil mais recente em **[GitHub Releases](https://github.com/v87bo/SmartBulb-LAN/releases)** — **sem instalador, zero gravações no Registro do Windows e zero pastas ocultas em `%LOCALAPPDATA%`**:

1. Baixe `SmartBulb-LAN-v0.1.0-Windows-x64.zip` e `SHA256SUMS.txt`.
2. *(Opcional, recomendado)* Verifique o hash SHA-256 no PowerShell:
   ```powershell
   Get-FileHash .\SmartBulb-LAN-v0.1.0-Windows-x64.zip -Algorithm SHA256
   Get-Content .\SHA256SUMS.txt
   ```
3. Extraia em qualquer pasta (ou pendrive) e execute **`SmartBulbLAN.exe`** (GUI) ou **`SmartBulbLAN-CLI.exe`** (CLI).

> **Aviso sobre o Windows Defender SmartScreen:** Por ser um projeto open-source independente e gratuito sem certificado comercial pago (Authenticode), o Windows SmartScreen pode exibir *"O Windows protegeu o computador"* na primeira execução. Você pode conferir o hash SHA-256 com o log do GitHub Actions, clicar em **Mais informações → Executar assim mesmo**, ou compilar direto do código-fonte em 1 minuto com `cargo build --release`.

---

## Por que SmartBulb-LAN?

A maioria das lâmpadas inteligentes obriga o uso de apps móveis lentos ou runtimes pesados em Electron/Python. O **SmartBulb-LAN** compila em dois executáveis nativos minúsculos (~2,0 MB GUI / ~1,6 MB CLI) escritos em Rust puro com interface Win32 direta, WinHTTP TLS 1.3/HTTP/2 nativo, Bluetooth LE WinRT e uma CLI multi-plataforma limpa (**Windows, Linux e macOS**).

### Hardware Compatível
Compatível com lâmpadas inteligentes Wi-Fi + BLE **RGBCW / CCT / Branco** padrão Tuya (**v3.3**, **v3.4** e **v3.5**, perfis de DPs `v1` `1..7` e `v2` `20..26, 34`), incluindo marcas white-label como Ekaza, Positivo Casa Inteligente, Elgin, Zemismart, Geonav, Treatlife, LSC Smart Connect, Merkury e Feit.

> *Aviso: SmartBulb-LAN é um projeto independente e open-source, sem afiliação, patrocínio ou vínculo oficial com a Tuya Inc. ou qualquer fabricante de lâmpadas. Todas as marcas pertencem aos seus respectivos proprietários.*

---

## Principais Recursos

| Área | Destaques |
| :--- | :--- |
| **Controle Local LAN (`v3.3`–`v3.5`)** | Cliente TCP `6668` criptografado com auto-detecção **v3.3** (AES-ECB + CRC32), **v3.4** (AES-ECB + HMAC-SHA256) e **v3.5** (AES-128-GCM `0x00006699`), **`TCP_NODELAY`**, pool persistente (~70–110 ms, confirmação real de ACK de hardware, recuperação automática de troca de IP DHCP, liberação da porta após 25s ociosos), push LAN não bloqueante (`< 50 ms`), descoberta híbrida UDP `6666/6667/7000` + varredura paralela `/24` TCP `6668` e **`Via: Auto`** (`LAN -> BLE -> Cloud QR -> Tuya Dev`). |
| **Painel em 2 Telas, Controle em Grupo e Bandeja** | A **Tela 1 (`Minhas Lâmpadas`)** lista cada lâmpada com ícones de lâmpada acesa/apagada, modelo detectado, **`Renomear`** inline, botão rápido **`Ligar / Desligar`** e caixas `[ ]` para **Controle em Grupo (`Controlar Grupo (N) ->`)** em paralelo (com opção de `Via` individual por lâmpada). A **Tela 2** foca nos controles limpos com Brilho Inteligente (preservando modos Branco, Cor RGB e Cena Animada), 16 cores personalizadas persistentes, temas Escuro e Claro e Per-Monitor DPI v2. Clicar em **`[X]`** minimiza para o **Flyout rápido na Bandeja do Sistema** (`--tray`). |
| **Multi-Idiomas (`EN` / `PT-BR`), Atalhos e Produtividade** | Motor de idiomas nativo zero-crate (`EN` + `PT-BR`) com detecção automática do sistema (`"auto"`) e troca instantânea ao vivo em todas as janelas (GUI + CLI `lang`). Atalhos na GUI (`F5`, `F1`, `Ctrl+T`, `Ctrl+E`, `ESC`), Hotkeys globais opt-in (`Ctrl+Alt+L`, `Ctrl+Alt+Up/Down`, desligadas por padrão), Iniciar com Windows opt-in via atalho padrão `Startup\SmartBulb-LAN.lnk` (desligado por padrão, zero Registro) e botão de 1 clique **Copiar Diagnóstico Redigido** (`diag-report`). |
| **Monitor de Energia e Ferramentas Nuvem** | Medição ao vivo de potência (DP de hardware `cur_power` ou modelo LED calibrado), gráficos `24h` / `7d` / `30d` / `12m`, moeda configurável (`$` / `R$` / `€` / `£`) e tarifa kWh, preenchimento de histórico 7d na Nuvem (`energy --sync-cloud`), diagnóstico técnico e **Ferramentas Nuvem**: cenas Tap-to-Run (`qr-scenes`), modo privacidade Cloud-Lock (`cloud-lock`), renomeio bidirecional na nuvem, fila offline (`queue-state`), Insights (`insights`) e **Cloud Pulse** em 3 níveis (Pulsar WSS via WinHTTP, HTTP/2 SSE e Harmonic Burst-Decay). |
| **Canais Remotos Separados e Pareamento Sem Celular** | Escolha **`Cloud QR`** (sessão BYOC Smart Life / Tuya Smart) ou **`Tuya Dev`** (OpenAPI oficial gratuita `developer.tuya.com` com **`Detectar Servidores`** ao vivo e Firmware OTA) de forma independente em **`Via:`** e **`Sync:`**, travando as especificações oficiais (`DeviceProfile`) mesmo após limpar chaves. Pareie lâmpadas direto pelo Windows (sem app Android/iOS!) via **WinRT Bluetooth LE** (`0x0021`/`0x801B`) ou **Hotspot AP** (v3.5 TLS 1.2 PSK TCP `6668` + legado UDP `6669`). |
| **Cofre Híbrido `EnvelopeV1` e CLI Multi-SO** | Segredos selados em repouso no `smartbulb_config.json` com **AES-256-GCM + AAD por campo + DEK 256-bit** (`vault1:`, encapsulado via Windows DPAPI, migrando `dpapi:` legado automaticamente). Backups cifrados multi-SO (`export-config --encrypted` / `import-config --passphrase`) usam **PBKDF2-HMAC-SHA256 (600.000 iterações)**. Fronteira limpa em `src/platform/` compila `SmartBulbLAN-CLI` nativamente em **Windows, Linux e macOS**. |
| **Consentimento 2FA Zero-Arquivo para IA, MCP `stdio` e `--demo`** | Auto-descoberta `SmartBulbLAN-CLI --schema` + servidor **MCP JSON-RPC 2.0 via `stdio`** nativo (`mcp`, 0 crates novos, 0 portas abertas) com 5 níveis granulares (`OFF` → `UNRESTRICTED`). **ZERO arquivos `.tok` em disco**, **ZERO exceção no `--demo`**, Termo de Responsabilidade obrigatório, código 2FA Base32 de 60 bits apenas em RAM (`Zeroizing`), oculto por padrão (`••••-••••-••••`), escudo anti-captura DWM (`WDA_EXCLUDEFROMCAPTURE`), CLI físico-TTY (`ai-auth`), bloqueio em 5 erros, auditoria de PID e `[Revogar Agora]` em `<1 ms`. |

---

## Início Rápido

### 1. Crie um projeto gratuito na Tuya Developer (BYOK — 7 Data Centers + descoberta ao vivo)
Crie uma conta gratuita em [developer.tuya.com](https://developer.tuya.com/), crie um Cloud Project na sua região (`us`, `ue`, `eu`, `we`, `in`, `sg` ou `cn`), informe `Access ID` e `Access Secret` em **`Cloud / QR Setup`** e clique em **`Detect Servers`**.

### 2. Pareie a lâmpada direto pelo Windows (Sem app de celular!)
* **Opção A — Pareamento em 1 Clique via Bluetooth LE:**
  1. Resete a lâmpada (desligue/ligue 3 vezes até piscar rápido).
  2. Abra **`Pair / BLE`** (ou **`Cloud / QR Setup` → `Pair New Bulb ->`**), informe o **Wi-Fi 2.4 GHz (SSID e Senha)** e clique em **`1-Click Pair Bulb to Account (Bluetooth - No Phone!)`**.
  3. O SmartBulb-LAN envia Wi-Fi + token via WinRT BLE, obtém `Device ID` + `Local Key` (16 chars), sincroniza o `DeviceProfile` e descobre o IP LAN e protocolo (`v3.3`/`v3.4`/`v3.5`).
* **Opção B — Modo Hotspot AP (PCs sem Bluetooth — v3.5 TLS 1.2 PSK TCP `6668` + UDP `6669`):**
  1. Estando online, clique em **`Gen AP Token`** dentro de **`Pair / BLE`**.
  2. Coloque a lâmpada em modo AP (piscando lento), conecte o Wi-Fi do Windows em `SmartLife-XXXX` e clique em **`Send Wi-Fi (AP)`**.
* **Opção C — Já pareada no celular ou projeto:**
  Clique em **`Fetch Devices & Keys`** em **`Cloud / QR Setup`**, use o opcional **`QR Login (BYOC)`** com seu próprio `Client ID` e `Schema`, ou preencha `IP`, `Device ID` e `Local Key` manualmente.

### 3. Controle Local (`LAN`) ou Remoto (`Cloud QR` / `Tuya Dev`)
* **Em casa (100% offline, baixa latência):** clique em **`Scan LAN`** e deixe **`Via: LAN`** (todos os campos salvam automaticamente).
* **Sincronização de Especificações:** **`Read State`** segue **`Via:`**, enquanto **`Sync Specs`** segue **`Sync:`** (`Auto: Cloud QR -> Tuya Dev -> LAN -> BLE`) e trava o perfil oficial mesmo após **`Clear Developer Keys (Offline)`**.

---

## Uso pela Linha de Comando (`SmartBulbLAN-CLI`)

```powershell
# Descoberta, configuração e backups criptografados multi-SO
.\SmartBulbLAN-CLI.exe scan-lan 3
.\SmartBulbLAN-CLI.exe config 192.168.1.50 <DEVICE_ID> <16_CHAR_LOCAL_KEY> auto lan
.\SmartBulbLAN-CLI.exe export-config backup_limpo.json                         # Backup portátil (remove senhas/tokens)
.\SmartBulbLAN-CLI.exe export-config backup_cofre.json --encrypted             # Cofre PBKDF2-SHA256 600k + AES-256-GCM
.\SmartBulbLAN-CLI.exe import-config backup_cofre.json --passphrase            # Decifra e resela sob Windows DPAPI

# Controle multi-lâmpada, Brilho Inteligente, Cor, Cenas, Timer e DP bruto
.\SmartBulbLAN-CLI.exe bulbs                                                   # Lista lâmpadas salvas (* = ativa)
.\SmartBulbLAN-CLI.exe bulb-add "Quarto" 192.168.1.51 <DEV_ID> <KEY16> 3.5
.\SmartBulbLAN-CLI.exe --bulb "Quarto" color 255 120 0 60                      # Controla lâmpada específica
.\SmartBulbLAN-CLI.exe --all off                                               # Desliga TODAS as lâmpadas em paralelo
.\SmartBulbLAN-CLI.exe on
.\SmartBulbLAN-CLI.exe off
.\SmartBulbLAN-CLI.exe bright 40                                               # Preserva modo Branco / Cor RGB / Cena!
.\SmartBulbLAN-CLI.exe white 80 50                                             # 80% brilho, 50% temperatura (4500K)
.\SmartBulbLAN-CLI.exe color 0 180 255 60                                      # Cor ciano RGB a 60% de brilho
.\SmartBulbLAN-CLI.exe scene 5 40                                              # Cena 6 (Ciclo RGB) a 40% de brilho
.\SmartBulbLAN-CLI.exe timer 30                                                # Desligar em 30 minutos
.\SmartBulbLAN-CLI.exe dp 34 true                                              # Envia DP bruto ou código cloud

# Status, Especificações, Energia, Idioma, Hotkeys e Diagnóstico Redigido
.\SmartBulbLAN-CLI.exe --json status                                           # Saída JSON estruturada
.\SmartBulbLAN-CLI.exe via lan                                                 # auto | lan | qr | dev | ble
.\SmartBulbLAN-CLI.exe sync-via auto                                           # auto | lan | qr | dev | ble
.\SmartBulbLAN-CLI.exe sync-specs
.\SmartBulbLAN-CLI.exe energy --period=7d --currency=BRL --sync-cloud          # Relatório de energia + histórico 7d Nuvem
.\SmartBulbLAN-CLI.exe lang pt-br                                              # auto | en | pt-br
.\SmartBulbLAN-CLI.exe hotkeys off                                             # Hotkeys globais opt-in: on | off
.\SmartBulbLAN-CLI.exe diag-report --save bug_report.txt                        # Salva relatório de bug redigido (RFC 3339 + Flight Recorder)

# Nuvem BYOK / BYOC, Ferramentas Nuvem, Firmware OTA e Pareamento Sem Celular
.\SmartBulbLAN-CLI.exe cloud-regions [id] [sec] [--save]
.\SmartBulbLAN-CLI.exe cloud-setup auto <ACCESS_ID> <ACCESS_SECRET> [UID]
.\SmartBulbLAN-CLI.exe pair-ble "<WIFI_24GHZ_SSID>" "<WIFI_PASSWORD>"
.\SmartBulbLAN-CLI.exe cloud-token ap
.\SmartBulbLAN-CLI.exe provision-ap "<WIFI_24GHZ_SSID>" "<WIFI_PASSWORD>"
.\SmartBulbLAN-CLI.exe firmware-check
.\SmartBulbLAN-CLI.exe firmware-update 0 --confirm
.\SmartBulbLAN-CLI.exe cloud-lock on                                           # Trava privacidade LAN-only
.\SmartBulbLAN-CLI.exe insights
.\SmartBulbLAN-CLI.exe cloud-clear                                             # Remove chaves da nuvem (modo 100% offline)

# Consentimento 2FA Zero-Arquivo para IA e Servidor MCP stdio (Windows / Linux / macOS)
.\SmartBulbLAN-CLI.exe --schema                                                # Catálogo JSON Schema auto-descritivo
.\SmartBulbLAN-CLI.exe ai-auth --tier=light --ttl=900 --run-mcp                # 2FA interativo via TTY físico + MCP stdio
.\SmartBulbLAN-CLI.exe gui request --tier=light --ttl=900                      # Pede à GUI Windows abrir o diálogo 2FA
.\SmartBulbLAN-CLI.exe gui status --token XXXX-XXXX-XXXX                       # Autentica usando o código 2FA em RAM
```

---

## Como Compilar do Código-Fonte

Requer **Rust 1.88+** (`rustup.rs`). No Windows 10/11, instale as MSVC Build Tools.

```powershell
# Windows (GUI + CLI + auto-auditoria de UI)
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
.\target\release\SmartBulbLAN.exe --ui-audit=ui_audit_100.json --scale=100
.\target\release\SmartBulbLAN.exe --ui-audit=ui_audit_150.json --scale=150
```

No **Linux / macOS** (CLI multi-plataforma e núcleo — LAN, AP TLS-PSK, Cofre EnvelopeV1, Energia, Home Anchor, `ai-auth` e MCP `stdio`):

```bash
cargo clippy --locked --lib --bin SmartBulbLAN-CLI -- -D warnings
cargo test --locked --lib --bin SmartBulbLAN-CLI
cargo build --locked --release --bin SmartBulbLAN-CLI
```

---

## Privacidade, Segurança e FAQ

* **100% portátil — zero telemetria, zero servidores intermediários, zero chaves de terceiros no código, zero escritas no Registro do Windows e zero pastas em `%LOCALAPPDATA%`.**
* **Cofre híbrido `EnvelopeV1` em repouso (`src/vault.rs`):** Todos os segredos são selados com **AES-256-GCM + AAD por campo + DEKs de 256 bits** (`vault1:`, protegidos via Windows DPAPI no desktop ou **PBKDF2-HMAC-SHA256 600k** em backups cifrados multi-SO). Escritas são atômicas (`MoveFileExW` / POSIX `rename`), e o log BLE (`smartbulb_debug.log`) é estritamente opt-in (`probe-ble` ou `SMARTBULB_BLE_DEBUG=1`) com frames de pareamento redigidos.
* **Criptografia e transporte endurecidos:** WinHTTP força **TLS 1.3 preferencial / TLS 1.2 mínimo**, bloqueia redirecionamentos, aplica allowlist estrita de domínios oficiais Tuya, bloqueia injeção CRLF e limita tamanho de resposta. Nonces usam CSPRNG do SO (`getrandom`), comparações de MAC/token rodam em tempo constante (`subtle`) e segredos são zerados da RAM (`zeroize`).
* **Consentimento 2FA Zero-Arquivo e Guarda de Segurança IA (`src/ai_auth.rs`, `src/ai_guard.rs`, `src/gui/ai_auth_win.rs`):** O acesso IA nasce **desligado (`OFF`)**, grava **zero arquivos `.tok` em disco**, não possui **nenhuma exceção no `--demo`**, exige aceite explícito do Termo de Responsabilidade, blinda a janela 2FA com **`WDA_EXCLUDEFROMCAPTURE`**, oculta o código automaticamente na 1ª conexão da IA, rejeita pipes/terminais não físicos no CLI (`[ERR_TTY_REQUIRED]`), trava após **5 erros (`ERR_LOCKED_OUT`)** e mantém o diálogo 2FA, **atualização OTA de firmware** e **Unbind (Nuvem/BLE)** permanentemente `ERR_HUMAN_ONLY`. Toda sessão autorizada também passa pela **Guarda de Segurança IA**: somente LAN por padrão (`--allow-cloud` opt-in), escudo anti-strobe/desgaste de Flash (`1,5 s` energia, `500 ms` DP, dedup no-op), allowlist segura de Raw DP, disjuntor global de Nuvem `HTTP 429`/`403` WAF (`30s -> 120s -> 300s`) e auto-revogação automática em loop descontrolado (`ERR_AI_RUNAWAY_REVOKED`). Veja [SECURITY.md](SECURITY.md) e [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

### FAQ: É possível obter a `Local Key` 100% offline (sem tocar na nuvem Tuya nenhuma vez)?

**Não em firmwares Tuya v3.5 originais lacrados** — por uma restrição criptográfica dentro do próprio chip da lâmpada:
1. Toda lâmpada Tuya sai de fábrica com um segredo único de 32 caracteres (**`authkey`**) gravado na flash, conhecido apenas pelo chip e pelos servidores da Tuya.
2. Na ativação inicial (`tuya.device.active`), firmwares **TuyaOS 3.x / v3.5** exigem **TLS com certificate pinning / TLS-PSK v2** derivado desse `authkey`, e a resposta contendo a `Local Key` precisa vir cifrada/assinada com esse mesmo `authkey`.
3. **Fluxo offline recomendado:** pareie **1 única vez** direto pelo Windows via SmartBulb-LAN (sem app de celular!) → clique em **`Clear Developer Keys (Offline)`** → fixe o IP da lâmpada no DHCP do roteador. Enquanto você não der reset de fábrica na lâmpada, a `Local Key` **não expira** e o controle via LAN funciona 100% offline.

---

## Apoie o Projeto & Contato

O **SmartBulb-LAN** é 100% gratuito, open-source (MIT) e sem anúncios. Se o programa te ajudou a controlar suas lâmpadas localmente com rapidez e privacidade, contribuições opcionais ajudam a manter o desenvolvimento e testes em hardware real:

* **GitHub Sponsors:** [github.com/sponsors/v87bo](https://github.com/sponsors/v87bo)
* **Ko-fi:** [ko-fi.com/v87bo](https://ko-fi.com/v87bo)
* **PayPal:** `v87bo@proton.me`
* **Pix (Brasil):** chave e-mail `v87bo@proton.me`
* **E-mail de Contato:** `v87bo@proton.me` *(para vulnerabilidades de segurança, prefira [GitHub Security Advisories](https://github.com/v87bo/SmartBulb-LAN/security/advisories/new) ou envie diretamente por e-mail)*

---

## Créditos e Agradecimentos

* **Autor e Mantenedor:** [Jaefferson Queiroz (`@v87bo`)](https://github.com/v87bo) — idealização do projeto, direção de produto, testes em hardware real e manutenção.
* **Desenvolvimento Assistido por IA:** Desenvolvido com assistência do **[Antigravity](https://deepmind.google/)** (Google DeepMind) — arquitetura em Rust, implementação e depuração de protocolos, interface Win32/CLI e verificação automatizada.
* **Ecossistema Open-Source Rust (MIT / Apache-2.0 / BSD-3-Clause — inventário completo e textos das licenças em [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)):**
  * [RustCrypto](https://github.com/RustCrypto) (`aes`, `aes-gcm`, `cbc`, `md-5`, `sha2`, `hmac`, `p256`, `zeroize`), [`magic-akari/ecb`](https://github.com/magic-akari/ecb), [`rust-random`](https://github.com/rust-random) (`getrandom`, `rand_core`), [`dalek-cryptography/subtle`](https://github.com/dalek-cryptography/subtle), [Microsoft `windows-rs`](https://github.com/microsoft/windows-rs), [`serde`](https://github.com/serde-rs/serde) e [`serde_json`](https://github.com/serde-rs/json), [`crc32fast`](https://github.com/srijs/rust-crc32fast) e [`qrcode-rust`](https://github.com/kennytm/qrcode-rust).
* **Especificações de Protocolo e Comunidade Open-Source:**
  * [TuyaOpen / `tuya-ble-sdk`](https://github.com/tuya/tuya-ble-sdk) e [`tuya-device-sharing-sdk`](https://github.com/tuya/tuya-device-sharing-sdk), [TinyTuya](https://github.com/jasonacox/tinytuya), [TuyaAPI](https://github.com/codetheweb/tuyapi), [Home Assistant](https://www.home-assistant.io/) / [LocalTuya](https://github.com/rospogrigio/localtuya) e **IETF RFC 4279 e RFC 5246** (TLS 1.2 PSK).

## Isenção de Responsabilidade

* **Software "NO ESTADO EM QUE SE ENCONTRA" (Licença MIT):** O SmartBulb-LAN é fornecido **"AS IS"**, sem garantias de qualquer natureza, expressas ou implícitas. Em nenhuma hipótese o autor ou colaboradores serão responsáveis por quaisquer danos, prejuízos ou reclamações decorrentes do uso deste software (veja [LICENSE](LICENSE)).
* **Hardware, Firmware OTA & Comandos Raw DP:** O uso é integralmente por sua conta e risco. O autor não se responsabiliza por danos físicos ou elétricos, inutilização de lâmpadas (ex.: interrupção durante atualização de firmware OTA), desvinculação (Unbind) ou efeitos inesperados de comandos Raw DP manuais.
* **Contas de Terceiros & Marcas:** Projeto independente, sem vínculo, afiliação ou patrocínio da Tuya Inc. ou de qualquer fabricante. O usuário fornece suas próprias credenciais (BYOK/BYOC) e é o único responsável por cumprir os Termos de Uso, políticas e cotas de API de terceiros.
* **Estimativas do Monitor de Energia:** Os valores de potência e projeção de custo calculados por modelo calibrado são estimativas informativas e não substituem medidores certificados nem faturas da concessionária.
* **Automação Opcional por IA / MCP:** O acesso local por IA/MCP nasce desligado por padrão; todas as ações realizadas durante uma sessão 2FA aprovada são de responsabilidade exclusiva do usuário.

## Licença

Copyright (c) 2026 **Jaefferson Queiroz**. Distribuído sob a licença **[MIT](LICENSE)**. Todas as dependências Rust utilizam licenças permissivas — consulte [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) para o inventário completo, avisos de copyright e textos das licenças redistribuídas.
