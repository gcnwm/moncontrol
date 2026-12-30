# MonControl

[English](README.md) | 简体中文

安全、跨平台的 MSI 显示器 USB HID 控制工具 —— 无需安装 MSI Gaming Intelligence。

MonControl 提供原生桌面应用（系统托盘快捷面板 + 与显示器 OSD 一致的完整设置窗口）与脚本友好的命令行工具（`moncontrol`），默认采用 dry-run 预演、联动规则审查以及写入后回读校验，确保每次修改可控且安全。

**文档：** [使用指南](docs/guide.zh-CN.md) · [命令行参考](docs/cli.zh-CN.md) · [贡献指南（英文）](CONTRIBUTING.md)

> **以下截图**中的设置读取自真实的 **MSI MPG 322UR QD-OLED X24** 显示器，使用时长为示例数据。

<p align="center">
  <img src="docs/screenshots/overview-zh.png" alt="MonControl 概览（浅色与深色）— OLED 护理、状态与快捷操作" width="88%" />
</p>
<p align="center">
  <img src="docs/screenshots/modes-zh.png" alt="MonControl 模式 — 图像模式与参数调节" width="49%" />
  <img src="docs/screenshots/gaming-zh.png" alt="MonControl 游戏功能" width="49%" />
</p>
<p align="center">
  <img src="docs/screenshots/ai-navigator-zh.png" alt="MonControl AI 导航" width="57%" />
  <img src="docs/screenshots/tray-zh.png" alt="MonControl 托盘面板 — 快捷控制" width="40%" />
</p>

## 主要特性

- **跨平台原生桌面应用（macOS、Windows、Linux）** — 轻量化系统托盘面板可快速调节常用项（亮度、SDR 亮度、低蓝光、OLED 保护开关、面板清洁）；主窗口按显示器 OSD 菜单结构组织（概览、AI 导航、游戏功能、模式、输入源、画中画 / 分屏、OLED 护理、通用、偏好设置）。概览显示面板护理和显示器状态，并放上你自己挑选的快捷操作。
- **中英双语界面** — 支持简体中文与英文，可在偏好设置中即时切换。
- **OLED 保护与面板清洁（Panel Protect）** — 记录面板使用时长与距上次清洁时间，支持带确认的一键屏幕清洁，并提供可选的系统级面板保护提醒通知。
- **完整的 HDR 状态适配** — 开启 HDR 时仍可安全修改支持的项目；OSD 在 HDR 下禁用的选项会自动置灰并说明原因；DisplayHDR 下提供 HDR 亮度调节（含 EOTF Boost 档位）；写入前强制要求独立 HDR 读取与状态报告一致。
- **图像模式与配置管理** — 自动备份 SDR 图像模式配置，支持完整配置备份/恢复，并支持导入 MSI Gaming Intelligence 导出的配置文件（`.txt`）。
- **安全优先的 CLI 与 Agent Skill** — `moncontrol` 默认只做 dry-run 预演（需 `--apply` 才会真正写入），支持 `--json` 单对象输出，桌面应用运行时自动通过本地 IPC 共享连接，并在 [`skills/moncontrol/SKILL.md`](skills/moncontrol/SKILL.md) 提供完整的 Agent 使用规范。
- **自动更新** — macOS（Apple Silicon）与 Windows（x86_64）安装包内置自动更新，支持 `stable` 稳定版与 `dev` 开发版通道。

## 支持的显示器与兼容性

| 型号 | 协议标识 | USB VID:PID | 接口 | 状态 |
| --- | --- | --- | --- | --- |
| **MSI MPG 322UR QD-OLED X24** | `mpg322ur_qd_oled_x24` | `1462:3FA4` | HID 0 | 已支持并实机验证（Windows、macOS） |
| **MSI MPG 271QR QD-OLED X50** | `mpg271qr_qd_oled_x50` | `1462:3FA4` | HID 0 | 只读：可查看设置，任何更改都会被拒绝；尚未在实机上测试 |
| **MSI MPG 341CQR QD-OLED X36** | `mpg341cqr_qd_oled_x36` | `1462:3FA3`、`1462:3FA4`（尚无用户报告实际 ID，仅列出 Gaming Intelligence 中 MSI 自有的两个 ID） | HID 0 | 只读：可查看设置，任何更改都会被拒绝；尚未在实机上测试 |
| **MSI MAG271KPD7** | `mag271kpd7` | `1462:3FA3`、`1462:3FA4`（尚无用户报告实际 ID，仅列出 Gaming Intelligence 中 MSI 自有的两个 ID） | HID 0 | 只读：可查看设置，任何更改都会被拒绝；尚未在实机上测试 |
| **MSI MEG X** | `meg_x` | `1462:3FA3`、`1462:3FA4`（尚无用户报告实际 ID，仅列出 Gaming Intelligence 中 MSI 自有的两个 ID） | HID 0 | 只读：可查看设置，任何更改都会被拒绝；尚未在实机上测试 |
| **MSI MPGOLED322URDY24** | `mpgoled322urdy24` | `1462:3FA3`、`1462:3FA4`（尚无用户报告实际 ID，仅列出 Gaming Intelligence 中 MSI 自有的两个 ID） | HID 0 | 只读：可查看设置，任何更改都会被拒绝；尚未在实机上测试 |
| **MSI MAG401QR20** | `mag401qr20` | `1462:3FA3`、`1462:3FA4`（尚无用户报告实际 ID，仅列出 Gaming Intelligence 中 MSI 自有的两个 ID） | HID 0 | 只读：可查看设置，任何更改都会被拒绝；尚未在实机上测试 |
| **MSI MAG322URD16** | `mag322urd16` | `1462:3FA3`、`1462:3FA4`（尚无用户报告实际 ID，仅列出 Gaming Intelligence 中 MSI 自有的两个 ID） | HID 0 | 只读：可查看设置，任何更改都会被拒绝；尚未在实机上测试 |

**以下型号同样只读，尚未在实机上测试：** 它们每次只能查询一项设置，完整读取需要几秒；显示器没有回应的设置显示为“—”。
尚无用户报告实际 USB ID，暂按 Gaming Intelligence 自有的 `1462:3FA3` 和 `1462:3FA4`（HID 0）识别。

- **MPG:** MPG242RX60N, MPG271QRX QD OLED, MPG272URX QD OLED, MPG273CQR, MPG273CQR QD, MPG273CQRX QD, MPG274URDFWE16M, MPG274URF QD, MPG275CQRXF, MPG321CURX QD OLED, MPG321QRF QD, MPG321UR QD, MPG321UR QD Xbox Edition, MPG321URX QD OLED, MPG321URXW QD OLED, MPG322URX QD OLED, MPG323CQR, MPG325CQRXF, MPG341CQPX QD OLED, MPG341QR, MPG345CQR QD, MPG346CQRFX24, MPG491CQP QD OLED, MPG491CQPX QD OLED
- **MEG:** MEG342C QD OLED
- **MAG:** MAG272URDFE16, MAG273CQR, MAG274QRF QD E2, MAG274QRF QD E2 MH, MAG274UPF, MAG275CQRF QD, MAG275CQRF QD E2, MAG275CQRXF, MAG321QR QD, MAG322UPF, MAG322URDFE16, MAG323UPF, MAG325CQRF QD, MAG325CQRF QD E2, MAG325CQRXF, MAG341CQP QD OLED, MAG401QR

**较旧的型号，同样只读，尚未在实机上测试：**

- **MPG:** MPG27C, MPG27CQ, MPG27CQ2, MPG341CQR, MPG341CQRV, MPG343CQR
- **MAG:** MAG240CR, MAG241C, MAG241CR, MAG245R, MAG245R2, MAG251RX, MAG270CR, MAG271C, MAG271CQP, MAG271CQR, MAG271CR, MAG271QR, MAG271R, MAG271V, MAG271VCR, MAG272, MAG272C, MAG272CQP, MAG272CQR, MAG272CR, MAG272CRX, MAG272QP, MAG272QR, MAG272R, MAG273, MAG2732, MAG273R, MAG273R2, MAG274, MAG2742, MAG274CP, MAG274QRF, MAG274QRF QD, MAG274QRX, MAG274R, MAG274R2, MAG275R, MAG275R2, MAG281URF, MAG281URV, MAG301CR, MAG301CR3, MAG301RF, MAG321CQR, MAG321CURV, MAG321QR, MAG322C, MAG322CQP, MAG322CQR, MAG322CQRV, MAG322CR, MAG324CP
- **AG:** AG321CQR, AG321CR
- **PAG:** PAG304CR2

其中一些型号可能使用另外的 USB ID（Gaming Intelligence 还接受 `0416:5020` 和 `1038:1126`）。在有用户确认之前，MonControl 不会查找这些 ID，因此可能找不到这类显示器。如果遇到这种情况，请提交型号报告。

型号键名是小写型号名，空格换成下划线，例如 `mpg271qrx_qd_oled`。

多个型号共用同一个 USB ID，MonControl 依据显示器上报的型号编号来识别型号。

**没有你的 MSI 显示器？** 在偏好设置中生成诊断报告，或运行 `moncontrol probe`，把内容贴到[型号报告](https://github.com/gcnwm/moncontrol/issues/new?template=monitor-report.yml)里。两者都只读取设置，最多约一分钟，输出不含序列号。应用不会自动发送报告。

**关于其他 MSI Gaming Intelligence 支持的显示器：** 从 USB HID 抓包分析来看，MSI Gaming Intelligence 支持的显示器普遍采用相同的 HID Feature Report 通信架构。MonControl 已将所有机型相关的字节偏移、合法取值域与联动规则隔离在 `moncontrol-protocol` 的型号注册表（`ModelId`、`ModelInfo`、`MODELS`）中，daemon、CLI 与桌面应用无需针对具体机型修改代码。只有离线测试证明 MonControl 发出的字节与 Gaming Intelligence 对该型号的输出一致后，才会开放写入；真机验证结果另行记录。

## 安装方式

请前往 [GitHub Releases](https://github.com/gcnwm/moncontrol/releases) 下载安装包：

- **稳定版（`vX.Y.Z`）** — 推荐日常使用。
- **开发版（`dev` 预发布）** — 当 `main` 分支有更新时每日自动构建；开发版仅跟随 `dev` 更新通道，稳定版仅跟随 `releases/latest`。

### macOS（Apple Silicon）

1. 从 Releases 下载 `MonControl-<version>-<build>-macos-arm64.dmg`，将 **MonControl** 拖入 `/Applications`。
2. 连接显示器的 USB 上行数据线（USB-B 或 USB-C）。
3. 启动 MonControl（若为 ad-hoc 签名版本，首次打开请在 **系统设置 → 隐私与安全性** 中允许运行）。
4. 可选：在 **偏好设置** 中一键安装内置的 `moncontrol` 命令行工具，并按需开启 **登录时打开**。

### Windows（x86_64）

1. 从 Releases 下载用户级安装包（`MonControl-<version>-<build>-windows-x86_64-setup.exe`）或绿色便携包（`MonControl-<version>-<build>-windows-x86_64-portable.zip`）。
2. 使用前请先**关闭 MSI Gaming Intelligence**（尽管 MonControl 会获取官方 `USB_HID` 互斥锁，但关闭 Gaming Intelligence 可避免后台轮询干扰）。
3. 运行安装程序（无需管理员权限；可在安装向导或应用 **偏好设置** 中选择将 `moncontrol.exe` 添加到当前用户的 `PATH`）。

### Linux

Linux 安装包需在本地构建（CI 目前仅发布 macOS 与 Windows 安装包）：

1. 运行 `scripts/package.sh linux` 构建 AppImage 或压缩包（见[从源码构建与打包](#从源码构建与打包)）。
2. 安装一次 `hidraw` udev 规则，使当前登录用户无需 `root` 权限即可访问显示器：

   ```sh
   sudo install -m 644 packaging/linux/70-moncontrol.rules /etc/udev/rules.d/70-moncontrol.rules
   sudo udevadm control --reload-rules
   ```

   也可直接从 AppImage 输出内置规则（无需解压）：

   ```sh
   ./MonControl-<version>-<build>-linux-<arch>.AppImage --print-udev-rules
   ```

3. 重新插拔显示器 USB 数据线即可生效。更多说明及卸载方法见 [`packaging/linux/README-udev.txt`](packaging/linux/README-udev.txt)。

## 命令行（CLI）使用

可在桌面应用的 **偏好设置 → 命令行工具（moncontrol）** 中安装 `moncontrol`，或通过 `cargo run -p moncontrol-cli -- ...` 直接运行。完整命令、参数、JSON 格式、退出码与错误类型见[命令行参考](docs/cli.zh-CN.md)。

从 0.2.0 开始，除帮助外的所有 CLI 命令（包括 `settings`）都需要先打开 MonControl。手动安装的 CLI 要与应用一起更新，应用管理的副本会自动更新。遇到 `app_not_running` 时，请打开应用，已打开则重启。Linux 默认在关闭主窗口时退出应用，常用 CLI 可以打开“关闭窗口后继续运行”。

```sh
# 列出已连接的受支持显示器
moncontrol list --json

# 通过应用查看全部设置项、取值范围、风险等级与 UI 偏移量
moncontrol settings --json

# 读取完整状态或单个设置项
moncontrol show
moncontrol get brightness

# 预演修改（默认 dry-run：不会产生任何 HID 写入）
moncontrol set gamma 4

# 实际写入并回读校验
moncontrol set gamma 4 --apply

# 预演带副作用的修改或切换图像模式，审核指纹后再执行写入
moncontrol mode fps --confirm
moncontrol mode fps --confirm-plan <fingerprint> --from-mode <mode> --apply
```

从 0.2.1 起，`mode fps` 默认读取应用为当前显示器型号保存的 FPS 配置。要改用 Gaming Intelligence 导出文件，请在预览和执行时都加上 `--gi <file>`。

面向 AI Agent 与自动化场景的完整调用规范见 [`skills/moncontrol/SKILL.md`](skills/moncontrol/SKILL.md)。

## 写入安全机制

MSI Gaming Intelligence 修改几乎所有设置时都会整包重写 256 字节的 Feature Report（`0x11`）。`moncontrol-protocol` 逐字节复现了该协议，并额外加入了官方应用不具备的安全防护：

1. **双重稳定读取** — 规划前连续读取两次数值与状态报告，要求两次快照完全一致。
2. **有据可查的设置目录** — 仅允许写入已收录且具备实测取值域的设置项；输入源、KVM、PBP、Type-C 供电、存在传感器、快捷键和 OSD 旋转等高风险项保持只读。
3. **严格的 HDR 状态校验** — 独立 HDR 读取与状态报告必须一致（否则以 `hdr_unknown` 拒绝所有写入）；HDR 开启时自动拒绝不可用项与不可用模式，并遵循 Gaming Intelligence 的 HDR 禁用字节规则。
4. **联动与字节级审查** — 执行联动规则并检查实际输出字节，禁止修改受保护偏移；存在副作用的修改与模式切换必须经过人工确认，并绑定计划摘要 `PlanFingerprint` 与起始模式防漂移。
5. **拒绝两步写入** — 若某项修改需要先发送前置关闭命令，直接拒绝（`PreliminaryWriteRequired`）。
6. **写入后回读校验** — 发送后等待并重新稳定读取，逐字节核对结果是否与预期一致。

## 项目结构

| Crate | 说明 |
| --- | --- |
| `moncontrol-protocol` | 纯协议与安全规划层（无任何 I/O）。包含型号注册表（`ModelId`、`ModelInfo`、`MODELS`）及 `models::mpg322ur_qd_oled_x24` 的解析器、256 字节写包构建器、联动规则与安全规划器。 |
| `moncontrol-hid` | `hidapi` 传输层：基于型号注册表发现设备、Feature Report `0x11` 帧校验、HDR 读取、写入 ACK、应用与回读校验、Panel Protect 以及跨进程互斥锁。 |
| `moncontrol-daemon` | 独占 HID 工作线程、可选 Panel Protect 提醒状态机以及当前用户私有的本地 NDJSON IPC 服务。 |
| `moncontrol-ipc` | 本地消息、分帧、端点解析和客户端。 |
| `moncontrol-runtime` | HID 锁和 IPC 套接字共用的 Unix 运行目录。 |
| `moncontrol-cli` | `moncontrol` 命令行工具；设备命令通过应用 IPC 执行，默认 dry-run，需 `--apply` 才会写入。 |
| `moncontrol-app` | 基于 NSH 0.12.0 的跨平台桌面应用（托盘面板 + 主窗口），支持 macOS、Windows、Linux 及中英双语。 |

## 从源码构建与打包

### 环境要求

- **Rust** `1.100`（edition 2024）
- **NSH CLI** `0.12.0`（用于 `nsh check`、`nsh run` 与 `nsh package`）
- **Linux**：GTK 4.14+（Ubuntu 22.04 自带的 GTK 4.6 版本过旧）以及用于生成 AppImage 的 `appimagetool`
- **Windows**：Inno Setup 6（`iscc.exe`，用于构建 `.exe` 安装包）

### 构建与运行

```sh
cargo build --workspace --all-targets
cd crates/moncontrol-app && nsh check
cd crates/moncontrol-app && nsh run
```

### 本地打包

请在目标操作系统上执行（产物与 `SHA256SUMS` 输出至 `dist/`；可附加 `--dry-run` / `-DryRun` 仅预览命令）：

```sh
# macOS（默认 .dmg；支持 --format zip|both、--sign-identity、--notarize）
scripts/package.sh macos

# Linux（默认 .AppImage；--format tarball 输出解压版 AppDir）
scripts/package.sh linux
```

```powershell
# Windows（默认用户级 Inno Setup 安装包 + 便携 ZIP；-Format zip 仅输出便携包）
.\scripts\package.ps1
```

### 发布流程

1. 在 PR 中同步更新 `crates/moncontrol-app/nsh.json`、`crates/moncontrol-app/Cargo.toml` 和 `crates/moncontrol-cli/Cargo.toml` 的版本号并合并到 `main`。
2. 在 `main` 上推送标签 `vX.Y.Z`，`.github/workflows/release.yml` 会自动执行检查、构建 macOS（Apple Silicon）与 Windows（x86_64）安装包、签名更新清单（`latest.json`）并发布 GitHub Release。

## 测试与验证

完整工作区测试包含位于独立同步目录 `research/` 中的离线黄金向量与真机抓包数据。详细测试分类见 [CONTRIBUTING.md](CONTRIBUTING.md#tests)。

```sh
# 完整测试套件（需要 research/ 夹具目录）
cargo test --workspace

# 无夹具依赖检查（无需 research/；除 cli_smoke 外，CI 会在每个 PR 上运行）
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --lib --test cli_smoke --test single_instance --test packaging --test repo_rules
scripts/app-flows.sh
(cd crates/moncontrol-app && nsh check)
```

- `tests/golden.rs`：223 份真机快照与 1,947 项单项修改，与官方逻辑逐字节一致。
- `tests/safety.rs`：基于真机快照的规划器安全属性测试（含模式切换与 HDR 限制）。
- `tests/model.rs`、`tests/profiles.rs`：型号注册表分发与 Gaming Intelligence 导出导入测试。
- `moncontrol-app/tests/app.rs`：基于合成报告的无头 UI、提醒、配置持久化与 CLI 安装测试（无需 `research/` 即可运行）。
- 真机实测：Windows 实机组合写入 + 回读校验，macOS USB-C 发现与稳定读取。

## 许可证

[MIT](LICENSE)
