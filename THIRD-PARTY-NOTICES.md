# Third-party notices

Mahku Docs is licensed under MIT OR Apache-2.0 (see [README.md](README.md#license)). A
binary build of it also contains, or ships next to, software by others. This file says
what that software is and where its licenses are, so a binary release can carry the
attributions those licenses require.

**This is a hand-written summary, not a complete generated notice file.** It covers the
components whose licenses need attention in a binary release. The generated lists it
points to are complete for what they cover, but the full license text of every Rust
crate is not reproduced here. A release that needs a fully generated notice file should
produce one with a tool such as [cargo-about](https://github.com/EmbarkStudios/cargo-about).
Last reviewed for version 0.1.0.

## PDFium (shipped next to the binary)

`libpdfium.so` / `libpdfium.dylib` / `pdfium.dll` is not compiled into `mahku`; it is a
separate library loaded at runtime. The builds come from
[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) (release pinned
in `scripts/fetch-pdfium.sh`). PDFium is BSD-3-Clause ("Copyright 2014 The PDFium
Authors") and statically includes several libraries under their own licenses.

The archive ships all of these texts; `scripts/fetch-pdfium.sh` puts them in
`vendor/pdfium/LICENSE` and `vendor/pdfium/licenses/`, and `scripts/install-linux.sh`
installs them next to the library (`~/.local/lib/mahku-docs/`). **Any distribution of the
library must include those files.** For chromium/8179 they cover:

| Component | License file |
|-----------|--------------|
| PDFium | `licenses/pdfium.txt` (BSD-3-Clause) |
| pdfium-binaries build scripts | `LICENSE` (MIT, Benoit Blanchon) |
| Abseil | `licenses/abseil.txt` (Apache-2.0) |
| Anti-Grain Geometry 2.3 | `licenses/agg23.txt` |
| Dragonbox | `licenses/dragonbox-Apache2-LLVM.txt`, `licenses/dragonbox-Boost.txt` |
| fast_float | `licenses/fast_float.txt` |
| FreeType | `licenses/freetype.txt` (FreeType License) |
| HarfBuzz | `licenses/harfbuzz.txt` |
| Highway | `licenses/highway.txt` |
| ICU | `licenses/icu.txt` (Unicode License) |
| Little CMS | `licenses/lcms.txt` |
| libjpeg-turbo | `licenses/libjpeg_turbo.ijg`, `licenses/libjpeg_turbo.md` |
| OpenJPEG | `licenses/libopenjpeg.txt` |
| libpng | `licenses/libpng.txt` |
| LLVM libc | `licenses/llvm-libc.txt` |
| simdutf | `licenses/simdutf.txt` |
| zlib | `licenses/zlib.txt` |

When the pinned release changes, check the archive's `licenses/` directory and update
this table.

## Rust crates (compiled into the binary)

About 400 crates are compiled in. [docs/licenses/rust-crates.txt](docs/licenses/rust-crates.txt)
lists every crate in the dependency graph for all targets (Linux, macOS, Windows) with
its license expression, generated with `cargo tree` (the command is at the top of that
file). It slightly overcounts: it also lists procedural-macro crates that run at build
time and leave no code in the binary.

By license:

- **MIT and/or Apache-2.0** (the large majority, often with Zlib or others as further
  options). MIT asks that its copyright and permission notice accompany copies;
  Apache-2.0 asks for its license text and any `NOTICE` file.
- **BSD-2-Clause**: `arrayref`, `kamadak-exif`, `mutate_once`. Full texts below; a
  binary release must reproduce them.
- **BSD-3-Clause**: `tiny-skia`, `tiny-skia-path` (also `moxcms` and `pxfm`, which offer
  Apache-2.0 as an alternative). Full text below.
- **ISC**: `libloading`; `inotify`, `inotify-sys` (Linux folder watching). Full texts
  below.
- **Zlib**: `foldhash`, `slotmap` (no notice required in binaries).
- **BSL-1.0**: `clipboard-win`, `error-code` (Windows only), `xxhash-rust` (no notice
  required in binaries).
- **CC0-1.0**: `hexf-parse`, `notify` (public domain dedication).
- **Unicode-3.0** (together with MIT OR Apache-2.0): `unicode-ident`.
- Crates offering a GPL or LGPL option (`self_cell`: Apache-2.0 OR GPL-2.0-only;
  `r-efi`: MIT OR Apache-2.0 OR LGPL-2.1-or-later) are used under their permissive
  option.

### BSD-2-Clause: arrayref

```text
Copyright (c) 2015 David Roundy <roundyd@physics.oregonstate.edu>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the
   distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### BSD-2-Clause: kamadak-exif

```text
Copyright (c) 2016-2023 KAMADA Ken'ichi.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```

### BSD-2-Clause: mutate_once

```text
Copyright (c) 2019 KAMADA Ken'ichi.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```

### BSD-3-Clause: tiny-skia, tiny-skia-path

```text
Copyright (c) 2011 Google Inc. All rights reserved.
Copyright (c) 2020 Yevhenii Reizner All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of the copyright holder nor the names of its
    contributors may be used to endorse or promote products derived
    from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### ISC: libloading

```text
Copyright © 2015, Simonas Kazlauskas

Permission to use, copy, modify, and/or distribute this software for any purpose with or without
fee is hereby granted, provided that the above copyright notice and this permission notice appear
in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```

### ISC: inotify, inotify-sys

Both crates carry the same license text.

```text
Copyright (c) Hanno Braun and contributors

Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```

## Syntax definitions and themes (embedded data)

Code blocks in the Markdown preview are highlighted by iced's highlighter, which uses
[syntect](https://github.com/trishume/syntect) (MIT) with the syntax definitions bundled by
[two-face](https://github.com/CosmicHorrorDev/two-face) (MIT OR Apache-2.0, curated from
[bat](https://github.com/sharkdp/bat)), and syntect's default color themes. These
definitions are compiled into the binary as data and come from many authors under their
own licenses (mostly MIT, some BSD, Apache-2.0 and others).
[docs/licenses/syntax-definitions.md](docs/licenses/syntax-definitions.md) reproduces the
full license text of every bundled syntax and theme, generated from two-face's own
acknowledgement listing.

## Fonts

iced embeds one font, `Iced-Icons.ttf` (a small icon font built with Fontello, distributed
as part of iced under MIT). Text is drawn with the fonts installed on the system; no text
font is bundled.
