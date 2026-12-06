# SmartBulb-LAN (Português)

> **Aplicativo desktop nativo e CLI em Rust para Windows** para controlar lâmpadas inteligentes Wi-Fi e Bluetooth LE padrão Tuya — **100% local via LAN (baixa latência, offline)**, **Nuvem oficial BYOK (`developer.tuya.com`)** e **Bluetooth LE nativo (WinRT)**.

**[Read in English](README.md)**

---

## Compatibilidade
Compatível com lâmpadas inteligentes Wi-Fi + BLE **RGBCW / CCT / Branco** que utilizam o protocolo padrão Tuya (**v3.3**, **v3.4** e **v3.5**, perfis de DPs `v1` `1..7` e `v2` `20..26, 34`), incluindo marcas como Ekaza, Positivo Casa Inteligente, Elgin, Zemismart, Geonav, Treatlife, LSC e similares.

> *Aviso: SmartBulb-LAN é um projeto independente e open-source, sem afiliação, patrocínio ou vínculo oficial com a Tuya Inc. ou qualquer fabricante de lâmpadas.*

---

## Principais Recursos

* **Controle Local LAN (baixa latência, 100% offline) + Modo `Auto`:** TCP `6668` criptografado com auto-detecção **v3.3 / v3.4 / v3.5 (AES-128-GCM)**, **`TCP_NODELAY`**, **confirmação real de hardware** (só marca "Ligada" após ACK/status real da lâmpada, reconecta e reenvia em caso de timeout), **recuperação automática de troca de IP DHCP**, pool inteligente (libera porta `6668` após 25s ociosos) e **`Via: Auto`** (prioridade **LAN → BLE → Cloud QR → Tuya Dev**). Descoberta híbrida via UDP `6666/6667/7000` + varredura paralela TCP `6668` na sub-rede `/24`.
* **Canais Remotos Separados (`Cloud QR` vs `Tuya Dev`) + Descoberta Dinâmica de Subdomínios:** escolha **`Cloud QR`** (sessão BYOC Smart Life / Tuya Smart via protocolo MIT `tuya-device-sharing-sdk`, com campo opcional de `Device ID` alvo e keep-alive automático de token a cada 30 min) ou **`Tuya Dev`** (Tuya IoT OpenAPI oficial gratuita em `developer.tuya.com`, HMAC-SHA256 via WinHTTP nativo, com seletor de Data Centers, campo editável **`Endpoint Host:`** exibindo o subdomínio ativo exato e botão **`Detect Servers`** / CLI `cloud-regions` e `cloud-setup auto` que baixam ao vivo a tabela oficial de subdomínios de `developer.tuya.com` com allowlist de domínios Tuya e sondam em paralelo quais servidores estão ativos no projeto) **de forma independente** tanto em **`Via:`** quanto em **`Sync:`**. **Zero chaves, Client IDs ou Schemas de terceiros embutidos no código** — tudo fica salvo apenas localmente no `smartbulb_config.json`.
* **Botões Separados (`Read State` vs `Sync Specs`), Detecção de Nome/Modelo & Auto-Save Total:** **`Read State`** lê o estado ao vivo da lâmpada (ligada, brilho, cor, temperatura, cena, timer) seguindo **`Via:`** (`Auto: LAN → BLE → Cloud QR → Tuya Dev`), enquanto **`Sync Specs`** sincroniza as configurações/especificações estruturais da lâmpada (`DeviceProfile`: IDs de DPs, escalas `min..max` e recursos RGB/CCT/Cenas) e **detecta automaticamente o Nome e o Modelo da lâmpada** (nome amigável, `product_name` e `model` oficiais via **`Cloud QR`** / **`Tuya Dev`**, além de `productKey` e versão via **`LAN`** / **`BLE`** offline — exibidos no cabeçalho, logs e CLI sem nunca sobrescrever nomes personalizados nem modelos oficiais travados da Nuvem!) seguindo **`Sync:`** (**`Auto: Cloud QR → Tuya Dev → LAN → BLE`**). Todos os campos de texto, seletores e subjanelas **salvam automaticamente** ao terminar de editar ou fechar a janela (sem precisar de botão Salvar). Uma vez sincronizado pela Nuvem, o perfil oficial **fica travado mesmo após `Clear Developer Keys (Offline)` / `Sign Out QR Session`** (e reseta automaticamente se você trocar para outro `Device ID`).
* **Atualização de Firmware OTA, Especificações e Desvinculação:** em **`Cloud / QR Setup`** (ou via CLI), verifique especificações da lâmpada (**`Refresh Bulb Specs`** / `profile-refresh`), cheque e atualize firmware OTA via Tuya OpenAPI v2.0 (**`Check Firmware`** / **`Update Firmware`**), ou desvincule a lâmpada da sua conta `developer.tuya.com` ou diretamente por Bluetooth LE (`unbind [--ble] --confirm`, sempre com aviso e confirmação explícita).
* **Dashboard em 2 Telas + Controle Individual e em Grupo Selecionado:** a **Tela 1 (`My Smart Bulbs`)** concentra toda a organização e configuração global (`Refresh All`, `Scan LAN`, `Cloud / QR Setup`, `Pair / BLE`, `+ Add Bulb`, `Export/Import Config`, `About`) e exibe cada lâmpada com **ícones nítidos de lâmpada acesa/apagada**, modelo detectado, status ao vivo, **`Rename` inline** na própria linha (`ENTER` salva, `ESC` cancela), **botão rápido `Turn ON / Turn OFF`**, caixinha `[ ]` para seleção de grupo ou remoção (**`Select All / Deselect All`** + **`Remove Sel`**) e **`Controls >`** (ou duplo clique). A **Tela 2** fica **100% limpa e focada nos controles de iluminação** (sem poluição de botões globais), operando para **uma lâmpada** ou **em paralelo para quaisquer 2+ lâmpadas marcadas** (**`Control Group (N) ->`**), respeitando o `DeviceProfile` individual de cada modelo! Clique em **`<- Bulbs`** a qualquer momento para voltar à Tela 1. Com 2+ lâmpadas, o System Tray ganha submenu **`Bulbs`** + atalhos **`All Bulbs: Turn ON/OFF`**, e a CLI oferece **`bulbs`**, **`bulb-use`**, **`bulb-add`**, **`bulb-rename`**, **`bulb-remove`**, **`--bulb <nome|id|idx|ip>`** e **`--all`**!
* **Brilho Inteligente (Cor RGB, Cena Animada e Branco):** alterar o brilho no modo **Cena** escala o brilho de todas as unidades da animação sem sair da cena para branco estático; no modo **Cor RGB** preserva o matiz; no modo **Branco** ajusta o brilho branco (também disponível via CLI com `bright <1..100>` e saída `--json` / `config-show`).
* **Pareamento Direto pelo PC (Sem App Android/iOS!):** em **`Cloud / QR Setup`** → **`Pair New Bulb ->`** (ou pelo botão **`Pair / BLE`** / CLI `SmartBulbLAN-CLI.exe pair-ble "<SSID>" "<SENHA>"`), o programa detecta a lâmpada piscando via WinRT BLE, cria automaticamente um Asset na sua conta `developer.tuya.com` (7 Data Centers: `us`, `ue`, `eu`, `we`, `in`, `sg`, `cn`), gera um token oficial (`POST /v1.0/iot-03/device-registration/token` com `extension.uuid`), envia seu Wi-Fi 2.4 GHz via **Bluetooth LE** (1 clique em **`1-Click Pair Bulb to Account (Bluetooth - No Phone!)`**) ou **Hotspot AP (v3.5 TLS 1.2 PSK na TCP `6668` + fallback legado UDP `6669`)**, aguarda a lâmpada registrar na nuvem e já preenche automaticamente `Device ID`, `Local Key` (16 chars), `DeviceProfile` e `IP LAN` + protocolo! O botão **`Fetch Devices & Keys`** também busca e preenche automaticamente `Device ID`, `Local Key`, perfil e `IP LAN`.
* **Interface Win32 Nativa + Sliders + Cores Personalizadas Persistentes + `ENTER`:** barras deslizantes (`msctls_trackbar32`), 16 cores personalizadas salvas no JSON, tecla `ENTER` sem beep, tooltips em todos os controles, navegação por teclado (`Tab`) e diagnóstico GATT `0x1910` / leitura e escrita BLE (`0x0003` / `0x0002` / `0x0027`).

---

## Como compilar no Windows 10/11

```powershell
cargo test
cargo build --release
```

Executáveis gerados:
* `target\release\SmartBulbLAN.exe` (Interface Gráfica Win32 **100% portátil** — zero gravações no Registro do Windows e zero pastas em `%LOCALAPPDATA%` — com DPI Per-Monitor v2, instância única e **System Tray** com ícone dinâmico de lâmpada acesa/apagada + ícone 48×48 no balão — clicar no **`[X]`** envia automaticamente para o System Tray, e para fechar permanentemente basta clicar com o botão direito no ícone da bandeja → **`Exit SmartBulb-LAN`**, ou iniciar com `SmartBulbLAN.exe --tray`; também suporta `SmartBulbLAN.exe --ui-audit [relatorio.json]` com medição GDI `DT_CALCRECT`, contraste WCAG, wireframe ASCII 2D e 12 testes interativos)
* `target\release\SmartBulbLAN-CLI.exe` (Linha de Comando com `--json`, `bright`, `config-show`, `cloud-devices --reveal-keys --select`, `pair-ble`, `provision-ap` e ponte opcional `gui` / `--agent-bridge`)

---

## Privacidade e FAQ: É possível obter a `Local Key` 100% offline?

* **100% portátil — zero telemetria, zero servidores intermediários, zero chaves de terceiros no código e zero escritas no Registro do Windows.**
* **Criptografia Windows DPAPI em repouso, Exportar/Importar Config & salvamento atômico:** segredos sensíveis (`local_key`, `cloud_access_secret`, `wifi_password`, `wifi_token`, `qr_access_token`, `qr_refresh_token`) são criptografados automaticamente em repouso no `smartbulb_config.json` via Windows DPAPI nativo (`CryptProtectData`, escopo CurrentUser, fail-closed), mantendo `IP`, `Device ID`, `DeviceProfile` e cores legíveis. Use **`Export Config` / `Import Config`** (na GUI ou via CLI `export-config` / `import-config`) para gerar backups portáteis sem senhas/tokens (mantendo a `local_key` legível para migração, ou backup completo opcional recriptografado automaticamente via DPAPI ao importar). O salvamento é atômico (`MoveFileExW` write-through serializado) e o `smartbulb_debug.log` rotaciona automaticamente em 1 MiB.
* **Criptografia e transporte endurecidos:** o WinHTTP para a Nuvem força **TLS 1.3 preferencial / TLS 1.2 mínimo** (bloqueando SSLv3/TLS 1.0/1.1, redirecionamentos desabilitados e allowlist estrita de domínios oficiais Tuya), com timeouts explícitos, proteção contra injeção CRLF e limite de resposta de 4 MiB. *(O provisionamento AP em `src/tls_psk.rs` usa TLS 1.2 PSK em tempo constante por exigência do firmware `mbedTLS` das lâmpadas TuyaOS.)* Todos os nonces AES-GCM, BLE e handshakes usam o CSPRNG do Windows (`getrandom` / `BCryptGenRandom`), comparações de MAC rodam em tempo constante (`subtle`) e chaves de sessão e segredos são zerados da RAM ao encerrar (`zeroize`). O Named Pipe opcional do `--agent-bridge` aplica DACL restrita somente ao dono e SYSTEM (`D:(A;;GA;;;OW)(A;;GA;;;SY)`).
* Após o primeiro pareamento, você pode clicar em **`Clear Developer Keys (Offline)`** dentro de `Cloud / QR Setup` (ou executar `SmartBulbLAN-CLI.exe cloud-clear`) para apagar suas chaves da nuvem mantendo `IP`, `Device ID`, `Local Key`, `DeviceProfile` e as 16 cores personalizadas para uso **100% offline na LAN**.
* **Por que o 1º pareamento ainda precisa da nuvem Tuya (e não dá para usar uma API local falsa em firmware v3.5 lacrado)?**
  * Toda lâmpada Tuya sai de fábrica com um segredo único de 32 caracteres (**`authkey`**) gravado na flash, conhecido apenas pelo chip e pela Tuya.
  * Na ativação inicial (`tuya.device.active`), firmwares modernos **TuyaOS 3.x / v3.5** exigem **TLS com certificate pinning / TLS-PSK v2** derivado desse `authkey`, e a resposta contendo a `Local Key` precisa vir criptografada/assinada com esse mesmo `authkey`. Sem ele, a lâmpada rejeita qualquer servidor local falso.
  * **Fluxo offline recomendado:** pareie **1 única vez** direto pelo Windows (sem app Android!) → clique em **`Clear Developer Keys (Offline)`** → fixe o IP da lâmpada no DHCP do roteador. Enquanto você não der reset de fábrica na lâmpada, a `Local Key` **não expira** e o controle via LAN funciona 100% offline. *(Você também pode testar bloquear a saída WAN/internet apenas do IP da lâmpada no roteador; alguns firmwares Tuya reiniciam o Wi-Fi periodicamente quando o MQTT fica bloqueado, então vale testar no seu modelo.)*

## Créditos e Agradecimentos

* **Autor e Mantenedor:** [Jaefferson](https://github.com/Jaefferson) — idealização do projeto, direção de produto, testes em hardware real e manutenção.
* **Desenvolvimento Assistido por IA:** Desenvolvido com assistência do **[Antigravity](https://deepmind.google/)** (Google DeepMind) — arquitetura em Rust, implementação e depuração de protocolos, interface Win32/CLI e verificação automatizada.
* **Ecossistema Open-Source Rust (MIT / Apache-2.0 / BSD-3-Clause — lista completa e textos das licenças em [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)):**
  * [RustCrypto](https://github.com/RustCrypto) (`aes`, `aes-gcm`, `cbc`, `md-5`, `sha2`, `hmac`, `p256`, `zeroize`) — primitivas criptográficas em Rust puro, ECDH P-256 e limpeza segura de chaves da RAM.
  * [`ecb`](https://github.com/magic-akari/ecb) (`magic-akari/ecb`, MIT) — modo AES-ECB usado nos protocolos Tuya LAN v3.3/v3.4.
  * [`rust-random`](https://github.com/rust-random) (`getrandom`, `rand_core`) — CSPRNG nativo do sistema para nonces e chaves efêmeras.
  * [`dalek-cryptography/subtle`](https://github.com/dalek-cryptography/subtle) (`subtle`, `BSD-3-Clause`) — verificações criptográficas em tempo constante.
  * [Microsoft `windows-rs`](https://github.com/microsoft/windows-rs) (`windows`) — bindings WinRT para Bluetooth LE no Windows.
  * [`serde`](https://github.com/serde-rs/serde) e [`serde_json`](https://github.com/serde-rs/json) — serialização de configuração e DPs.
  * [`crc32fast`](https://github.com/srijs/rust-crc32fast) — cálculo rápido de CRC32 para o protocolo v3.3.
  * [`qrcode`](https://github.com/kennytm/qrcode-rust) — geração leve de matriz QR Code.
* **Especificações de Protocolo e Comunidade Open-Source:**
  * [TuyaOpen / `tuya-ble-sdk`](https://github.com/tuya/tuya-ble-sdk) e [`tuya-device-sharing-sdk`](https://github.com/tuya/tuya-device-sharing-sdk) — documentação pública do protocolo Bluetooth LE e do protocolo de compartilhamento sob licença MIT.
  * [TinyTuya](https://github.com/jasonacox/tinytuya) (`jasonacox/tinytuya`), [TuyaAPI](https://github.com/codetheweb/tuyapi) e a comunidade [Home Assistant](https://www.home-assistant.io/) / [LocalTuya](https://github.com/rospogrigio/localtuya) — documentação pública e pesquisa comunitária sobre os protocolos Tuya LAN v3.3/v3.4/v3.5 e esquemas de DPs.
  * **IETF RFC 4279 e RFC 5246** — especificação TLS 1.2 Pre-Shared Key (TLS-PSK) implementada em `src/tls_psk.rs`.

## Apoio / Doação (Opcional)

O SmartBulb-LAN é **100% gratuito e open-source** sob licença MIT — sem anúncios, sem telemetria e sem recursos pagos. Se ele ajudar no seu dia a dia, você pode apoiar o projeto dando uma estrela no GitHub ou via [GitHub Sponsors](https://github.com/sponsors/Jaefferson) (também disponível em **`About & Support`** na GUI e no menu de contexto do System Tray).

## Licença
Copyright (c) 2026 **Jaefferson**. Distribuído sob a licença **[MIT](LICENSE)**. Todas as dependências Rust utilizam licenças permissivas (`MIT`, `Apache-2.0`, `BSD-3-Clause`, `Unlicense` e `Unicode-3.0` para proc-macros de compilação) — consulte [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) para o inventário completo, avisos de copyright e textos das licenças redistribuídas.
