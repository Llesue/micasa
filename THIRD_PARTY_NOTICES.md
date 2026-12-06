# Third-party notices

Micasa is MIT licensed. It statically links the components below; no third-party
DLL is shipped or required at runtime.

Where a component is offered under a choice of licenses, Micasa uses it under
the MIT license. Build-time-only components are listed separately and are not
part of the distributed binary.

## Components compiled into `micasa.exe`

| Component | Version | License | Copyright |
|---|---|---|---|
| Little CMS | 2.20 | MIT | Copyright (c) 2023 Marti Maria Saguer |
| lcms2 | 6.3.0 | MIT | Copyright (c) Kornel Lesiński |
| lcms2-sys | 4.2.0 | MIT | Copyright (c) Kornel Lesiński |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton, Josh Triplett |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | Copyright (c) 2017 Frommi, oyvindln, Rich Geldreich |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | Copyright (c) 2016 Jonas Schievink, oyvindln |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | Copyright (c) 2016 Sam Rijs, Alex Crichton |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | Copyright (c) 2014 Alex Crichton |
| simd-adler32 | 0.3.10 | MIT | Copyright (c) 2021 Marvin Countryman |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | Copyright (c) 2019 Daniel "Lokathor" Gee |
| foreign-types | 0.5.0 | MIT OR Apache-2.0 | Copyright (c) 2017 Steven Fackler |
| foreign-types-macros | 0.2.4 | MIT OR Apache-2.0 | Copyright (c) 2017 Steven Fackler |
| foreign-types-shared | 0.3.1 | MIT OR Apache-2.0 | Copyright (c) 2017 Steven Fackler |
| libc | 0.2.191 | MIT OR Apache-2.0 | Copyright (c) The Rust Project Developers |
| windows, windows-* | 0.101.0 | MIT OR Apache-2.0 | Copyright (c) Microsoft Corporation |

Component sources:

- Little CMS: <https://github.com/mm2/Little-CMS>
- lcms2 / lcms2-sys: <https://github.com/kornelski/rust-lcms2>
- flate2: <https://github.com/rust-lang/flate2-rs>
- miniz_oxide: <https://github.com/Frommi/miniz_oxide>
- adler2: <https://github.com/oyvindln/adler2>
- crc32fast: <https://github.com/srijs/rust-crc32fast>
- cfg-if: <https://github.com/rust-lang/cfg-if>
- simd-adler32: <https://github.com/mcountryman/simd-adler32>
- bytemuck: <https://github.com/Lokathor/bytemuck>
- foreign-types: <https://github.com/sfackler/foreign-types>
- libc: <https://github.com/rust-lang/libc>
- windows-rs: <https://github.com/microsoft/windows-rs>

### MIT license

```text
MIT License

Copyright (c) 2023 Marti Maria Saguer
Copyright (c) Kornel Lesiński
Copyright (c) 2014 Alex Crichton
Copyright (c) Josh Triplett
Copyright (c) 2017 Frommi
Copyright (c) oyvindln
Copyright (c) Rich Geldreich
Copyright (c) 2016 Jonas Schievink
Copyright (c) 2016 Sam Rijs
Copyright (c) 2021 Marvin Countryman
Copyright (c) 2019 Daniel "Lokathor" Gee
Copyright (c) 2017 Steven Fackler
Copyright (c) The Rust Project Developers
Copyright (c) Microsoft Corporation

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

## Build-time only (not distributed)

These crates are compiled and executed on the build machine, or target another
platform. They are not part of the Micasa binary:

| Component | Version | License |
|---|---|---|
| cc | 1.13.0 | MIT OR Apache-2.0 |
| find-msvc-tools | 0.1.17 | MIT OR Apache-2.0 |
| jobserver | 0.1.35 | MIT OR Apache-2.0 |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 |
| shlex | 2.0.1 | MIT OR Apache-2.0 |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 |
| quote | 1.0.47 | MIT OR Apache-2.0 |
| syn | 2.0.119, 3.0.10 | MIT OR Apache-2.0 |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| getrandom | 0.4.3 | MIT OR Apache-2.0 |
| r-efi | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
