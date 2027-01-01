# Notices for YZ Sammie roto 2

`YZ Sammie roto 2` (`YZ_SammieRoto2`) is a free, open-source, non-commercial BetterEffects (BAE) effect plug-in and interactive rotoscoping companion built by `YZ Tools`.

This project is licensed under the **GNU General Public License version 3.0** (`LICENSE`), matching upstream `Sammie-Roto-2` and `Samosa`.

## Upstream Projects & Attribution

### 1. Sammie-Roto-2 (`Zarxrax/Sammie-Roto-2`)

- **Project**: Sammie-Roto-2
- **Author / Maintainers**: Zarxrax and contributors
- **Repository**: https://github.com/Zarxrax/Sammie-Roto-2
- **License**: GNU General Public License version 3.0 (GPL-3.0)
- **Pinned Upstream Release**: `v2.5.1` (published 2026-11-21)
- **Pinned Commit**: `2db86bfb35e64ca9658faf11bf4aafe0db3d3878`
- **Pinned Release Archive**: `https://github.com/Zarxrax/Sammie-Roto-2/releases/download/v2.5.1/Sammie-Roto.zip`
- **Archive Size**: `7,116,934` bytes
- **Archive SHA-256**: `c921688a755581b7b3b12bd27894f082ea344b2bd39f8002f03bd23bed207cbd`

`YZ Sammie roto 2` source repositories and release packages **do not embed or redistribute** the `Sammie-Roto-2` source tree or any third-party AI model checkpoints. Instead, the local installer / runtime bootstrapper downloads the pinned `v2.5.1` archive directly from upstream GitHub, verifies its SHA-256 checksum, extracts it into the user's local runtime directory (`%LOCALAPPDATA%\BAE\YZSammieRoto2\runtime\Sammie-Roto-2\` on Windows, `~/Library/Application Support/BAE/YZSammieRoto2/runtime/Sammie-Roto-2/` on macOS), and invokes its Python modules headlessly via `sr2_worker`.

### 2. Samosa (`tenetmotion/Samosa`)

- **Project**: Samosa (After Effects integration for Sammie-Roto-2)
- **Author / Maintainers**: Tenet / Samosa contributors
- **Repository**: https://github.com/tenetmotion/Samosa
- **License**: GNU General Public License version 3.0 (GPL-3.0)

`YZ Sammie roto 2` was inspired by Samosa's headless local-service bridge design for `Sammie-Roto-2` (including headless Qt progress-dialog stubbing and per-session directory isolation). All Rust `.aex`/`.plugin` code, Python worker modules, and the Interactive Roto Studio web UI in this repository are freshly written for BAE's SmartFX/AEGP pipeline and released under GPL-3.0.

## Non-Commercial & Third-Party Model Disclaimer

While this plug-in's code and `Sammie-Roto-2` are licensed under GPL-3.0, several optional AI models downloaded on demand by the user are governed by **non-commercial or community licenses** (including **S-Lab License 1.0** for MatAnyone / MatAnyone2 / ProPainterX, **CC BY-NC 4.0** for VideoMaMa and MiniMax-Remover, and the **Stability AI Community License** for the SVD VAE).

- No model weights are bundled in this repository or in release archives.
- Users must explicitly review and accept the applicable non-commercial / restricted license terms before downloading or executing any restricted model.
- Do not infer commercial-use permission from installing or running this plug-in. Consult the original upstream model authors for commercial licensing inquiries.
- See `THIRD_PARTY_NOTICES.md` for the complete per-model and per-dependency license table.

## Trademarks & Host Compatibility

- BetterEffects (BAE) is an independent motion-graphics host project (`https://github.com/FELIXDAD/BetterEffects`).
- Adobe and After Effects are trademarks of Adobe Inc. `YZ Sammie roto 2` is not affiliated with, sponsored by, or endorsed by Adobe Inc., Tenet, or the Sammie-Roto-2 maintainers.
- No Adobe SDK headers, icons, sample projects, or binaries are bundled in this repository. The native Rust plug-in uses the open-source `after-effects-sys` crate and clean-room PiPL resource generators.
