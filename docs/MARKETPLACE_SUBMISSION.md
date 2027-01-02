# BAE 插件市场登记草稿 / Marketplace Submission Draft (`ae-plugin`)

> **发布状态**：已通过 Windows x64 实测与 GitHub Actions `macos-15` CI 验证，全部校验值与链接已回填，用于提交 [BetterEffects submit-plugin.yml 表单](https://github.com/FELIXDAD/BetterEffects/issues/new?template=submit-plugin.yml)。

## 表单基础信息

- **Issue 标题**：`[插件] YZ Sammie roto 2`
- **Labels**：`插件投稿`
- **种类 / Kind**：`登记：AE 插件（.aex、.plugin）/ Register an AE plug-in`（`ae-plugin`）
- **分类 / Category**：`matte`（备选：`keying`，两者均在 `docs/plugins/market-kinds.md` 有效分类列表中）
- **仓库地址 / Address of the repository**：`https://github.com/LEAFCHINA/yz-sammie-roto-2`
- **版本号 / Version number**：`v0.1.1`
- **许可证 / License**：`GPL-3.0`
- **源码 / Source code**：`公开，在上面的仓库里 / Public, in the repository above`

## BAE 扩展必须填

（登记类 `ae-plugin` 无需填写，留空。）

## 看不到源码的插件必须填（登记参考信息）

> 本插件源码完全公开，可由源码复现构建；此处顺便列明支持系统与作者证明供审阅参考：

```text
系统 / Systems: Windows 10/11 x64（YZSammieRoto2.aex，本地实测）；macOS 13+ Apple Silicon arm64（YZSammieRoto2.plugin，由 GitHub Actions macos-15 CI 构建并经官方 BAE bae-aex-runner 冒烟验证；实体 Mac MPS 推理待社区实测）
证明 / Proof: 仓库 https://github.com/LEAFCHINA/yz-sammie-roto-2 归属 GitHub 账号 LEAFCHINA，全部 Rust/Python/前端源码与打包脚本公开可复现
```

## 逐条确认 / Confirm each line

- [x] 里面的每一样都是我做的，或者许可证允许转发（2.8.5）。/ I made all parts myself, or their license lets me share them (2.8.5).
- [x] 编号不会再改，前 31 个字节是唯一的（2.3）。/ The IDs are final, and their first 31 bytes are unique (2.3).（`YZ_SammieRoto2` 共 14 字节，全部参数名中英文均 `<= 31` UTF-8 字节）
- [x] 图和文件里没有我的用户名和路径（2.6.5）。/ The pictures and files do not contain my user name or my paths (2.6.5).（提交前须人工复核预览图与 Release 压缩包）
- [ ] 检查命令只说 ok，我自己装过、用过（3.2）。只登记的不用勾。/ The check says only ok, and I installed and used it (3.2). Not for a registration.
- [ ] 两个文件都在 Release 里，从我的仓库能装上（3.3）。只登记的不用勾。/ The two files are in the release, and it installs from my repository (3.3). Not for a registration.

## 检查命令的原样输出

（登记类 `ae-plugin` 无需粘贴 `.baeplugin` check 输出，留空。）

## 别的要说的 / Anything else

```markdown
**YZ Sammie roto 2**（菜单位置：`效果 ▸ YZ Tools ▸ YZ Sammie roto 2`，匹配名：`YZ_SammieRoto2`）是面向 BAE 的免费开源 AI 交互式抠像、精细 Matting 与物体消除插件（Windows `.aex` + macOS `arm64` `.plugin`）。

- **预览图**：![YZ Sammie roto 2 Preview](https://raw.githubusercontent.com/LEAFCHINA/yz-sammie-roto-2/main/docs/images/sammie_roto_2_preview.png)
- **使用教程**：https://github.com/LEAFCHINA/yz-sammie-roto-2/blob/main/docs/USAGE_GUIDE.md
- **Release 下载**：https://github.com/LEAFCHINA/yz-sammie-roto-2/releases/tag/v0.1.1
  - `YZ-Sammie-Roto-2-v0.1.1-windows-x64.zip`（`787,899` 字节）-- SHA-256：`bbf78cdb350c9f85e1ef2aac7acddbee1b395de3c6d2e92c5721947224bf4b03`
  - `YZ-Sammie-Roto-2-v0.1.1-macos-arm64.zip`（`812,291` 字节）-- SHA-256：`490283e6afee1e4961df5dd432fe203c3c3cc8b422117e91fa4d5ccc45151ff0`
- **验证状态**：
  - Windows x64：已通过 `cargo clippy -D warnings`、`cargo test --lib`（`30 passed`）、`pytest`（`15 passed`）、二进制 ASCII/UTF-16LE 零泄露扫描、隔离端到端「解压 -> 托管安装 -> 删解压目录 -> 运行守护进程 -> 安全卸载保留模型」验证、中英文缺失环境/帮助弹窗实图验收、RTX 5090 D 实测 `EfficientTAM` GPU 追踪，以及 BAE `0.2.14` / `0.2.15` / `0.2.16`（ABI 与 **`0.2.17`** 一致）的 `bae-aex-runner` 冒烟验证（含空目录 `CI=true` 不挂起与零缺失宿主函数）。
  - macOS arm64：已通过 GitHub Actions `macos-15` CI 运行 [`53242941577`](https://github.com/LEAFCHINA/yz-sammie-roto-2/actions/runs/53242941577)（`1m03s`，Rust `29 passed`、`CR=0` + `0755`、`codesign --verify --deep --strict`、官方 `BAE-0.2.17-aarch64-macos.dmg` `bae-aex-runner` 零缺失宿主函数与空目录无挂起验证、`pytest` `15 passed in 8.89s`、托管安装/删解压/卸载保留模型冒烟通过；实体 Apple Silicon MPS GPU 推理尚未真机实测）。
- **开源与上游致谢**：
  - 本项目代码采用 **GPL-3.0** 许可，零 Adobe SDK 头文件、零 Node.js、零 CEP/CEF、零外网 CDN。
  - 核心推理引擎基于用户按需下载的固定上游版本 `Zarxrax/Sammie-Roto-2 v2.5.1`（GPL-3.0，SHA-256 校验，仓库与发布包均不捆绑上游源码）。
  - 架构设计受 `tenetmotion/Samosa`（GPL-3.0）启发。
- **BYO 模型与非商业声明**：
  - 仓库与 Release 压缩包**不包含任何模型权重**。
  - 分割模型（SAM 2.1 Base+/Large、EfficientTAM、SAM2Anime）采用 Apache-2.0；可选 Matting 与物体消除模型（MatAnyone / MatAnyone2 / ProPainterX 为 S-Lab License 1.0，VideoMaMa / MiniMax-Remover 为 CC BY-NC 4.0，SVD VAE 为 Stability AI Community License）**受非商业或受限许可约束**，插件内置明确同意门禁，未经用户确认不会下载或运行。
```

---

## 提交前人工核对清单

1. 已备妥并核验 `v0.1.1` Release 资产（Windows zip SHA-256 `bbf78cdb350c9f85e1ef2aac7acddbee1b395de3c6d2e92c5721947224bf4b03`，macOS zip SHA-256 `490283e6afee1e4961df5dd432fe203c3c3cc8b422117e91fa4d5ccc45151ff0`）。
2. 已备妥 `docs/images/sammie_roto_2_preview.png`（206 KB，实测 `CUDA · RTX 5090 D` `EfficientTAM` 分割效果，已核对无本机用户名或路径）；推送到 `main` 分支后确认上述 `raw.githubusercontent.com` 图片链接可正常加载。
3. 已填入 GitHub Actions `macos-15` 验证通过的运行链接 `https://github.com/LEAFCHINA/yz-sammie-roto-2/actions/runs/53242941577`。
4. 确认提交的 Release 包内不含 `.venv`、`runtime`、`models`、`sessions`、`*.pt`/`*.pth`/`*.safetensors`/`*.onnx`/`*.log`。
5. 若后续调整主分类（例如从 `matte` 改为 `keying`），同步更新本草稿与 Issue。
