# `moncontrol` 命令行参考

[English](cli.md)

`moncontrol` 用于读取、预演并安全修改受支持 MSI 显示器的设置。写入操作默认处于 dry-run 预演模式，必须传入 `--apply` 才会真正通过 HID 发送更改。

可在桌面应用的**偏好设置 → 命令行工具（moncontrol）**中安装，或从源码构建（`cargo build --release -p moncontrol-cli`）。

## 命令与选项

```sh
moncontrol list [--json]
moncontrol settings [--model <key>] [--json]
moncontrol show [--device <path>] [--json]
moncontrol get <id> [--device <path>] [--json]
moncontrol dump [--device <path>] [--json]
moncontrol probe [--device <path>] [--fast] [--json]
moncontrol set <id> <value> [--device <path>] [--confirm | --confirm-plan <fingerprint> [--from-mode <mode>]] [--apply] [--json]
moncontrol mode <mode> [--gi <file>] [--device <path>] [--confirm | --confirm-plan <fingerprint> --from-mode <mode>] [--apply] [--json]
moncontrol --help [--json]
```

### 子命令

| 命令 | 是否离线 | 说明 |
| --- | --- | --- |
| `list` | 否 | 列出已连接的受支持 MSI 显示器，包括 HID 路径、型号名称、USB 产品字符串与序列号。 |
| `settings` | 否 | 输出 `--model <key>`（默认 `mpg322ur_qd_oled_x24`）的设置目录，包括风险等级、合法取值域、`ui_offset` 与备注。 |
| `show` | 否 | 稳定读取完整快照：型号、HDR 状态、图像模式与所有收录设置（短命令型号同时输出 UART 版本）。 |
| `get <id>` | 否 | 按 ID 读取单个设置项，并输出型号、HDR 状态与当前图像模式。 |
| `dump` | 否 | 稳定读取原始 `values` 与 `status` 报告并输出大写十六进制（不查询 HDR）。 |
| `probe` | 否 | 使用固定只读列表探测任意 MSI 显示器（无论是否已支持），生成供 GitHub issue 使用的报告，不含 HID 路径、序列号和 EDID。 |
| `set <id> <value>` | 否 | 规划单个设置项的修改（附加 `--apply` 时发送并回读校验）。`<value>` 为协议单位整数。 |
| `mode <mode> [--gi <file>]` | 否 | 使用当前型号的已保存配置，或用 `--gi` 指定导出文件。仅应用模式相关的画面设置。 |
| `-h`、`--help` | 是 | 显示用法与选项说明。 |

### 选项

| 选项 | 适用命令 | 说明 |
| --- | --- | --- |
| `--device <path>` | `show`、`get`、`dump`、`probe`、`set`、`mode` | 按 HID 路径指定显示器（路径来自 `moncontrol list`）。连接多台受支持显示器时必须指定。 |
| `--model <key>` | `settings` | 指定应用目录的型号键名（如 `mpg322ur_qd_oled_x24`），默认 `mpg322ur_qd_oled_x24`。 |
| `--gi <file>` | `mode` | Gaming Intelligence 配置导出文件路径（`.txt` 或 `.json`），可选。指定后仅本次请求使用该文件。 |
| `--confirm` | `set`、`mode` | 在 dry-run 中预演带副作用修改或模式切换的确认计划，并打印指纹与重跑命令。若与 `--apply` 同用但未提供 `--confirm-plan`，会被拒绝。 |
| `--confirm-plan <fingerprint>` | `set`、`mode` | 确认已审阅的计划指纹（16 位十六进制）。对带副作用修改或模式切换执行 `--apply` 时必须提供。 |
| `--from-mode <mode>` | `set`、`mode`（配合 `--confirm-plan`） | 审阅计划时的起始图像模式。对 `mode` 使用 `--confirm-plan` 时必须提供。 |
| `--apply` | `set`、`mode` | 通过 HID 发送计划并回读校验。不带 `--apply` 时不会产生任何 HID 写入。 |
| `--fast` | `probe` | 跳过 `probe` 每次读取前的 100 ms 等待。 |
| `--json` | 全部命令 | 无论成功或失败，均在 stdout 输出严格单个 JSON 对象。 |
| `-h`、`--help` | 顶层或任意已知命令 | 显示帮助信息。 |

## 协议值 `value` 与界面显示值 `ui_value`

`show` 与 `get` 会同时输出两个数值：

- `value`：**协议单位**，即传给 `moncontrol set <id> <value>` 的值。
- `ui_value`：显示器 OSD 界面显示的值（`ui_value = value + ui_offset`）。

`ui_offset` 非零的设置——例如 OLED 护理的各项降低等级（`static_screen_level`、`multi_logo_level`、`taskbar_level`、`boundary_level`、`v_split_level`、`multi_icon_level`、`auto_dim_level`）以及 `corner_uniformity`——偏移量为 `1`（OSD 从 1 开始计数，协议从 0 开始）。

调用 `set` 前请先用 `moncontrol settings --json`（或人类可读输出中的 `set = UI - 1`）确认取值域与偏移，并按 `value = ui_value - ui_offset` 换算。

## 预演、审阅与确认流程

1. **预演（dry-run）：** 不传 `--apply`，仅执行双重稳定读取与规划，不产生任何 HID 写入：

   ```sh
   moncontrol set gamma 4
   ```

   若显示器已处于目标值，`result` 为 `"no_change"`；否则为 `"dry_run"`。

2. **应用无副作用的安全修改：**

   ```sh
   moncontrol set gamma 4 --apply
   ```

3. **审阅带副作用修改或模式切换：**
   从 0.2.1 起，`mode fps` 默认读取应用为当前显示器型号保存的 FPS 配置。要改用 Gaming Intelligence 导出文件，请在预览和执行时都加上 `--gi <file>`。 配置加载中会返回 `busy`，请稍后重试。预览后若保存的配置改变了写入计划，执行会返回 `plan_changed`，不会发送。

   直接运行带副作用的 `set` 或 `mode`（未确认）会以退出码 `3` 返回 `needs_confirmation`，列出本次 `change`、全部联动副作用 `effects`、起始模式 `from_mode` 与 16 位十六进制指纹 `fingerprint`。也可以先用 `--confirm` 预演：

   ```sh
   moncontrol mode fps --confirm
   ```

   输出会给出包含 `--confirm-plan <fingerprint> --from-mode <mode> --apply` 的准确重跑命令。

4. **应用已审阅的计划：**

   ```sh
   moncontrol mode fps --confirm-plan <fingerprint> --from-mode <mode> --apply
   ```

   - 只传 `--confirm --apply` 而不提供 `--confirm-plan` 会被 `unreviewed_confirm` 拒绝（退出码 `3`，不发送任何数据）。
   - 写入事务内会重新读取并重新规划。如果显示器状态或图像模式在审阅后发生变化，不会发送任何数据，而是以退出码 `3` 返回 `plan_changed`（附带新计划与新指纹）或 `mode_changed`。

## 通过桌面应用转发

从 0.2.0 开始，除帮助外的所有 CLI 命令（包括 `settings`）都需要先打开 MonControl。手动安装的 CLI 要与应用一起更新，应用管理的副本会自动更新。

查询目录无需连接显示器。CLI 读取 `--gi` 文件，将内容发给应用解析，路径留在本地。编码后的请求上限为 2 MiB，响应上限为 256 KiB。未识别设备的 `model` 为 `null`。

对于设备命令：

1. `moncontrol` 会优先连接正在运行的桌面应用内置的本地 IPC 服务（协议 v18，仅限当前用户访问的 NDJSON Unix 域套接字或 Windows 命名管道）。需要时可通过环境变量 `MONCONTROL_IPC_ENDPOINT` 覆盖端点。
2. 经由应用转发时，请求由应用唯一的 HID 工作线程执行，避免设备争用，并在写入后立即刷新应用界面。
3. 设备命令需要 MonControl 应用运行。遇到 `app_not_running` 时，请打开应用，已打开则重启。Linux 默认在关闭主窗口时退出应用，常用 CLI 可以打开“关闭窗口后继续运行”。
4. 如果正在运行的桌面应用使用不同的 IPC 协议版本，`moncontrol` 会报 `daemon_version_mismatch` 而不是绕过应用直连。请在桌面应用的**偏好设置 → 命令行工具（moncontrol）**中更新 CLI。

## JSON 输出格式

使用 `--json` 时，`moncontrol` 在 stdout 输出单行 JSON，stderr 保持为空（在交互式终端中，`probe` 会在 stderr 显示临时进度行并在输出 JSON 前清除）。

### `list --json`

```json
{
  "devices": [
    {
      "path": "<hid-path>",
      "model": "mpg322ur_qd_oled_x24",
      "model_key": "mpg322ur_qd_oled_x24",
      "model_name": "MSI MPG 322UR QD-OLED X24",
      "product": "<usb-product-or-null>",
      "serial": "<serial-or-null>"
    }
  ]
}
```

### `settings --json`

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "model_key": "mpg322ur_qd_oled_x24",
  "model_name": "MSI MPG 322UR QD-OLED X24",
  "settings": [
    {
      "id": "brightness",
      "label": "Brightness",
      "group": "image",
      "domain": { "kind": "range", "min": 0, "max": 100 },
      "risk": "safe",
      "evidence": "endpoints_observed",
      "ui_offset": 0,
      "notes": "..."
    }
  ]
}
```

`domain.kind` 取值为 `numeric`、`bool`、`range`（含 `min`、`max`）、`enum`（含 `options`: `[[value, label], ...]`）、`position`（含 `max`）或 `color`。`risk` 取值为 `safe`、`side_effects` 或 `blocked`。

### `show --json` 与 `get --json`

`show --json`：

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "hdr_active": false,
  "snapshot": {
    "mode": "user",
    "available_modes": ["eco", "user", "..."],
    "settings": [
      {
        "id": "brightness",
        "label": "Brightness",
        "group": "image",
        "value": 70,
        "ui_value": 70,
        "available": true,
        "writable": true,
        "risk": "safe",
        "domain": { "kind": "range", "min": 0, "max": 100 },
        "notes": "..."
      }
    ]
  }
}
```

`get <id> --json` 返回 `{ "model", "hdr_active", "mode", "setting" }`（`setting` 结构与上述一致）。短命令型号的 `hdr_active` 可能为 `null`（未上报），且 `show` 与 `get` 都会附带 `"uart_version": <number-or-null>`。

### `dump --json`

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "values": "<uppercase-hex>",
  "status": "<uppercase-hex>"
}
```

### `probe --json`

```json
{
  "moncontrol_version": "0.1.0",
  "usb": { "vendor_id": "1462", "product_id": "3FA4", "interface": 0 },
  "product": "<usb-product-or-null>",
  "model_index": 142,
  "model": "mpg322ur_qd_oled_x24",
  "uart_version": 21,
  "pause": true,
  "elapsed_ms": 1234,
  "stopped_early": false,
  "replies": [
    { "id": 16, "name": "Brightness", "status": "value", "value": 70, "raw": "..." }
  ]
}
```

`replies[].status` 取值为 `"value"`、`"no_reply"` 或 `"malformed"`。

### `set --json` 与 `mode --json`

预演（`result` 为 `"dry_run"` 或 `"no_change"`；`plan.wire_changes` 每项结构为 `{ "offset": <usize>, "from": <u8>, "to": <u8> }`）：

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "result": "no_change",
  "plan": {
    "model": "mpg322ur_qd_oled_x24",
    "id": "gamma",
    "value": 4,
    "change": { "kind": "setting", "id": "gamma", "from": 4, "to": 4 },
    "effects": [],
    "wire_changes": []
  },
  "change": { "kind": "setting", "id": "gamma", "from": 4, "to": 4 },
  "fingerprint": "00000000000000ab",
  "from_mode": "user"
}
```

写入并校验通过（退出码 `0`；`plan` 结构同上）：

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "result": "verified",
  "plan": {}
}
```

已写入但未通过校验（退出码 `4`；`plan` 结构同上）：

```json
{
  "model": "mpg322ur_qd_oled_x24",
  "result": "unverified",
  "plan": {},
  "mismatched": [72],
  "error": { "kind": "verification_mismatch", "message": "device state differs from plan at payload offsets [72]" }
}
```

若为 `verification_read_failed`，`mismatched` 为 `[]`。

### 错误 JSON

普通错误（退出码 `1` 或 `2`）：

```json
{ "error": { "kind": "usage", "message": "unknown flag --aply" } }
```

`multiple_devices`（退出码 `2`）会在 `error` 内额外包含 `"devices": [...]`。

协议安全拒绝（退出码 `3`）：

```json
{
  "error": {
    "kind": "refusal",
    "message": "mprt changes other settings; confirmation required",
    "refusal": {
      "code": "needs_confirmation",
      "id": "mprt",
      "effects": [{ "id": "adaptive_sync", "from": 1, "to": 0 }],
      "change": { "kind": "setting", "id": "mprt", "from": 0, "to": 1 },
      "from_mode": "user",
      "fingerprint": "00000000000000ab"
    },
    "effects": [{ "id": "adaptive_sync", "from": 1, "to": 0 }],
    "change": { "kind": "setting", "id": "mprt", "from": 0, "to": 1 },
    "from_mode": "user",
    "fingerprint": "00000000000000ab"
  }
}
```

（`needs_confirmation` 与 `plan_changed` 会在 `error` 顶层附带 `effects`、`change`、`from_mode` 与 `fingerprint`。）

## 退出码

| 退出码 | 含义 |
| --- | --- |
| `0` | 成功（`list`、`settings`、`show`、`get`、`dump`、`probe`、`--help`、`dry_run`、`no_change` 或 `--apply` `verified`）。 |
| `1` | 设备、HID、守护进程 / IPC、文件 I/O 或 Gaming Intelligence 导出文件错误。若在 `--apply` 过程中 IPC 连接中断（`daemon_error`），显示器状态不确定，请先运行 `moncontrol show` 检查后再执行其他操作。 |
| `2` | 用法错误、未知型号/模式/设置、导出缺少目标模式、导出型号不符，或连接了多台显示器但未指定 `--device`。 |
| `3` | 协议安全拒绝（`error.kind == "refusal"`），未发送任何数据。 |
| `4` | 已通过 HID 发送写入，但写入后回读校验失败（`verification_mismatch` 或 `verification_read_failed`）。请立即停止并用 `moncontrol show` 检查状态，切勿盲目重发。 |

## 错误类型（`error.kind`）

| `error.kind` | 退出码 | 说明 |
| --- | --- | --- |
| `not_found` | `1` | 未找到受支持的 MSI 显示器（或指定 `--device` 不存在）。 |
| `busy` | `1` | 设备锁被其他程序占用（例如 MSI Gaming Intelligence）。 |
| `timeout` | `1` | 等待显示器回复超时。 |
| `bad_response` | `1` | 收到异常或格式错误的 HID 回复。 |
| `model_mismatch` | `1` | 连接的显示器型号不符（通过守护进程检测到未注册型号编号时也返回此项）。 |
| `unknown_model` | `2` | `settings --model` 指定了未知型号键名。 |
| `unsupported_request` | `1` | 请升级应用。应用拒绝了未知操作或字段，未发送写入。 |
| `unknown`、`unverifiable` | `4` | 无法确认写入结果，停止操作，不要重发。 |
| `app_not_running` | `1` | 端点没有服务，请打开或重启 MonControl。 |
| `unsupported` | `1` | 当前型号不支持该操作。 |
| `hid_error` | `1` | 底层 `hidapi` 错误。 |
| `codec_error` | `1` | 报告解码错误。 |
| `daemon_version_mismatch` | `1` | CLI 与正在运行的桌面应用 IPC 协议版本不一致，请在偏好设置中更新 CLI。 |
| `daemon_error` | `1` | IPC 连接、传输或守护进程请求错误。若在 `--apply` 期间发生连接中断，显示器状态不确定，请先运行 `moncontrol show` 确认状态再做后续操作。 |
| `stale_reminder` | `1` | 面板保护提醒已失效。 |
| `invalid_reminder_reply` | `1` | 提醒回复对该事件或型号无效。 |
| `io_error` | `1` | 读取本地文件失败（如 `--gi`）。 |
| `invalid_gi_export` | `1` | 无法解析 Gaming Intelligence 导出文件。 |
| `usage` | `2` | 命令、参数、数量、整数、指纹或模式名语法错误。 |
| `unknown_setting` | `2` | 当前型号目录中不存在该设置 ID。 |
| `unknown_mode` | `2` | 该型号不识别此图像模式键名。 |
| `no_saved_profile` | `2` | 当前型号没有该模式的配置。`error.saved_modes` 列出已保存的模式。 |
| `missing_mode` | `2` | `--gi` 导出文件中不包含目标模式的配置。 |
| `wrong_model` | `2` | `--gi` 导出文件属于另一款显示器型号。 |
| `multiple_devices` | `2` | 连接了多台受支持显示器，请通过 `--device <path>` 指定。 |
| `refusal` | `3` | 协议安全拒绝（具体原因见下方 `error.refusal.code`）。 |
| `verification_mismatch` | `4` | 写入后回读状态与预期在 `mismatched` 偏移处不一致。 |
| `verification_read_failed` | `4` | 写入已发送，但回读失败（`mismatched` 为 `[]`）。 |

## 拒绝代码（`error.refusal.code`）

以下拒绝均以退出码 `3` 结束且不产生任何 HID 写入（`unknown_setting` 与 `mode` 的 `wrong_model` 除外，CLI 会将它们映射为退出码 `2`）：

| 代码 | 说明 |
| --- | --- |
| `unknown_setting` | 设置 ID 不在型号目录中（CLI 会映射为退出码 `2` 的 `unknown_setting`）。 |
| `blocked` | 安全策略禁止写入的只读项（如 `input_source`、`type_c_pd_charge`、`kvm_upstream`、`pbp`、`presence_sensing`、`adaptive_dim`，或通过 `set` 直接改 `mode`）。 |
| `out_of_domain` | 数值超出该设置的合法协议取值域。 |
| `not_available` | 显示器状态报告表明该设置当前不可用或已被其他功能接管。 |
| `hdr_unknown` | 独立 HDR 读取与状态报告未知或两者不一致。 |
| `not_available_in_hdr` | HDR 开启时不可写入该设置。 |
| `mode_not_available_in_hdr` | HDR 开启时不可切换到 `srgb`、`adobe_rgb`、`display_p3` 或 `black_white`。 |
| `needs_confirmation` | 修改会联动改变其他设置或切换图像模式；请审阅 `change` 与 `effects` 后使用 `--confirm-plan` 重新执行。 |
| `plan_changed` | 审阅后显示器状态已变化，未发送任何数据；请审阅新的 `change`、`effects` 与 `fingerprint`。 |
| `starting_mode_unknown` | 无法识别当前图像模式，或审阅未指明起始模式。 |
| `unreviewed_confirm` | 传入了 `--confirm --apply` 但未提供 `--confirm-plan <fingerprint>`。 |
| `mode_changed` | 审阅后图像模式已改变，未发送任何数据。 |
| `protected_field_touched` | 计划载荷会改动受保护的字节偏移。 |
| `preliminary_write_required` | 该修改需要两步写入，MonControl 拒绝执行。 |
| `codec` | 载荷编码错误。 |
| `mode_unavailable` | 状态报告中该图像模式当前不可用。 |
| `wrong_model` | 保存的配置属于其他显示器型号（`mode` 会映射为退出码 `2` 的 `wrong_model`）。 |
| `read_only_model` | 当前显示器型号为只读支持。 |
