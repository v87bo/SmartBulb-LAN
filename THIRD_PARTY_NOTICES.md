# Third-Party Notices & Open-Source Licenses

**SmartBulb-LAN** is licensed under the [MIT License](LICENSE) (Copyright (c) 2026 Jaefferson Queiroz).

This project compiles and links third-party open-source Rust crates (x86_64-pc-windows-msvc target) and implements public IoT/cryptographic protocol specifications. All third-party crates listed below are permissively licensed (MIT, Apache-2.0, BSD-3-Clause, Unlicense, or Unicode-3.0 for compile-time proc-macros). When distributing compiled Windows binaries (SmartBulbLAN.exe / SmartBulbLAN-CLI.exe), include this file alongside LICENSE.

---

## 1. Direct Rust Dependencies (Cargo.toml)

| Crate | Version | License | Copyright / Authors | Repository |
| :--- | :--- | :--- | :--- | :--- |
| `aes` | `0.8.4` | `MIT OR Apache-2.0` | Copyright (c) 2018 Artyom Pavlov | https://github.com/RustCrypto/block-ciphers |
| `aes-gcm` | `0.10.3` | `Apache-2.0 OR MIT` | Copyright (c) 2019 The RustCrypto Project Developers | https://github.com/RustCrypto/AEADs |
| `cbc` | `0.1.2` | `MIT OR Apache-2.0` | Copyright (c) 2018-2022 RustCrypto Developers; Copyright (c) 2018 Artyom Pavlov | https://github.com/RustCrypto/block-modes |
| `crc32fast` | `1.5.5` | `MIT OR Apache-2.0` | Copyright (c) 2018 Sam Rijs, Alex Crichton and contributors | https://github.com/srijs/rust-crc32fast |
| `ecb` | `0.1.2` | `MIT` | Copyright (c) magic-akari | https://github.com/magic-akari/ecb |
| `getrandom` | `0.2.17` | `MIT OR Apache-2.0` | Copyright (c) 2018-2024 The rust-random Project Developers; Copyright (c) 2014 The Rust Project Developers | https://github.com/rust-random/getrandom |
| `hmac` | `0.12.1` | `MIT OR Apache-2.0` | Copyright (c) 2017 Artyom Pavlov | https://github.com/RustCrypto/MACs |
| `md-5` | `0.10.6` | `MIT OR Apache-2.0` | Copyright (c) 2006-2009 Graydon Hoare; Copyright (c) 2009-2013 Mozilla Foundation | https://github.com/RustCrypto/hashes |
| `p256` | `0.13.2` | `Apache-2.0 OR MIT` | Copyright (c) 2020-2023 RustCrypto Developers | https://github.com/RustCrypto/elliptic-curves/tree/master/p256 |
| `qrcode` | `0.14.1` | `MIT OR Apache-2.0` | Copyright (c) 2016 kennytm | https://github.com/kennytm/qrcode-rust |
| `rand_core` | `0.6.4` | `MIT OR Apache-2.0` | Copyright 2018 Developers of the Rand project; Copyright (c) 2014 The Rust Project Developers | https://github.com/rust-random/rand |
| `serde` | `1.0.229` | `MIT OR Apache-2.0` | Authors: Erick Tryzelaar, David Tolnay | https://github.com/serde-rs/serde |
| `serde_json` | `1.0.154` | `MIT OR Apache-2.0` | Authors: Erick Tryzelaar, David Tolnay | https://github.com/serde-rs/json |
| `sha2` | `0.10.9` | `MIT OR Apache-2.0` | Copyright (c) 2006-2009 Graydon Hoare; Copyright (c) 2009-2013 Mozilla Foundation | https://github.com/RustCrypto/hashes |
| `subtle` | `2.6.1` | `BSD-3-Clause` | Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence. All rights reserved.; Copyright (c) 2016-2024 Isis Agora Lovecruft. All rights reserved. | https://github.com/dalek-cryptography/subtle |
| `windows` | `0.58.0` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `zeroize` | `1.9.2` | `Apache-2.0 OR MIT` | Copyright (c) 2018-2026 The RustCrypto Project Developers | https://github.com/RustCrypto/utils |

## 2. Transitive Rust Dependencies (Cargo.lock — Windows x86_64-pc-windows-msvc)

| Crate | Version | License | Copyright / Authors | Repository |
| :--- | :--- | :--- | :--- | :--- |
| `aead` | `0.5.2` | `MIT OR Apache-2.0` | Copyright (c) 2019 The RustCrypto Project Developers; Copyright (c) 2019 MobileCoin, LLC | https://github.com/RustCrypto/traits |
| `base16ct` | `0.2.0` | `Apache-2.0 OR MIT` | Copyright (c) 2014 Steve "Sc00bz" Thomas (steve at tobtu dot com); Copyright (c) 2022 The RustCrypto Project Developers | https://github.com/RustCrypto/formats/tree/master/base16ct |
| `block-buffer` | `0.10.4` | `MIT OR Apache-2.0` | Copyright (c) 2018-2019 The RustCrypto Project Developers | https://github.com/RustCrypto/utils |
| `block-padding` | `0.3.3` | `MIT OR Apache-2.0` | Copyright (c) 2018-2019 The RustCrypto Project Developers | https://github.com/RustCrypto/utils |
| `cfg-if` | `1.0.5` | `MIT OR Apache-2.0` | Copyright (c) 2014 Alex Crichton | https://github.com/rust-lang/cfg-if |
| `cipher` | `0.4.4` | `MIT OR Apache-2.0` | Copyright (c) 2016-2020 RustCrypto Developers | https://github.com/RustCrypto/traits |
| `const-oid` | `0.9.6` | `Apache-2.0 OR MIT` | Copyright (c) 2020-2022 The RustCrypto Project Developers | https://github.com/RustCrypto/formats/tree/master/const-oid |
| `cpufeatures` | `0.2.17` | `MIT OR Apache-2.0` | Copyright (c) 2020-2025 The RustCrypto Project Developers | https://github.com/RustCrypto/utils |
| `crypto-bigint` | `0.5.5` | `Apache-2.0 OR MIT` | Copyright (c) 2021 The RustCrypto Project Developers | https://github.com/RustCrypto/crypto-bigint |
| `crypto-common` | `0.1.7` | `MIT OR Apache-2.0` | Copyright (c) 2021 RustCrypto Developers | https://github.com/RustCrypto/traits |
| `ctr` | `0.9.2` | `MIT OR Apache-2.0` | Copyright (c) 2018-2022 RustCrypto Developers; Copyright (c) 2018 Artyom Pavlov | https://github.com/RustCrypto/block-modes |
| `der` | `0.7.10` | `Apache-2.0 OR MIT` | Copyright (c) 2020-2023 The RustCrypto Project Developers | https://github.com/RustCrypto/formats/tree/master/der |
| `digest` | `0.10.7` | `MIT OR Apache-2.0` | Copyright (c) 2017 Artyom Pavlov | https://github.com/RustCrypto/traits |
| `elliptic-curve` | `0.13.8` | `Apache-2.0 OR MIT` | Copyright (c) 2020-2022 RustCrypto Developers | https://github.com/RustCrypto/traits/tree/master/elliptic-curve |
| `ff` | `0.13.1` | `MIT/Apache-2.0` | Copyright (c) 2017 Sean Bowe | https://github.com/zkcrypto/ff |
| `generic-array` | `0.14.7` | `MIT` | Copyright (c) 2015 Bartłomiej Kamiński | https://github.com/fizyk20/generic-array.git |
| `ghash` | `0.5.1` | `Apache-2.0 OR MIT` | Copyright (c) 2019 RustCrypto Developers | https://github.com/RustCrypto/universal-hashes |
| `group` | `0.13.0` | `MIT/Apache-2.0` | Authors: Sean Bowe, Jack Grigg | https://github.com/zkcrypto/group |
| `hkdf` | `0.12.4` | `MIT OR Apache-2.0` | Copyright (c) 2015-2018 Vlad Filippov; Copyright (c) 2018-2021 RustCrypto Developers | https://github.com/RustCrypto/KDFs/ |
| `inout` | `0.1.4` | `MIT OR Apache-2.0` | Copyright (c) 2022 The RustCrypto Project Developers; Copyright (c) 2022 Artyom Pavlov | https://github.com/RustCrypto/utils |
| `itoa` | `1.0.19` | `MIT OR Apache-2.0` | Authors: David Tolnay | https://github.com/dtolnay/itoa |
| `memchr` | `2.8.3` | `Unlicense OR MIT` | Copyright (c) 2015 Andrew Gallant | https://github.com/BurntSushi/memchr |
| `opaque-debug` | `0.3.1` | `MIT OR Apache-2.0` | Copyright (c) 2018-2024 The RustCrypto Project Developers | https://github.com/RustCrypto/utils |
| `polyval` | `0.6.2` | `Apache-2.0 OR MIT` | Copyright (c) 2019-2023 RustCrypto Developers | https://github.com/RustCrypto/universal-hashes |
| `primeorder` | `0.13.6` | `Apache-2.0 OR MIT` | Copyright (c) 2020-2023 RustCrypto Developers | https://github.com/RustCrypto/elliptic-curves/tree/master/primeorder |
| `proc-macro2` | `1.0.107` | `MIT OR Apache-2.0` | Authors: David Tolnay, Alex Crichton | https://github.com/dtolnay/proc-macro2 |
| `quote` | `1.0.47` | `MIT OR Apache-2.0` | Authors: David Tolnay | https://github.com/dtolnay/quote |
| `sec1` | `0.7.3` | `Apache-2.0 OR MIT` | Copyright (c) 2021-2022 The RustCrypto Project Developers | https://github.com/RustCrypto/formats/tree/master/sec1 |
| `serde_core` | `1.0.229` | `MIT OR Apache-2.0` | Authors: Erick Tryzelaar, David Tolnay | https://github.com/serde-rs/serde |
| `serde_derive` | `1.0.229` | `MIT OR Apache-2.0` | Authors: Erick Tryzelaar, David Tolnay | https://github.com/serde-rs/serde |
| `syn` | `2.0.119` | `MIT OR Apache-2.0` | Authors: David Tolnay | https://github.com/dtolnay/syn |
| `syn` | `3.0.10` | `MIT OR Apache-2.0` | Authors: David Tolnay | https://github.com/dtolnay/syn |
| `typenum` | `1.20.1` | `MIT OR Apache-2.0` | Copyright (c) 2014 Paho Lurie-Gregg | https://github.com/paholg/typenum |
| `unicode-ident` | `1.0.27` | `(MIT OR Apache-2.0) AND Unicode-3.0` | Authors: David Tolnay | https://github.com/dtolnay/unicode-ident |
| `universal-hash` | `0.5.1` | `MIT OR Apache-2.0` | Copyright (c) 2019-2020 RustCrypto Developers | https://github.com/RustCrypto/traits |
| `version_check` | `0.9.5` | `MIT/Apache-2.0` | Copyright (c) 2017-2018 Sergio Benitez | https://github.com/SergioBenitez/version_check |
| `windows_x86_64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `windows-core` | `0.58.0` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `windows-implement` | `0.58.0` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `windows-interface` | `0.58.0` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `windows-result` | `0.2.0` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `windows-strings` | `0.1.0` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `windows-targets` | `0.52.6` | `MIT OR Apache-2.0` | Copyright (c) Microsoft Corporation. | https://github.com/microsoft/windows-rs |
| `zmij` | `1.0.23` | `MIT` | Authors: David Tolnay | https://github.com/dtolnay/zmij |

---

## 3. Protocol Specifications & Community Research Acknowledgments

All source code under `src/` was written from scratch in pure Rust. No third-party source files were copied; protocol interoperability was implemented from public specifications and open-source community documentation:

* **TuyaOpen / `tuya-ble-sdk`** (https://github.com/tuya/tuya-ble-sdk) — public Bluetooth LE GATT protocol and AP provisioning documentation.
* **Tuya `tuya-device-sharing-sdk`** (https://github.com/tuya/tuya-device-sharing-sdk, MIT License) — public QR device-sharing API protocol documentation (used strictly in BYOC mode; zero third-party Client IDs or Schemas bundled).
* **Tuya IoT Developer Platform OpenAPI** (https://developer.tuya.com/) — official public REST OpenAPI v1.0 / v2.0 documentation (used strictly in BYOK mode).
* **TinyTuya** (https://github.com/jasonacox/tinytuya, MIT License), **TuyaAPI** (https://github.com/codetheweb/tuyapi, MIT License), and **Home Assistant / LocalTuya** (https://github.com/rospogrigio/localtuya, community documentation) — public documentation of Tuya LAN v3.3/v3.4/v3.5 wire framing and standard light DP schemas (`v1`/`v2`).
* **IETF RFC 4279 & RFC 5246** — TLS 1.2 Pre-Shared Key (TLS-PSK) cipher suite and handshake specification implemented in `src/tls_psk.rs`.
* **Microsoft Windows Win32 / WinHTTP / WinRT APIs** — native OS libraries dynamically linked at runtime on Windows 10/11.

---

## 4. Full License Texts Required for Binary Redistribution

### A. BSD-3-Clause License (subtle v2.6.1)

```text
Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence. All rights reserved.
Copyright (c) 2016-2024 Isis Agora Lovecruft. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED
TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### B. MIT License (applicable to all MIT and dual-licensed MIT OR Apache-2.0 crates above)

```text
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### C. Unicode License v3 (compile-time proc-macro dependency unicode-ident v1.0.27)

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

### D. Apache License, Version 2.0 (alternative license for dual-licensed MIT OR Apache-2.0 crates)

All dual-licensed crates above are selected under their MIT option for this MIT-licensed distribution; full Apache-2.0 text is also available at https://www.apache.org/licenses/LICENSE-2.0.
