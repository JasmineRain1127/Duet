# Third-party notices

Duet's original code is available under the [MIT License](LICENSE). This document credits code adaptations, documentation, selected dependencies and optional integrations. Third-party works retain their respective copyright notices and license terms.

## 1. codexU

[shanggqm/codexU](https://github.com/shanggqm/codexU) · [941a54d8acd1e0cac26e71973da507c0daa15533 license](https://github.com/shanggqm/codexU/blob/941a54d8acd1e0cac26e71973da507c0daa15533/LICENSE)

Adapted Codex quota queries through `codex app-server` and normalization of rollout token counts. See [`codex_quota.rs`](crates/duet-core/src/codex_quota.rs) and [`codex_usage.rs`](crates/duet-core/src/codex_usage.rs).

```text
MIT License

Copyright (c) 2026 Guomeiqing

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

## 2. CC Switch

[farion1231/cc-switch](https://github.com/farion1231/cc-switch) · [92d69a079f263b57784614626186cc32ea881e9d license](https://github.com/farion1231/cc-switch/blob/92d69a079f263b57784614626186cc32ea881e9d/LICENSE)

Ported parts of Antigravity [quota](crates/duet-core/src/agy_quota.rs) and [usage](crates/duet-core/src/agy_usage.rs) parsing, [Skills discovery and sharing](crates/duet-core/src/skills.rs) and [MCP configuration](crates/duet-core/src/mcp.rs). Its UI components also informed the dashboard.

```text
MIT License

Copyright (c) 2025 Jason Young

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

## 3. CodexBar

[steipete/CodexBar](https://github.com/steipete/CodexBar) · [a26ca57b518667a659d69524c473af2735069612 license](https://github.com/steipete/CodexBar/blob/a26ca57b518667a659d69524c473af2735069612/LICENSE)

Used the [Antigravity documentation](https://github.com/steipete/CodexBar/blob/a26ca57b518667a659d69524c473af2735069612/docs/antigravity.md) as a reference for the `agy` CLI subprocess, including its auto-update flag, timeout and output limit.

```text
MIT License

Copyright (c) 2026 Peter Steinberger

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

## 4. jieba-rs

[messense/jieba-rs](https://github.com/messense/jieba-rs) · [v0.8.1 license](https://github.com/messense/jieba-rs/blob/v0.8.1/LICENSE)

Rust dependency for local Chinese word segmentation in the [message word cloud](crates/duet-core/src/insights/cloud.rs).

```text
MIT License

Copyright (c) 2018 - 2019 messense
Copyright (c) 2019 Paul Meng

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

## 5. codex-agy-bridge

[varadfromeast/codex-agy-bridge](https://github.com/varadfromeast/codex-agy-bridge) · [upstream license](https://github.com/varadfromeast/codex-agy-bridge/blob/main/LICENSE)

Optional external MCP server. [Bridge settings](crates/duet-core/src/bridge.rs) can configure `uvx codex-agy-bridge@latest` for Codex. The package is downloaded separately at runtime. The notice below covers the upstream version consulted for this release. Check the installed version for changes.

```text
MIT License

Copyright (c) 2026 Varad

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

## 6. Lucide and Feather

The UI imports icons from [Lucide](https://github.com/lucide-icons/lucide). The license included with `lucide-react` 1.84.0 also credits [Feather](https://github.com/feathericons/feather).

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The following Lucide icons are derived from the Feather project:

airplay, alert-circle, alert-octagon, alert-triangle, aperture, arrow-down-circle, arrow-down-left, arrow-down-right, arrow-down, arrow-left-circle, arrow-left, arrow-right-circle, arrow-right, arrow-up-circle, arrow-up-left, arrow-up-right, arrow-up, at-sign, calendar, cast, check, chevron-down, chevron-left, chevron-right, chevron-up, chevrons-down, chevrons-left, chevrons-right, chevrons-up, circle, clipboard, clock, code, columns, command, compass, corner-down-left, corner-down-right, corner-left-down, corner-left-up, corner-right-down, corner-right-up, corner-up-left, corner-up-right, crosshair, database, divide-circle, divide-square, dollar-sign, download, external-link, feather, frown, hash, headphones, help-circle, info, italic, key, layout, life-buoy, link-2, link, loader, lock, log-in, log-out, maximize, meh, minimize, minimize-2, minus-circle, minus-square, minus, monitor, moon, more-horizontal, more-vertical, move, music, navigation-2, navigation, octagon, pause-circle, percent, plus-circle, plus-square, plus, power, radio, rss, search, server, share, shopping-bag, sidebar, smartphone, smile, square, table-2, tablet, target, terminal, trash-2, trash, triangle, tv, type, upload, x-circle, x-octagon, x-square, x, zoom-in, zoom-out

The MIT License (MIT) (for the icons listed above)

Copyright (c) 2013-present Cole Bemis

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

## Frameworks, data and interoperability

- The app uses the [Tauri](https://github.com/tauri-apps/tauri) desktop framework and follows the [create-tauri-app](https://github.com/tauri-apps/create-tauri-app) React and TypeScript template. The desktop icons are generated from [Duet's SVG](src/assets/duet-icon.svg) using the Tauri CLI.
- [Models.dev](https://models.dev/) supplies a public model price catalog. [OpenAI pricing](https://developers.openai.com/api/docs/pricing) informs the bundled fallback rates. These rates are used for estimates.
- Codex, Antigravity and PINland are separate products. Duet interoperates with local installations. The Skills guide contains short display descriptions and identifiers for discovery. It does not ship the referenced plugins or their instructions.
- The collaboration viewer reads an external progress file. It does not distribute the external automation system or [Beads](https://github.com/steveyegge/beads).

## Direct dependencies

The versions below are for this source release, including build and test tools. Each package link leads to the published distribution. License labels come from the packages' manifests. Refer to the license files in those distributions for details. The full dependency graphs are recorded in [Cargo.lock](Cargo.lock) and [pnpm-lock.yaml](pnpm-lock.yaml).

### Rust

| Package | Version | Declared license |
| --- | --- | --- |
| [anyhow](https://crates.io/crates/anyhow/1.0.105) | 1.0.105 | MIT OR Apache-2.0 |
| [block2](https://crates.io/crates/block2/0.6.2) | 0.6.2 | MIT |
| [chrono](https://crates.io/crates/chrono/0.4.45) | 0.4.45 | MIT OR Apache-2.0 |
| [clap](https://crates.io/crates/clap/4.6.10) | 4.6.10 | MIT OR Apache-2.0 |
| [dirs](https://crates.io/crates/dirs/5.0.1) | 5.0.1 | MIT OR Apache-2.0 |
| [jieba-rs](https://crates.io/crates/jieba-rs/0.8.1) | 0.8.1 | MIT |
| [memchr](https://crates.io/crates/memchr/2.8.3) | 2.8.3 | Unlicense OR MIT |
| [objc2](https://crates.io/crates/objc2/0.6.5) | 0.6.5 | MIT |
| [objc2-app-kit](https://crates.io/crates/objc2-app-kit/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [objc2-core-foundation](https://crates.io/crates/objc2-core-foundation/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [objc2-foundation](https://crates.io/crates/objc2-foundation/0.3.2) | 0.3.2 | MIT |
| [objc2-quartz-core](https://crates.io/crates/objc2-quartz-core/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [rusqlite](https://crates.io/crates/rusqlite/0.32.1) | 0.32.1 | MIT |
| [serde](https://crates.io/crates/serde/1.0.229) | 1.0.229 | MIT OR Apache-2.0 |
| [serde_json](https://crates.io/crates/serde_json/1.0.154) | 1.0.154 | MIT OR Apache-2.0 |
| [sha2](https://crates.io/crates/sha2/0.10.9) | 0.10.9 | MIT OR Apache-2.0 |
| [tauri](https://crates.io/crates/tauri/2.13.0) | 2.13.0 | Apache-2.0 OR MIT |
| [tauri-build](https://crates.io/crates/tauri-build/2.8.0) | 2.8.0 | Apache-2.0 OR MIT |
| [tauri-plugin-notification](https://crates.io/crates/tauri-plugin-notification/2.8.1) | 2.8.1 | Apache-2.0 OR MIT |
| [tauri-plugin-opener](https://crates.io/crates/tauri-plugin-opener/2.7.3) | 2.7.3 | Apache-2.0 OR MIT |
| [tempfile](https://crates.io/crates/tempfile/3.27.0) | 3.27.0 | MIT OR Apache-2.0 |
| [thiserror](https://crates.io/crates/thiserror/1.0.69) | 1.0.69 | MIT OR Apache-2.0 |
| [tokio](https://crates.io/crates/tokio/1.54.1) | 1.54.1 | MIT |
| [toml_edit](https://crates.io/crates/toml_edit/0.22.27) | 0.22.27 | MIT OR Apache-2.0 |
| [tracing](https://crates.io/crates/tracing/0.1.44) | 0.1.44 | MIT |
| [url](https://crates.io/crates/url/2.5.9) | 2.5.9 | MIT OR Apache-2.0 |
| [zstd](https://crates.io/crates/zstd/0.13.6) | 0.13.6 | BSD-3-Clause |

### Frontend and tooling

| Package | Version | Declared license |
| --- | --- | --- |
| [@tailwindcss/vite](https://www.npmjs.com/package/@tailwindcss/vite/v/4.3.5) | 4.3.5 | MIT |
| [@tanstack/react-query](https://www.npmjs.com/package/@tanstack/react-query/v/5.108.4) | 5.108.4 | MIT |
| [@tauri-apps/api](https://www.npmjs.com/package/@tauri-apps/api/v/2.13.0) | 2.13.0 | Apache-2.0 OR MIT |
| [@tauri-apps/cli](https://www.npmjs.com/package/@tauri-apps/cli/v/2.13.0) | 2.13.0 | Apache-2.0 OR MIT |
| [@tauri-apps/plugin-notification](https://www.npmjs.com/package/@tauri-apps/plugin-notification/v/2.8.1) | 2.8.1 | MIT OR Apache-2.0 |
| [@tauri-apps/plugin-opener](https://www.npmjs.com/package/@tauri-apps/plugin-opener/v/2.7.3) | 2.7.3 | MIT OR Apache-2.0 |
| [@types/react](https://www.npmjs.com/package/@types/react/v/19.3.3) | 19.3.3 | MIT |
| [@types/react-dom](https://www.npmjs.com/package/@types/react-dom/v/19.3.0) | 19.3.0 | MIT |
| [@vitejs/plugin-react](https://www.npmjs.com/package/@vitejs/plugin-react/v/6.3.0) | 6.3.0 | MIT |
| [clsx](https://www.npmjs.com/package/clsx/v/2.1.1) | 2.1.1 | MIT |
| [lucide-react](https://www.npmjs.com/package/lucide-react/v/1.84.0) | 1.84.0 | ISC |
| [react](https://www.npmjs.com/package/react/v/19.3.1) | 19.3.1 | MIT |
| [react-dom](https://www.npmjs.com/package/react-dom/v/19.3.1) | 19.3.1 | MIT |
| [tailwind-merge](https://www.npmjs.com/package/tailwind-merge/v/3.7.1) | 3.7.1 | MIT |
| [tailwindcss](https://www.npmjs.com/package/tailwindcss/v/4.3.5) | 4.3.5 | MIT |
| [typescript](https://www.npmjs.com/package/typescript/v/6.0.3) | 6.0.3 | Apache-2.0 |
| [vite](https://www.npmjs.com/package/vite/v/8.4.0) | 8.4.0 | MIT |
