# Third-Party Notices

`YZ Sammie roto 2` is licensed under **GPL-3.0** (`LICENSE`), but its complete local runtime combines separately licensed upstream software and on-demand AI model checkpoints downloaded directly by the user. This notice is informational and not legal advice; always verify current upstream license terms before use or redistribution.

## 1. Upstream Runtime & Core Libraries

| Component | Role | License | Upstream |
| --- | --- | --- | --- |
| Sammie-Roto-2 (`v2.5.1`) | AI roto/matting/removal orchestration runtime (downloaded on demand, verified by SHA-256) | GPL-3.0 | https://github.com/Zarxrax/Sammie-Roto-2 |
| Samosa (reference architecture) | Inspiration for headless Qt stubbing & local HTTP session isolation | GPL-3.0 | https://github.com/tenetmotion/Samosa |
| `after-effects-sys` (`=0.4.0`) | Rust FFI bindings for AE Effect / SmartFX / AEGP ABI | MIT / Apache-2.0 | https://crates.io/crates/after-effects-sys |
| `blake3`, `png`, `serde`, `serde_json` | Rust hashing, PNG decoding, and JSON serialization | Apache-2.0 / MIT / CC0-1.0 | https://crates.io |
| `windows-sys`, `embed-resource`, `libc` | Platform OS bindings & Windows resource embedding | MIT / Apache-2.0 | https://crates.io |
| PyTorch & TorchVision | Deep learning inference runtime (installed locally via `uv`) | BSD-3-Clause | https://pytorch.org |
| OpenCV (`opencv-python`) | Image / mask morphological operations | Apache-2.0 | https://github.com/opencv/opencv-python |
| PyAV (`av`), FFmpeg | Video decoding & optional export | BSD-3-Clause / LGPL / GPL | https://github.com/PyAV-Org/PyAV |
| Diffusers, Accelerate, Einops, OpenEXR, Requests, tqdm | Diffusion pipelines, tensor utilities, EXR I/O, HTTP client | Apache-2.0 / MIT / BSD-3-Clause / MPL-2.0 | PyPI |
| PySide6-essentials | Imported by upstream `Sammie-Roto-2` modules (stubbed headlessly at runtime) | LGPL-3.0 | https://www.qt.io/qt-for-python |

## 2. On-Demand AI Model Checkpoints (`Sammie-Roto-2 v2.5.1`)

**Zero model weights are bundled in this repository or in release artifacts.** Every checkpoint below is downloaded directly from its official upstream host on user demand and verified against its exact MD5 checksum before activation.

| Model Key | Category | Filename | Size (bytes) | License | Non-Commercial Gate | Upstream Source |
| --- | --- | --- | ---: | --- | --- | --- |
| `Base` | Segmentation (SAM 2.1 Base+) | `sam2.1_hiera_base_plus.pt` | `323,606,802` | Apache-2.0 | No | https://github.com/facebookresearch/sam2 |
| `Large` | Segmentation (SAM 2.1 Large) | `sam2.1_hiera_large.pt` | `898,083,611` | Apache-2.0 | No | https://github.com/facebookresearch/sam2 |
| `Efficient` | Segmentation (EfficientTAM S 512) | `efficienttam_s_512x512.pt` | `136,379,145` | Apache-2.0 | No | https://huggingface.co/yunyangx/efficient-track-anything |
| `Anime` | Segmentation (SAM 2.1 Anime v1) | `sam2.1_anime_v1.pt` | `323,641,305` | Apache-2.0 | No | https://huggingface.co/Zarxrax/SAM2Anime |
| `matanyone` | Video Matting (MatAnyone v1) | `matanyone.pth` | `141,429,992` | **S-Lab License 1.0** | **Yes (NC only)** | https://github.com/pq-yang/MatAnyone |
| `matanyone2` | Video Matting (MatAnyone 2) | `matanyone2.pth` | `141,429,115` | **S-Lab License 1.0** | **Yes (NC only)** | https://github.com/pq-yang/MatAnyone2 |
| `videomama` | Video Matting (VideoMaMa UNet) | `diffusion_pytorch_model.safetensors` | `6,098,728,544` | **CC BY-NC 4.0** | **Yes (NC only)** | https://huggingface.co/SammyLim/VideoMaMa |
| `svd_vae` | Video Matting (VideoMaMa SVD VAE) | `diffusion_pytorch_model.fp16.safetensors` | `195,531,910` | **Stability AI Community License** | **Yes (Restricted)** | https://huggingface.co/stabilityai/stable-video-diffusion-img2vid-xt |
| `minimax_transformer` | Object Removal (MiniMax Transformer) | `diffusion_pytorch_model.safetensors` | `2,254,157,576` | **CC BY-NC 4.0** | **Yes (NC only)** | https://huggingface.co/zibojia/minimax-remover |
| `minimax_vae` | Object Removal (MiniMax Wan VAE) | `diffusion_pytorch_model.safetensors` | `507,591,892` | **CC BY-NC 4.0** | **Yes (NC only)** | https://huggingface.co/zibojia/minimax-remover |
| `propainter` | Object Removal (ProPainterX Inpaint) | `ProPainter.pth` | `157,780,510` | **S-Lab License 1.0** | **Yes (NC only)** | https://github.com/sczhou/ProPainter |
| `flow_completion` | Object Removal (ProPainterX Flow) | `recurrent_flow_completion.pth` | `20,348,681` | **S-Lab License 1.0** | **Yes (NC only)** | https://github.com/sczhou/ProPainter |
| `memfof` | Object Removal (MEMFOF Optical Flow) | `model.safetensors` | `303,172,564` | BSD-3-Clause | Bundled w/ ProPainterX (NC) | https://huggingface.co/egorchistov/optical-flow-MEMFOF-Tartan-T-TSKH |

Note: `checkpoints/1x_binary_mask_smooth.pth` (97,010 bytes) is shipped inside upstream `Sammie-Roto.zip` (`v2.5.1`) for optional binary mask antialiasing and is not redistributed in this repository.

## 3. Upstream License Reference Links

- Sammie-Roto-2 (GPL-3.0): https://github.com/Zarxrax/Sammie-Roto-2/blob/v2.5.1/LICENSE
- SAM 2 (Apache-2.0): https://github.com/Zarxrax/Sammie-Roto-2/blob/v2.5.1/sam2/LICENSE
- EfficientTAM (Apache-2.0): https://github.com/yformer/EfficientTAM/blob/main/LICENSE
- SAM2Anime (Apache-2.0): https://huggingface.co/Zarxrax/SAM2Anime
- MatAnyone & MatAnyone2 (S-Lab License 1.0): https://github.com/Zarxrax/Sammie-Roto-2/blob/v2.5.1/matanyone/LICENSE
- VideoMaMa (CC BY-NC 4.0): https://github.com/Zarxrax/Sammie-Roto-2/blob/v2.5.1/videomama/License.md
- Stable Video Diffusion VAE (Stability AI Community License): https://huggingface.co/stabilityai/stable-video-diffusion-img2vid-xt/blob/main/LICENSE.md
- MiniMax-Remover (CC BY-NC 4.0): https://github.com/Zarxrax/Sammie-Roto-2/blob/v2.5.1/minimax_remover/LICENSE
- ProPainter / ProPainterX (S-Lab License 1.0): https://github.com/Zarxrax/Sammie-Roto-2/blob/v2.5.1/propainterx/LICENSE
- MEMFOF (BSD-3-Clause): https://huggingface.co/egorchistov/optical-flow-MEMFOF-Tartan-T-TSKH

## 4. Non-Commercial Use Policy

`YZ Sammie roto 2` enforces an explicit user consent gate before downloading or invoking any non-commercial or community-licensed checkpoint (`matanyone`, `matanyone2`, `videomama`, `svd_vae`, `minimax_transformer`, `minimax_vae`, `propainter`, `flow_completion`). Acceptance is recorded locally in `%LOCALAPPDATA%\BAE\YZSammieRoto2\config.json` (or `~/Library/Application Support/BAE/YZSammieRoto2/config.json` on macOS) and can be revoked or cleared at any time.
