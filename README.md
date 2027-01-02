# YZ Sammie roto 2 Plug-in for BAE & Compatible Hosts (Windows x64 / macOS arm64)

**`YZ Tools` / `YZ Sammie roto 2`** -- 面向 BetterEffects（BAE）及兼容 `.aex` / `.plugin` 宿主的 AI 交互式抠像、视频精细 Matting 与物体消除效果插件（Windows `YZSammieRoto2.aex` / macOS `YZSammieRoto2.plugin`）。

- **仓库 / Repository**：<https://github.com/LEAFCHINA/yz-sammie-roto-2>
- **发布 / Releases**：<https://github.com/LEAFCHINA/yz-sammie-roto-2/releases>
- **使用教程 / Usage Guide**：[docs/USAGE_GUIDE.md](docs/USAGE_GUIDE.md)（3 分钟上手、五大实战工作流、12 项参数详解与 FAQ）
- **许可证 / License**：GNU General Public License v3.0（GPL-3.0，见 [LICENSE](LICENSE)）

![YZ Sammie roto 2 Preview](docs/images/sammie_roto_2_preview.png)

采用 **Rust 原生效果插件外壳 + 独立本机 Python HTTP 守护进程 + 离线交互式 Roto Studio 网页工作台** 架构：无需 Node.js、无需 CEP/CEF、零外网 CDN、零 Adobe SDK 头文件。所有交互式点选追踪、Matting、物体消除与模型管理都在独立本机窗口中完成，结果按会话目录写入磁盘并通过 `GuidMixInPtr` 自动通知 BAE 精确刷新缓存。

> **重要许可与非商业提示 / License & Non-Commercial Notice**
>
> - 本项目代码遵循 **GPL-3.0** 开源发布，与上游 [Zarxrax/Sammie-Roto-2](https://github.com/Zarxrax/Sammie-Roto-2) 和 [tenetmotion/Samosa](https://github.com/tenetmotion/Samosa) 保持一致。
> - **仓库与发布包均不包含任何模型权重**，也不再分发上游 `Sammie-Roto-2` 源码。运行时由安装脚本或后台引导程序从上游官方 Release 下载固定版本 `v2.5.1`（并校验 SHA-256），AI 模型权重由用户在需要时按需下载至外部模型目录。
> - 部分可选模型（`MatAnyone` / `MatAnyone2` / `VideoMaMa` / `MiniMax-Remover` / `ProPainterX`）受 **S-Lab License 1.0**、**CC BY-NC 4.0** 或 **Stability AI Community License** 约束，**仅限非商业或受限用途**。插件内置明确的许可确认弹窗，未经用户同意不会下载或运行受限模型。详情见 [NOTICE.md](NOTICE.md) 与 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

---

## 功能特性

- **原生 SmartFX + AEGP 素材发现**：自动读取图层源文件路径、入点、时长、偏移、拉伸系数及合成帧率；纯色层、合成层或无文件路径图层自动降级并提示在 Studio 中手动选择视频或图像序列。
- **实时多 bit 深度合成**：完整支持 8 bpc（`0..=255`）、16 bpc（AE `0..=32768`）与 32 bpc 浮点 HDR（无截断直通 RGB；物体消除画面在 32f 下自动执行 sRGB -> Linear 转换）。
- **实时后期调整零重算**：16 帧 LRU 内存缓存配合 `Choke / Grow`、`Feather`、`Edge Contrast`、`Invert Matte` 与 `Overlay Opacity %`，无需重新推理即可实时微调边缘。
- **零导出直回 BAE 闭环**：工作台右上角常驻 **完成并返回 BAE** 按钮，点击即可确认同步（递增 `revision` 刷新 `GuidMixInPtr`）并自动切回 BAE 窗口，无需手动导出序列，当前图层直接出透明通道抠像或物体消除结果。
- **智能双目录与轻重分离**：插件通过 `AEGP_GetProjectPath` 自动识别工程是否已保存。已保存工程在工程同级创建 `YZ_SammieRoto2/<session_id>/` 仅存放轻量结果（遮罩、精细 Alpha、物体移除结果与打点，工程拷走自动相对找回、零丢链），大体积解码帧 `frames/` 留在本地临时缓存 `%LOCALAPPDATA%\BAE\YZSammieRoto2\frames_cache\` 不撑爆工程目录；未保存工程落入 `sessions/` 临时目录，保存后重开工作台自动平滑迁入工程目录。导出页签默认目录自动指向 `<工程目录>/YZ_SammieRoto2_Exports/`（未保存走 `<data_dir>/exports/<session_id>/`）。
- **安全直通与缓存一致性**：新建效果未生成遮罩时直通源画面（不会变黑）；Studio 每次更新自动递增 `session_state.json` 的 `revision`，并通过 `GuidMixInPtr` 触发 BAE 精准失效缓存。
- **独立离线 Roto Studio**：支持左键正点（`+`）、右键负点（`-`）、多对象管理、时间线拖拽与出入点、帧对比视图切换、模型下载进度与取消按钮、非商业许可确认弹窗，优先以 Edge / Chrome `--app=` 独立窗口打开。
- **全自动中英文双语**：遵循 `YZ_SR2_LANG` -> BAE `preferences.json`（`appearance.language`）-> 环境变量 -> `PF_AppGetLanguage` -> 系统区域设置；12 个参数与原生 Win32 帮助/状态窗同步切换。
- **无控制台单实例守护进程**：Windows 通过 `CreateProcessW`（`bInheritHandles = 0` + `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`）拉起，命名互斥锁保证单实例，不卡死 `bae-aex-runner`；macOS 使用 `setsid` 与 `fcntl.flock`；默认空闲超时自动退出。
- **原生帮助与模型弹窗**：点击效果标题栏 **选项... / Options...** 或参数 `#12` **帮助与模型** 可查看版本、守护进程/GPU 状态、固定运行时状态、全部 13 个模型下载状态、本地路径及许可说明（添加效果时不会自动弹出）。

---

## BYO 模型清单（按需下载，`Sammie-Roto-2 v2.5.1`）

所有权重存放于 `<base_dir>/models/`（默认在系统盘，可通过 `-ModelsDir` / `--models` 或 `YZ_SR2_MODELS_DIR` 自定义），下载时执行 MD5 校验与原子 `.part` 重命名。

| 模型键 | 类别 | 文件名 | 大小（字节） | 许可证 | 非商业门禁 |
| --- | --- | --- | ---: | --- | --- |
| `Base` | 分割（SAM 2.1 Base+） | `sam2.1_hiera_base_plus.pt` | `323,606,802` | Apache-2.0 | 否 |
| `Large` | 分割（SAM 2.1 Large） | `sam2.1_hiera_large.pt` | `898,083,611` | Apache-2.0 | 否 |
| `Efficient` | 分割（EfficientTAM S 512） | `efficienttam_s_512x512.pt` | `136,379,145` | Apache-2.0 | 否 |
| `Anime` | 分割（SAM 2.1 Anime v1） | `sam2.1_anime_v1.pt` | `323,641,305` | Apache-2.0 | 否 |
| `matanyone` | 精细抠像（MatAnyone v1） | `matanyone.pth` | `141,429,992` | **S-Lab License 1.0** | **是** |
| `matanyone2` | 精细抠像（MatAnyone 2） | `matanyone2.pth` | `141,429,115` | **S-Lab License 1.0** | **是** |
| `videomama` | 精细抠像（VideoMaMa UNet） | `diffusion_pytorch_model.safetensors` | `6,098,728,544` | **CC BY-NC 4.0** | **是** |
| `svd_vae` | 精细抠像（SVD VAE） | `diffusion_pytorch_model.fp16.safetensors` | `195,531,910` | **Stability AI Community** | **是** |
| `minimax_transformer` | 物体消除（MiniMax Transformer） | `diffusion_pytorch_model.safetensors` | `2,254,157,576` | **CC BY-NC 4.0** | **是** |
| `minimax_vae` | 物体消除（MiniMax Wan VAE） | `diffusion_pytorch_model.safetensors` | `507,591,892` | **CC BY-NC 4.0** | **是** |
| `propainter` | 物体消除（ProPainterX Inpaint） | `ProPainter.pth` | `157,780,510` | **S-Lab License 1.0** | **是** |
| `flow_completion` | 物体消除（ProPainterX Flow） | `recurrent_flow_completion.pth` | `20,348,681` | **S-Lab License 1.0** | **是** |
| `memfof` | 物体消除（MEMFOF Optical Flow） | `model.safetensors` | `303,172,564` | BSD-3-Clause | 随 ProPainterX 触发 |

> 完整上游下载直链与 MD5 校验值见 [protocol.md](protocol.md) 第 7.3 节及 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

---

## 环境要求

### Windows x64

- Windows 10 21H2+ / Windows 11 x64
- NVIDIA GPU（推荐 **RTX 5090 / Blackwell `sm_120`** 或现代 RTX 使用 `cu130`；旧版 GTX/Pascal 使用 `cu126`；无 GPU 可回退 `cpu`）
- [uv](https://docs.astral.sh/uv/)（用于管理隔离的 Python 3.12 虚拟环境，不污染系统 Python）
- BAE 0.2.13+（已验证兼容至 **BAE 0.2.16 / 0.2.17**）或兼容 `.aex` 宿主
- Rust toolchain（仅从源码构建时必需）

### macOS Apple Silicon（`arm64`）

- macOS 13+ Apple Silicon（`arm64`）
- [uv](https://docs.astral.sh/uv/)
- **验证状态说明**：macOS `.plugin` 打包、ad-hoc 签名、POSIX 守护进程与 `bae-aex-runner` 自动化冒烟可通过 GitHub Actions `macos-15` 验证；实体 Apple Silicon 设备的 MPS 推理性能与兼容性仍欢迎社区实测反馈。

---

## 安装与卸载（推荐一键双击）

### 默认安装流程：解压 -> 双击 -> 删安装包 -> 打开 BAE

1. **解压** 下载好的发布压缩包（Windows：`YZ-Sammie-Roto-2-v*-windows-x64.zip`；macOS：`YZ-Sammie-Roto-2-v*-macos-arm64.zip`）。
2. **双击运行一键安装器**：
   - **Windows**：双击根目录 **`Install.bat`**。
   - **macOS（Apple Silicon `arm64`）**：双击根目录 **`Install.command`**（自动尝试清除下载隔离属性 `xattr -cr`）。
3. **阅读透明确认提示并回车继续**：安装器在联网前会清晰列出插件路径、托管 `worker/` 与 `runtime/` 目录、检测到的显卡与后端预计下载体积（`cu130` ~2.8 GB、`cu126` ~2.6 GB、`macos` ~1.2 GB、`cpu` ~0.6 GB）、是否自动安装官方 `uv`，并明确承诺 **绝不修改系统全局 Python、不预下载 AI 模型权重**；输入 `n` 可零下载取消。
4. **安全删除安装包**：托管模式会将 `worker/` 自动复制到 `%LOCALAPPDATA%\BAE\YZSammieRoto2\worker\`（macOS：`~/Library/Application Support/BAE/YZSammieRoto2/worker/`），升级时保留已有 `.venv` 与 `models/`。安装完成后出现提示即可**安全删除下载的压缩包和解压文件夹**。
5. **打开 BAE**：重启 BAE 或在 **首选项 ▸ 插件和脚本文件夹** 点击 **重新查找**，在 **效果 ▸ YZ Tools ▸ YZ Sammie roto 2** 中使用。

> **若不小心只手动复制了 `.aex` / `.plugin`**：首次渲染时插件会友好弹出一次双语提示框（**打开帮助与模型** / **关闭**），指引你关闭 BAE 并双击 `Install.bat` / `Install.command`；CI 或无头环境下可通过 `YZ_SR2_NO_PROMPT=1` / `BAE_AEX_NO_PROMPT=1` 自动静音。

### 卸载（默认保留已下载模型）

- **Windows**：双击 **`Uninstall.bat`**（或在终端运行 `.\scripts\uninstall.ps1`）。
- **macOS**：双击 **`Uninstall.command`**（或在终端运行 `./scripts/uninstall.sh`）。
- 卸载会优雅停止本插件守护进程（绝不关闭 BAE），安全解除 `checkpoints` 联接/软链接，移除插件目录、托管 `worker/`、`runtime/`、`frames_cache/`、配置与日志，并**默认保留 `models/` 模型权重**（重装免重下；仅在单独确认 `[y/N]` 或传入 `-RemoveModels` / `--remove-models` 时删除）。

### 默认安装路径（共享 BAE 插件目录）

- **Windows**：
  - 插件：`%LOCALAPPDATA%\BAE\Plug-ins\YZSammieRoto2\YZSammieRoto2.aex`
  - 运行数据/配置：`%LOCALAPPDATA%\BAE\YZSammieRoto2\`（`worker\`、`config.json`、`daemon.json`、`plugin.log`、`daemon.log`、`runtime\`、`models\`、`sessions\`、`frames_cache\`；若旧版 `%LOCALAPPDATA%\BAE\SammieRoto2\` 已包含 `config.json`、`models\` 或 `runtime\`，升级时会自动沿用旧数据目录，无需重新下载模型或重建环境）
- **macOS Apple Silicon（`arm64`）**：
  - 插件：`~/Library/Application Support/BAE/Plug-ins/YZSammieRoto2/YZSammieRoto2.plugin`
  - 运行数据/配置：`~/Library/Application Support/BAE/YZSammieRoto2/`（升级时若检测到旧版 `SammieRoto2/` 已含 `config.json`、`models/` 或 `runtime/`，自动沿用不丢模型）

> 若更新或卸载时提示 `YZSammieRoto2.aex` 或旧版 `SammieRoto2.aex` 被占用，请先完全退出 BAE（等待数秒让 `bae-aex-runner.exe` 释放句柄），再重新运行安装/卸载程序。安装器会先清理旧版 `Plug-ins\SammieRoto2\SammieRoto2.aex` 再写入新文件，避免同一匹配名 `YZ_SammieRoto2` 并存。

> **macOS Gatekeeper 提示**：发布包使用 ad-hoc 签名（不启用 hardened runtime，与 BAE 保持一致）。`Install.command` 与 `install.sh` 会自动执行 `xattr -cr` 移除隔离属性；若手动拖放安装遇到“无法验证开发者”，可执行：
> `xattr -cr ~/Library/Application\ Support/BAE/Plug-ins/YZSammieRoto2/YZSammieRoto2.plugin`

### 进阶 / 手动命令行安装

```powershell
# Windows：一键托管安装（加 -Yes 跳过交互确认，或 -ModelsDir 自定义模型目录）
.\scripts\install.ps1 -SetupWorker -Managed
.\scripts\install.ps1 -SetupWorker -Backend cu130 -ModelsDir "C:\AIModels\YZSammieRoto2"

# Windows：仅安装/更新 .aex 与 config.json（开发者仓库模式，不复制 worker）
.\scripts\install.ps1 -WorkerDir ".\worker"

# Windows：无交互卸载（默认保留 models/；加 -RemoveModels 一并删除模型）
.\scripts\uninstall.ps1 -Yes
.\scripts\uninstall.ps1 -Yes -RemoveModels
```

```bash
# macOS：手动命令行安装 / 卸载
./scripts/install.sh --setup-worker --managed
./scripts/install.sh --setup-worker --backend macos --models ~/AIModels/YZSammieRoto2
./scripts/uninstall.sh --yes
./scripts/uninstall.sh --yes --remove-models
```

可选参数：`-AexPath` / `--plugin`、`-PluginDir` / `--plugins-dir`、`-DataDir` / `--data-dir`、`-RuntimeDir` / `--runtime`、`-ModelsDir` / `--models`、`-WorkerDir` / `--worker`、`-Backend` / `--backend`、`-Managed` / `--managed`、`-Yes` / `--yes`。

---

## 使用流程

1. 重启 BAE，或在 **首选项 ▸ 插件和脚本文件夹** 点击 **重新查找**。
2. 选中视频或图像序列图层，添加 **效果 ▸ YZ Tools ▸ YZ Sammie roto 2**。
3. 在效果控件点击 **打开抠像工作台...**（`Roto Studio`），自动拉起本机守护进程并打开独立工作台窗口。
4. 若图层是预合成或纯色层，在工作台右侧点击 **选择素材** 手动指定视频或图像序列路径。
5. 在画布上 **左键添加正点（`+`）**、**右键添加负点（`-`）**，选择分割模型（`Base` / `Large` / `Efficient` / `Anime`）并执行追踪（全段 / 向前 / 向后 / 单步），按需执行帧去重或边缘清理。
6. 按需运行 **精细抠像**（`MatAnyone2` / `MatAnyone` / `VideoMaMa`）或 **物体消除**（`MiniMax-Remover` / `ProPainterX`）；首次使用非商业模型时，阅读并确认许可弹窗后才会开始下载与推理。
7. **无需手动导出** -- 点击工作台右上角 **完成并返回 BAE** 即可将结果同步回当前 BAE 图层并自动切回宿主（也可手动切回，必要时点击 **从工作台刷新**），直接调节 `Output Mode`、`Mask Source`、`Object ID`、`Feather`、`Choke / Grow`、`Edge Contrast`、`Invert Matte`、`Overlay Opacity %` 或 `Frame Offset` 完成实时合成。仅在需要独立烘焙透明层时切到 **导出** 页签（默认输出至 `<工程目录>/YZ_SammieRoto2_Exports/`，支持 PNG 序列、EXR 序列、ProRes 4444 或 MP4 H.264）。

---

## 参数一览（`protocol.md` v1.0）

| ID | 中文名 / English Name | 默认值 / 范围 | 说明 |
| --- | --- | --- | --- |
| 1 | `抠像工作台` / `Roto Studio` | Button | 启动/连接本机 Roto Studio 窗口 |
| 2 | `同步结果` / `Sync Results` | Button | 清理进程内 LRU 缓存并强制重绘 |
| 3 | `输出模式` / `Output Mode` | `Cutout (RGBA)` | `Cutout` / `Alpha Matte` / `Overlay Preview` / `Object Removal` |
| 4 | `遮罩来源` / `Mask Source` | `Auto` | `Auto (Matting > Seg)` / `Matting Only` / `Segmentation Only` |
| 5 | `对象编号 (-1=全部)` / `Object ID (-1=All)` | `-1`（`-1..=15`） | `-1` 合并所有对象（逐像素取最大值） |
| 6 | `边缘羽化 (px)` / `Feather (px)` | `0.0`（`0..=100`） | 3 遍可分离 O(1) 近似高斯羽化 |
| 7 | `边缘收缩/扩张` / `Choke / Grow (px)` | `0.0`（`-50..=50`） | 可分离形态学腐蚀/膨胀 |
| 8 | `边缘对比度` / `Edge Contrast` | `1.0`（`0.1..=5.0`） | 围绕 `0.5` 调整遮罩硬度 |
| 9 | `反相遮罩` / `Invert Matte` | `false` | 反转遮罩数值 |
| 10 | `预览透明度 (%)` / `Overlay Opacity %` | `50.0`（`0..=100`） | 红膜叠加模式透明度 |
| 11 | `帧偏移` / `Frame Offset` | `0`（`-10000..=10000`） | 手动微调帧号映射 |
| 12 | `帮助与模型` / `Help & Models` | Button | 打开版本、GPU、模型状态与路径弹窗 |

---

## 开发、测试与打包

```powershell
# Rust 格式检查、静态检查与单元测试
cargo fmt --manifest-path plugin\Cargo.toml --check
cargo clippy --manifest-path plugin\Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path plugin\Cargo.toml --lib

# 独立使用 bae-aex-runner 验证（无需打开 BAE GUI）
<path\to\BAE>\bae-aex-runner.exe describe plugin\target\release\YZSammieRoto2.aex
<path\to\BAE>\bae-aex-runner.exe try --discover plugin\target\release\YZSammieRoto2.aex

# Python 守护进程测试（mock 模式，不依赖 GPU 与模型权重）
pytest -v worker\tests\

# 可复现零泄露 Windows 发布打包（路径重映射、/DEBUG:NONE、ASCII+UTF-16LE 泄露扫描、SHA-256）
.\scripts\package_release.ps1 -Version "0.1.1"
```

macOS 打包命令：`bash scripts/package_macos.sh 0.1.1`（输出 `dist/YZ-Sammie-Roto-2-v0.1.1-macos-arm64.zip` 与 `.sha256`）。CI 工作流见 `.github/workflows/build-macos.yml`。

---

## 故障排查

- **日志与状态文件**：Windows 位于 `%LOCALAPPDATA%\BAE\YZSammieRoto2\`（`plugin.log`、`daemon.log`、`daemon.json`、`config.json`）；macOS 位于 `~/Library/Application Support/BAE/YZSammieRoto2/`（旧版升级自动沿用 `SammieRoto2/`）。
- **环境变量覆盖**：`YZ_SR2_DATA_DIR`、`YZ_SR2_WORKER_DIR`、`YZ_SR2_RUNTIME_DIR`、`YZ_SR2_MODELS_DIR`、`YZ_SR2_SESSIONS_DIR`、`YZ_SR2_LANG`（`zh` / `en`）。
- **参数名语言未刷新**：BAE 会缓存效果参数名。切换界面语言后，删除 `%LOCALAPPDATA%\BAE\Cache\aex-plugins.json`（macOS：`~/Library/Caches/BAE/aex-plugins.json`）并重启 BAE。
- **插件未显示**：确认路径在 `BAE\Plug-ins\YZSammieRoto2\YZSammieRoto2.aex`，并在首选项点击“重新查找”。
- **画面未变 / 仍是原图**：检查 `session_state.json` 是否存在且已生成遮罩，以及 `Output Mode` 是否误选为尚未生成结果的 `Object Removal`；遇到帧号偏差可调 `Frame Offset`。
- **受限模型无法下载/运行**：属于正常非商业许可门禁保护，请在工作台弹出的许可确认窗阅读并确认条款后重试。
- **更新插件提示文件锁定**：先关闭 BAE 与残留 `bae-aex-runner.exe` 进程，再重新执行安装脚本。

---

## 上游致谢 / Upstream Credits

- **[Zarxrax/Sammie-Roto-2](https://github.com/Zarxrax/Sammie-Roto-2)**（GPL-3.0，`v2.5.1`）：核心分割、追踪、Matting、去重与物体消除推理管线。
- **[tenetmotion/Samosa](https://github.com/tenetmotion/Samosa)**（GPL-3.0）：无头 Qt 存根、本地 HTTP 会话隔离与宿主桥接架构灵感来源。
- **[FELIXDAD/BetterEffects](https://github.com/FELIXDAD/BetterEffects)**：BetterEffects（BAE）宿主与 `bae-aex-runner` 兼容验证工具。

---

## English Summary

**YZ Sammie roto 2** (`YZ Tools` / `YZ_SammieRoto2`) is a free, open-source (**GPL-3.0**), non-commercial AI rotoscoping, video matting, and object removal effect plug-in for BetterEffects (BAE) and compatible `.aex` / `.plugin` hosts.

- **Architecture**: Native Rust SmartFX/AEGP plug-in (`YZSammieRoto2.aex` / `YZSammieRoto2.plugin`) + persistent local Python 3.12 HTTP daemon + zero-CDN offline Interactive Roto Studio web app (no Node.js, no CEP/CEF, no Adobe SDK headers). Verified compatible through BAE `0.2.16` / `0.2.17`.
- **BYO Upstream Runtime & Models**: No model weights or upstream source archives are bundled. The installer downloads pinned `Zarxrax/Sammie-Roto-2 v2.5.1` (SHA-256 verified) into an isolated `uv` Python 3.12 environment (`cu130` for modern RTX / Blackwell `sm_120`, `cu126` for older NVIDIA GPUs, `macos` for Apple Silicon, or `cpu`). Optional non-commercial checkpoints (S-Lab 1.0, CC BY-NC 4.0, Stability AI Community License) require explicit user consent before download or execution.
- **Zero-Export Return & Portable Project Storage**: Clicking **Done & Return to BAE** syncs results back to the layer non-destructively and focuses BAE without manual export. Saved projects store lightweight masks, mattes, removal frames, and points under `<project_dir>/YZ_SammieRoto2/<session_id>/` (relocating cleanly with the project folder), while heavy decoded `frames/` stay under local `frames_cache/`. Unsaved sessions use `%LOCALAPPDATA%\BAE\YZSammieRoto2\sessions\` (legacy `SammieRoto2\` data dirs are preserved automatically on upgrade) and migrate automatically once the project is saved and Studio is reopened. Export defaults to `<project_dir>/YZ_SammieRoto2_Exports/`.
- **Windows Install**: Extract ZIP -> double-click **`Install.bat`** -> read the transparent confirmation (`[Y/n]`, never touches global Python, never pre-downloads AI weights) -> delete ZIP/folder -> open BAE. Uninstall via **`Uninstall.bat`** (preserves `models/` by default). Advanced CLI: `.\scripts\install.ps1 -SetupWorker` / `.\scripts\uninstall.ps1`. Close BAE first if updating a loaded `.aex`.
- **macOS Install (`arm64`)**: Extract ZIP -> double-click **`Install.command`** (runs `xattr -cr` automatically) -> confirm -> delete ZIP/folder -> open BAE. Uninstall via **`Uninstall.command`** (preserves `models/` by default). If the plug-in is copied manually without running the installer, BAE shows a one-time bilingual guidance dialog (`Open Help & Models` / `Close`). Physical Apple Silicon MPS inference awaits community hardware verification.
- **Packaging**: `.\scripts\package_release.ps1 -Version "0.1.1"` and `bash scripts/package_macos.sh 0.1.1` apply path remapping, strip debug info (`/DEBUG:NONE`), exclude all venvs/weights/sessions/logs, run ASCII + UTF-16LE leak scans, and emit `.zip` + `.sha256`.
- **Credits**: Inspired by [tenetmotion/Samosa](https://github.com/tenetmotion/Samosa) and powered by [Zarxrax/Sammie-Roto-2](https://github.com/Zarxrax/Sammie-Roto-2) `v2.5.1` (both GPL-3.0).
