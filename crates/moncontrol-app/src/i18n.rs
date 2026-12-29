//! Chinese and English interface text. The language follows the system unless the user picks
//! one (`prefs.language`). Setting, option and picture-mode labels cover every registered
//! model's catalog; anything unknown falls back to the catalog's English label.

use nsh_core::prelude::*;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    Zh,
    #[default]
    En,
}

/// The language in effect: a global signal, so text read in a binding follows a change and
/// listeners and tasks can read it too.
pub fn current() -> Lang {
    global::<Lang>().get()
}

pub fn set_current(lang: Lang) {
    global::<Lang>().set(lang);
}

/// `"system"`, `"zh"` or `"en"` → the language to use.
pub fn resolve(pref: &str, system_locale: Option<&str>) -> Lang {
    match pref {
        "zh" => Lang::Zh,
        "en" => Lang::En,
        _ if system_locale.is_some_and(|l| l.to_ascii_lowercase().starts_with("zh")) => Lang::Zh,
        _ => Lang::En,
    }
}

macro_rules! keys {
    ($($key:ident => $zh:literal, $en:literal;)*) => {
        #[derive(Copy, Clone, Debug, PartialEq, Eq)]
        pub enum Key { $($key),* }
        impl Key {
            pub const ALL: &'static [Key] = &[$(Key::$key),*];
        }
        pub fn text(key: Key, lang: Lang) -> &'static str {
            match (key, lang) {
                $((Key::$key, Lang::Zh) => $zh, (Key::$key, Lang::En) => $en,)*
            }
        }
    };
}

keys! {
    NotConnected => "未连接显示器", "No monitor connected";
    NotFound => "未检测到支持的显示器", "No supported monitor found";
    Retry => "重试", "Retry";
    Busy => "显示器正被 MSI Gaming Intelligence 占用，请退出该程序", "MSI Gaming Intelligence is using the monitor. Quit it and try again.";
    Timeout => "显示器没有响应", "The monitor did not respond";
    Unsupported => "此型号不支持该操作", "This model does not support that";
    HdrUnknown => "无法确认显示器的 HDR 状态，未做任何更改。", "MonControl couldn't confirm the monitor's HDR state, so it changed nothing.";
    NotAvailable => "该设置在当前模式下不可用", "Not available in the current mode";
    SettingNotAvailable => "“{label}”当前不可用", "“{label}” is not available right now";
    SettingNotAvailableInHdr => "HDR 开启时“{label}”不可用。", "{label} isn't available while HDR is on.";
    ModeUnavailable => "当前无法切换到该模式", "Can't switch to that mode now";
    WrongModel => "该配置属于其他型号", "That profile is for another model";
    ReadOnlyModel => "MonControl 目前只能读取此型号的设置，不能更改", "MonControl can only read this model's settings for now";
    Mismatch => "已发送，但读回有 {n} 处与预期不同", "Sent, but {n} values read back differently";
    Reconnecting => "正在重新连接显示器…", "Reconnecting to the monitor…";
    Communicating => "正在与显示器通信", "Talking to the monitor…";
    SwitchFailed => "无法切换到{mode}。{reason}", "Couldn't switch to {mode}. {reason}";
    RowWriteFailed => "未能更改。{reason}", "Couldn't change this. {reason}";
    WriteTargetChanged => "显示器或其画面模式已变化，所以未发送该更改。", "The monitor or its picture mode changed, so that change wasn't sent.";
    ModeChanged => "显示器的画面模式已改变，未发送任何设置。", "The monitor's picture mode changed, so nothing was sent.";
    SaveFailed => "保存失败：存储空间不足", "Couldn't save: storage is full";
    ProfileSaveFailed => "无法保存配置：{error}", "Couldn't save profiles: {error}";
    CleanScreen => "屏幕清洁", "Clean screen";
    OpenApp => "打开主程序", "Open MonControl";
    Quit => "退出", "Quit";
    SinceCleanTip => "自上次屏幕清洁后的使用时间", "Use since the last screen cleaning";
    ModeDisabled => "显示器当前不提供该模式", "The monitor doesn't offer this mode now";
    CleanTitle => "开始屏幕清洁？", "Start screen cleaning?";
    CleanBody => "屏幕会黑屏几分钟，完成后自动恢复。期间请勿关闭显示器电源。", "The screen goes dark for a few minutes and comes back by itself. Keep the monitor powered on.";
    CleanStart => "开始清洁", "Start cleaning";
    ConfirmClean => "确认", "Confirm";
    Cancel => "取消", "Cancel";
    Apply => "应用", "Apply";
    ApplyDontAskAgain => "应用且不再询问", "Apply & don't ask again";
    CleanStarted => "屏幕清洁已开始，几分钟后自动恢复", "Screen cleaning started. Back in a few minutes";
    ConfirmSetTitle => "修改“{label}”会同时改变其他设置", "Changing “{label}” also changes other settings";
    ConfirmModeChange => "画面模式：{from} → {to}", "Picture mode: {from} → {to}";
    ConfirmModeRestore => "恢复“{mode}”模式的已保存设置", "Apply the saved settings of {mode}";
    ConfirmModeTitle => "切换到“{mode}”会改变 {n} 项设置", "Switching to “{mode}” changes {n} settings";
    ConfirmModeTitleOnly => "切换到“{mode}”？", "Switch to “{mode}”?";
    Overview => "概览", "Overview";
    Preferences => "偏好设置", "Preferences";
    Gallery => "组件库", "Components";
    ColorArea => "饱和度和亮度", "Saturation and brightness";
    ColorHue => "色相", "Hue";
    Done => "完成", "Done";
    CustomColor => "自定义颜色", "Custom color";
    CrosshairPosition => "位置", "Position";
    CrosshairPositionLabel => "准星位置预览", "Crosshair position preview";
    CrosshairPositionValue => "X {x}，Y {y}", "X {x}, Y {y}";
    CrosshairPositionHint => "拖动以定位，松开后应用。方向键微调 1 像素；Shift 加方向键或 PageUp / PageDown 微调 100 像素。Escape 取消拖动。", "Drag to position; release to apply. Arrow keys move 1 pixel; Shift+Arrow or PageUp / PageDown move 100 pixels. Escape cancels a drag.";
    MoreProfileActions => "更多配置操作", "More profile actions";
    PictureMode => "图像模式", "Picture mode";
    HdrState => "HDR", "HDR";
    Protections => "防护", "Protections";
    OverviewQuick => "快捷操作", "Quick controls";
    OverviewChosen => "概览中", "On Overview";
    OverviewQuickEmpty => "还没有快捷操作。点“编辑…”添加常用设置。", "No quick controls. Press Edit… to add the settings you use.";
    EditQuick => "编辑…", "Edit…";
    EditOverviewQuick => "编辑快捷操作", "Edit quick controls";
    RestoreDefault => "恢复默认", "Restore default";
    ProtectionsOn => "全部开启", "All on";
    ProtectionOff => "已关闭：{name}", "Off: {name}";
    ProtectionsOff => "{n} 项已关闭", "{n} off";
    ProtectionsUnreported => "{n} 项未报告", "{n} not reported";
    NothingReadHere => "MonControl 不能读取此型号的这类设置", "MonControl can't read these settings on this model";
    TotalUse => "总用时", "Total use";
    RecordedByApp => "本应用记录", "Recorded by this app";
    SinceClean => "距上次清洁", "Since last cleaning";
    LastClean => "上次清洁", "Last cleaning";
    NoRecord => "尚无记录", "No record yet";
    SixAxis => "六轴颜色", "Six-axis color";
    Imported => "导入", "Imported";
    FromMonitor => "从显示器读取", "Read from monitor";
    CurrentMode => "当前", "Current";
    ImportGi => "导入 Gaming Intelligence 配置…", "Import Gaming Intelligence profiles…";
    ImportOtherModel => "该配置属于 {name}，与当前显示器不符", "These profiles are for {name}, not the connected monitor";
    ImportPreviewTitle => "选择要导入的模式", "Choose modes to import";
    ImportDone => "已导入 {n} 个模式", "Imported {n} modes";
    ApplyNowTitle => "立即把“{mode}”应用到显示器？", "Apply “{mode}” to the monitor now?";
    ImportJson => "文件不是有效的 JSON", "The file isn't valid JSON";
    ImportNotGi => "这不是 Gaming Intelligence 导出的配置", "This isn't a Gaming Intelligence profile export";
    ImportEmpty => "文件中没有配置", "The file contains no profiles";
    ImportUnknownModel => "不支持该显示器型号", "That monitor model isn't supported";
    ImportMixed => "文件包含多个型号的配置", "The file mixes several monitor models";
    ImportBadProfile => "文件中的配置已损坏", "A profile in the file is damaged";
    ImportDuplicateMode => "文件中包含重复的“{mode}”模式配置", "The file has duplicate profiles for “{mode}”";
    BackupProfiles => "备份配置…", "Back up profiles…";
    RestoreProfiles => "恢复配置…", "Restore profiles…";
    BackupPreviewTitle => "选择要备份的模式", "Choose modes to back up";
    RestorePreviewTitle => "选择要恢复的模式", "Choose modes to restore";
    BackupConfirm => "备份…", "Back up…";
    RestoreConfirm => "恢复", "Restore";
    BackupDone => "已备份 {n} 个模式", "Backed up {n} modes";
    RestoreDone => "已恢复 {n} 个模式", "Restored {n} modes";
    RestoreAdd => "新增", "Add";
    RestoreReplace => "替换", "Replace";
    BackupWriteFailed => "无法保存备份：{error}", "Couldn't save backup: {error}";
    RestoreReadFailed => "无法读取备份：{error}", "Couldn't read backup: {error}";
    BackupNotABackup => "这不是 MonControl 配置备份文件", "This isn't a MonControl profile backup";
    BackupLooksLikeGi => "这像是 Gaming Intelligence 导出的配置，请使用“导入 Gaming Intelligence 配置…”", "This looks like a Gaming Intelligence export — use “Import Gaming Intelligence profiles…” instead";
    BackupUnsupportedVersion => "不支持的备份版本（v{v}）", "Unsupported backup version (v{v})";
    BackupEmpty => "备份文件中没有配置", "The backup contains no profiles";
    BackupDuplicateMode => "备份文件中包含重复的“{mode}”模式配置", "The backup has duplicate profiles for “{mode}”";
    BackupMixed => "备份文件包含多个型号的配置", "The backup mixes several monitor models";
    BackupWrongModel => "该备份属于 {name}，与当前显示器不符", "This backup is for {name}, not the connected monitor";
    BackupBadProfile => "备份中的第 {n} 项配置已损坏", "Profile #{n} in the backup is damaged";
    QuickControls => "控制菜单", "Quick controls";
    QuickControlsHint => "拖动或点 + 选择托盘面板显示的内容。分组以其下第一项设置所在的菜单命名，可在托盘中折叠。", "Drag items or press + to choose what the tray panel shows. A group is named after the menu of the first setting below it and can be collapsed in the tray.";
    QuickChosen => "托盘中", "In the tray";
    QuickAvailable => "可添加", "Available";
    QuickLayout => "布局", "Layout";
    QuickGroup => "分组", "Group";
    QuickSeparator => "分隔线", "Separator";
    QuickSpacer => "空白", "Space";
    QuickEmpty => "点 + 或把设置拖到这里", "Press + or drag settings here";
    AddItem => "添加{name}", "Add {name}";
    RemoveItem => "移除{name}", "Remove {name}";
    MoveItem => "移动{name}", "Move {name}";
    MoveHint => "用上下方向键移动", "Use the up and down arrow keys to move";
    MovedTo => "已移到第 {n} 位，共 {total} 位", "Moved to position {n} of {total}";
    Language => "语言", "Language";
    GroupConfirmations => "确认", "Confirmations";
    ConfirmModeSwitch => "切换图像模式前先确认", "Confirm before switching picture mode";
    ConfirmModeSwitchHint => "会影响其他功能（如 AI 亮度）的切换仍会先确认。", "Switches that affect other features (such as AI Brightness) still ask.";
    FollowSystem => "跟随系统", "System";
    MultipleDevices => "已连接 {n} 台支持的显示器，请在命令行中指定设备路径", "Multiple supported monitors connected ({n}); select a device path in the CLI";
    ReminderStale => "该提醒已失效或显示器已断开", "This reminder is no longer active or the monitor disconnected";
    ReminderInvalidReply => "该提醒不支持所选操作", "That action is not supported for this reminder";
    PanelProtectReminders => "面板保护系统通知", "Panel Protect notifications";
    PanelProtectRemindersOffHint => "关闭时由显示器自带 OSD 显示提醒", "Off: your monitor's own OSD handles reminders";
    PanelProtectRemindersOnHint => "开启后由 MonControl 通过系统通知提醒", "On: MonControl delivers reminders via system notifications";
    ReviewReminder => "处理提醒", "Review reminder";
    ReminderPermissionDenied => "通知权限被拒绝；已保持关闭，显示器自带 OSD 将继续显示提醒", "Notification permission denied — kept off so your monitor's OSD keeps handling reminders";
    ReminderPermissionUnavailable => "当前运行环境不支持系统通知（例如未打包的 macOS 开发构建）；显示器自带 OSD 将继续显示提醒", "System notifications are unavailable in this runtime (e.g. unpackaged macOS build) — your monitor's OSD keeps handling reminders";
    ReminderNeedsExclusiveOwner => "另一个 MonControl 实例正在运行；仅主实例可开启面板保护系统通知", "Another MonControl instance is running; only the primary instance can enable Panel Protect notifications";
    ReminderDeliveryFailed => "系统通知发送失败；已关闭后台提醒接管，后续提醒将由显示器自带 OSD 显示", "Couldn't deliver system notification — disabled background reminders so future reminders return to your monitor's OSD";
    ReminderShortTitle => "建议进行面板保护", "Panel Protect recommended";
    ReminderShortBody => "显示器已达到常规面板保护周期。运行后屏幕会黑屏几分钟，完成后自动恢复。", "Your OLED monitor is due for a short Panel Protect cycle. The screen will go dark for a few minutes and recover automatically.";
    ReminderLongTitle => "建议进行深度面板保护", "Extended Panel Protect recommended";
    ReminderLongBody => "显示器已达到长周期面板保护时间。运行期间屏幕会黑屏，完成后自动恢复。", "Your OLED monitor is due for a long Panel Protect cycle. The screen will go dark while maintenance runs and recover automatically.";
    ReminderForcedShortTitle => "需要进行面板保护", "Panel Protect required";
    ReminderForcedShortBody => "显示器需要进行一次面板保护以防烧屏。请选择立即开始或取消。", "Your OLED monitor requires a Panel Protect cycle to help prevent burn-in. Choose whether to start now or cancel.";
    ReminderForcedLongTitle => "需要进行深度面板保护", "Extended Panel Protect required";
    ReminderForcedLongBody => "显示器需要进行一次深度面板保护以保护面板。请选择立即开始或取消。", "Your OLED monitor requires an extended Panel Protect cycle to protect the panel. Choose whether to start now or cancel.";
    ReminderShortWithLaterTitle => "面板保护提醒", "Panel Protect reminder";
    ReminderShortWithLaterBody => "显示器已达到面板保护提醒时间。您可以立即开始、稍后提醒或取消。", "Your OLED monitor is due for Panel Protect. You can start now, postpone until later, or cancel.";
    ReminderActionExecute => "开始面板保护", "Run Panel Protect";
    ReminderActionLater => "稍后提醒", "Later";
    ReminderActionDismiss => "暂时关闭", "Dismiss";
    ReminderExecuteSent => "已发送面板保护请求（维护由显示器执行，完成后自动恢复）", "Panel Protect request sent (cleaning runs on the monitor and recovers automatically)";
    ReminderExecuteSentNoAck => "已发送面板保护请求，但未收到显示器确认回复", "Panel Protect request sent without a device confirmation reply";
    ReminderLaterSent => "已推迟面板保护提醒", "Panel Protect reminder postponed";
    ReminderLaterSentNoAck => "已发送推迟提醒请求，但未收到显示器确认回复", "Panel Protect postpone request sent without a device confirmation reply";
    ReminderCancelSent => "已取消本次面板保护提醒", "Panel Protect reminder canceled";
    ReminderCancelSentNoAck => "已发送取消提醒请求，但未收到显示器确认回复", "Panel Protect cancel request sent without a device confirmation reply";
    CliTool => "命令行工具（moncontrol）", "Command-line tool (moncontrol)";
    CliToolHint => "无需管理员权限，安装到用户目录；运行本应用时命令行会自动通过本地通道协同控制显示器。", "Installs in your user directory without admin privileges. While MonControl is running, the CLI shares this app's monitor connection.";
    CliInstall => "安装", "Install";
    CliUninstall => "卸载", "Uninstall";
    CliStatusInstalled => "已安装到 {target}", "Installed at {target}";
    CliStatusNotInstalled => "未安装（目标位置：{target}）", "Not installed (target: {target})";
    CliStatusSourceMissing => "未找到随附的 moncontrol 命令行程序", "Bundled moncontrol CLI binary was not found";
    CliStatusConflict => "目标位置 {target} 已存在其他文件，未做修改", "Another file already exists at {target} and was left untouched";
    CliPathHint => "提示：请将 {dir} 加入 PATH 后再在终端运行 moncontrol。", "Tip: add {dir} to your PATH to run moncontrol from any terminal.";
    CliInstalledToast => "已安装命令行工具到 {target}", "Installed moncontrol CLI at {target}";
    CliStatusUpdateAvailable => "{target} 处的 moncontrol 命令已过期，无法与此版本的 MonControl 配合使用。", "The moncontrol command at {target} is out of date and won't work with this version of MonControl.";
    CliUpdate => "更新", "Update";
    CliUpdatedToast => "已更新 {target} 处的 moncontrol 命令", "Updated the moncontrol command at {target}";
    CliUninstalledToast => "已卸载命令行工具", "Uninstalled moncontrol CLI";
    NavMonitor => "显示器", "Monitor";
    CatAiNavigator => "AI 导航", "AI Navigator";
    CatGaming => "游戏功能", "Gaming Features";
    CatModes => "模式", "Modes";
    CatInput => "输入源", "Input Source";
    CatPip => "画中画 / 分屏", "PIP/PBP";
    CatOledCare => "OLED 护理", "OLED Care";
    CatGeneral => "通用", "General";
    GroupCrosshair => "AI 准星", "AI Crosshair";
    GroupAiBrightness => "AI 亮度", "AI Brightness";
    GroupOptixScope => "Optix Scope", "Optix Scope";
    GroupTimer => "计时器", "Timer";
    GroupRefreshRate => "刷新率", "Refresh Rate";
    GroupModeList => "图像模式", "Picture mode";
    GroupPicture => "画面", "Picture";
    GroupPip => "画中画", "PIP";
    GroupPanelProtect => "面板保护", "Panel Protect";
    GroupStaticScreen => "静态画面检测", "Static Screen Detection";
    GroupElementDetection => "画面元素检测", "Element Detection";
    GroupAutoDim => "Auto DIM 控制", "Auto DIM Control";
    GroupAudio => "音频", "Audio";
    GroupOsdMenu => "OSD 菜单", "OSD Menu";
    GroupNaviKey => "导航键", "Navi Key";
    GroupSaturationByColor => "分色饱和度", "Saturation by color";
    GroupHue => "色调", "Hue";
    GroupPanel => "面板", "Panel";
    GroupStatus => "状态", "Status";
    GroupStartup => "启动与后台", "Startup and background";
    FooterInput => "MonControl 不会切换输入源或 USB-C 供电：两者都可能中断画面信号或笔记本的供电。", "MonControl doesn't switch inputs or USB-C power: either can drop the video signal or a laptop's power.";
    FooterReducing => "降低效果取决于“亮度”或“DisplayHDR”设置。", "Reducing effect depends on Brightness or DisplayHDR.";
    FooterProfiles => "切换模式时会把该模式已保存的画面设置应用到显示器，其他设置保持不变。", "Switching a mode applies its saved picture settings to the monitor; other settings stay as they are.";
    EditValue => "{name}，{value}，编辑", "{name}, {value}, edit";
    ReasonTurnOn => "打开“{parent}”后可更改。", "Turn on {parent} to change this.";
    ReasonSetTo => "将“{parent}”设为“{value}”后可更改。", "Set {parent} to {value} to change this.";
    ReasonHdrMonitor => "HDR 开启时不可用。", "Not available while HDR is on.";
    ReasonUnavailable => "当前不可用。", "Not available right now.";
    ChangeOnMonitor => "请在显示器上更改。", "Change this on the monitor.";
    PipHdr => "HDR 开启时不能使用画中画 / 分屏。", "PIP/PBP isn't available while HDR is on.";
    UsbUpstream => "Type B 上行接口", "USB upstream (Type B)";
    NoInputs => "无", "None";
    EditDurations => "编辑时长…", "Edit durations…";
    DurationsTitle => "计时器时长", "Timer durations";
    DurationSlot => "时长 {n}", "Duration {n}";
    Save => "保存", "Save";
    KeepRunning => "关闭窗口后继续运行", "Keep running after the window closes";
    KeepRunningHint => "仍可从菜单栏或系统托盘打开 MonControl", "MonControl stays available from the menu bar or system tray";
    OpenAtLogin => "登录时打开", "Open at login";
    OpenAtLoginHint => "登录系统时自动启动 MonControl", "Start MonControl when you log in";
    OpenAtLoginApproval => "请在系统设置的登录项或启动应用中允许 MonControl", "Allow MonControl in your system's Login Items or Startup apps settings";
    OpenAtLoginUnavailable => "仅安装后的 MonControl 可在登录时打开", "Only the installed MonControl can open at login";
    PreferencesMenu => "偏好设置…", "Preferences…";
    AboutApp => "关于 MonControl", "About MonControl";
    CheckForUpdates => "检查更新…", "Check for Updates…";
    // The application menu; the standard items in the words macOS uses.
    MenuHide => "隐藏 MonControl", "Hide MonControl";
    MenuHideOthers => "隐藏其他", "Hide Others";
    MenuShowAll => "全部显示", "Show All";
    MenuQuit => "退出 MonControl", "Quit MonControl";
    MenuFile => "文件", "File";
    MenuEdit => "编辑", "Edit";
    MenuUndo => "撤销", "Undo";
    MenuRedo => "重做", "Redo";
    MenuCut => "剪切", "Cut";
    MenuCopy => "拷贝", "Copy";
    MenuPaste => "粘贴", "Paste";
    MenuSelectAll => "全选", "Select All";
    MenuView => "显示", "View";
    MenuFullScreen => "切换全屏幕", "Toggle Full Screen";
    MenuGo => "前往", "Go";
    MenuWindow => "窗口", "Window";
    MenuMinimize => "最小化", "Minimize";
    MenuZoom => "缩放", "Zoom";
    MenuClose => "关闭", "Close";
    MenuHelp => "帮助", "Help";
    MenuWebsite => "MonControl 网站", "MonControl Website";
    MenuReportIssue => "报告问题…", "Report an Issue…";
    // Preferences: Updates (#75).
    GroupUpdates => "更新", "Updates";
    CurrentVersion => "版本 {v}", "Version {v}";
    LastChecked => "上次检查：{when}", "Last checked {when}";
    NeverChecked => "尚未检查", "Not checked yet";
    JustNow => "刚刚", "just now";
    MinutesAgo => "{n} 分钟前", "{n} min ago";
    HoursAgo => "{n} 小时前", "{n} h ago";
    DaysAgo => "{n} 天前", "{n} d ago";
    CheckNow => "立即检查", "Check Now";
    AutoCheck => "自动检查更新", "Check automatically";
    FreqOff => "关闭", "Off";
    FreqDaily => "每天", "Daily";
    FreqWeekly => "每周", "Weekly";
    UpdateChannel => "更新通道", "Update channel";
    ChannelStable => "稳定版", "Stable";
    ChannelDev => "开发版", "Development";
    ChannelHint => "开发版每天发布。切回稳定版不会降级，将在下一个稳定版发布时更新。", "Development builds are published daily. Switching back to Stable doesn't downgrade: you get the next stable release.";
    // Preferences: the diagnostic report (#120).
    Diagnostics => "诊断", "Diagnostics";
    DiagnosticReport => "诊断报告", "Diagnostic report";
    DiagnosticReportHint => "汇总版本、显示器读数和日志，供提交 GitHub issue 时使用。", "Gathers versions, monitor readings and the log for a GitHub issue.";
    DiagnosticCreate => "生成…", "Create…";
    DiagnosticPrivacy => "报告不会自动发送，已去除序列号、用户名和个人文件夹路径。分享前请先查看内容。", "Nothing is sent. Serial numbers, your user name and your home folder are left out. Read it before you share it.";
    DiagnosticReading => "正在读取显示器：{done}/{total}", "Reading the monitor: {done} of {total}";
    DiagnosticPreparing => "正在生成报告", "Preparing the report";
    DiagnosticOpenIssue => "打开 GitHub issue", "Open GitHub issue";
    DiagnosticSave => "保存…", "Save…";
    DiagnosticCopy => "复制", "Copy";
    DiagnosticCopied => "已复制", "Copied";
    DiagnosticCopyFailed => "无法复制。请选中文本后手动复制。", "Couldn't copy. Select the text and copy it yourself.";
    DiagnosticSaved => "已保存", "Saved";
    DiagnosticSaveFailed => "无法保存：{error}", "Couldn't save: {error}";
    DiagnosticOpenFailed => "无法打开浏览器。请访问 {url}", "Couldn't open the browser. Go to {url}";
    // Modes: saved-copy sync status (`store::ModeSync`, #12).
    ModeSynced => "已同步", "Synced";
    ModeSaved => "已保存", "Saved";
    ModeNotSaved => "未保存", "Not saved";
    ModeNotSavedHint => "请先在显示器上选择一次该模式，或导入、恢复备份。MonControl 随后会自动保存。", "Select this mode once on the monitor, or import or restore a backup. MonControl then saves it automatically.";
    ApplyNowBody => "如果不应用，MonControl 会保留显示器上该模式的当前设置。", "If you don't apply it, MonControl keeps the monitor's current settings for this mode.";
    AlreadySwitching => "正在切换模式，请等待完成。", "A mode switch is already in progress.";
    OfferStale => "显示器或其模式已改变，未应用任何设置。如需应用，请重新导入或恢复。", "The monitor or its mode changed, so nothing was applied. Import or restore again to apply it.";
    CopySkippedInHdr => "已跳过“{mode}”：HDR 开启时无法应用该模式，该模式保留显示器上的设置。", "Skipped “{mode}”: this mode can't be applied while HDR is on, so it keeps the monitor's settings.";
}

/// `text` with `{name}` placeholders filled.
pub fn fmt(key: Key, lang: Lang, args: &[(&str, &str)]) -> String {
    let mut s = text(key, lang).to_string();
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

/// Two sentences as one line: a space between English sentences, none between Chinese ones.
pub fn sentences(first: &str, second: &str) -> String {
    let sep = if current() == Lang::Zh { "" } else { " " };
    format!("{first}{sep}{second}")
}

pub fn t(key: Key) -> &'static str {
    text(key, current())
}

pub fn tf(key: Key, args: &[(&str, &str)]) -> String {
    fmt(key, current(), args)
}

/// Chinese setting labels by id; English comes from the catalog.
const SETTING_ZH: &[(&str, &str)] = &[
    ("brightness", "亮度"),
    ("contrast", "对比度"),
    ("sharpness", "锐利度"),
    ("image_enhancement", "图像增强"),
    ("color_temperature", "色温"),
    ("color_r", "自定义色温 R"),
    ("color_g", "自定义色温 G"),
    ("color_b", "自定义色温 B"),
    ("low_blue_light", "低蓝光"),
    ("saturation", "饱和度"),
    ("six_axis_r", "六轴 红"),
    ("six_axis_g", "六轴 绿"),
    ("six_axis_b", "六轴 蓝"),
    ("six_axis_c", "六轴 青"),
    ("six_axis_m", "六轴 品红"),
    ("six_axis_y", "六轴 黄"),
    ("gamma", "伽马"),
    ("sdr_brightness_mode", "SDR 亮度"),
    ("hdr_brightness", "HDR 亮度"),
    ("display_hdr", "Display HDR"),
    ("corner_uniformity", "角落均匀度"),
    ("screen_size", "画面比例"),
    ("adaptive_sync", "Adaptive-Sync"),
    ("mprt", "MPRT"),
    ("dsc", "DSC"),
    ("ai_vision", "AI 视觉"),
    ("optix_scope", "Optix Scope"),
    ("optix_scope_ratio", "Optix Scope 倍率"),
    ("crosshair", "AI 准星"),
    ("crosshair_icon", "准星图标"),
    ("crosshair_color_mode", "准星颜色"),
    ("crosshair_size", "准星大小"),
    ("crosshair_r", "准星 红"),
    ("crosshair_g", "准星 绿"),
    ("crosshair_b", "准星 蓝"),
    ("crosshair_x", "准星 X"),
    ("crosshair_y", "准星 Y"),
    ("alarm_clock", "闹钟"),
    ("alarm_clock_preset", "闹钟预设"),
    ("alarm_clock_min_1", "闹钟 1：分钟"),
    ("alarm_clock_sec_1", "闹钟 1：秒"),
    ("alarm_clock_min_2", "闹钟 2：分钟"),
    ("alarm_clock_sec_2", "闹钟 2：秒"),
    ("alarm_clock_min_3", "闹钟 3：分钟"),
    ("alarm_clock_sec_3", "闹钟 3：秒"),
    ("alarm_clock_min_4", "闹钟 4：分钟"),
    ("alarm_clock_sec_4", "闹钟 4：秒"),
    ("alarm_clock_position", "闹钟位置"),
    ("alarm_clock_x", "闹钟 X"),
    ("alarm_clock_y", "闹钟 Y"),
    ("refresh_rate_overlay", "刷新率显示"),
    ("refresh_rate_position", "刷新率位置"),
    ("refresh_rate_x", "刷新率 X"),
    ("refresh_rate_y", "刷新率 Y"),
    ("pip", "画中画"),
    ("pip_size", "画中画大小"),
    ("pip_ratio", "画中画比例"),
    ("pip_position", "画中画位置"),
    ("pip_x", "画中画 X"),
    ("pip_y", "画中画 Y"),
    ("pixel_shift", "像素偏移"),
    ("protect_notice", "面板保护提醒"),
    ("static_screen_detection", "静态画面检测"),
    ("static_screen_start", "静态画面：开始时间"),
    ("static_screen_required", "静态画面：所需时间"),
    ("static_screen_level", "静态画面：降低等级"),
    ("multi_logo_detection", "多台标检测"),
    ("multi_logo_level", "多台标：降低等级"),
    ("taskbar_detection", "任务栏检测"),
    ("taskbar_level", "任务栏：降低等级"),
    ("boundary_detection", "边界检测"),
    ("boundary_level", "边界：降低等级"),
    ("v_split_detection", "垂直分屏检测"),
    ("v_split_level", "垂直分屏：降低等级"),
    ("multi_icon_detection", "多图标检测"),
    ("multi_icon_level", "多图标：降低等级"),
    ("auto_dim", "Auto DIM 控制"),
    ("auto_dim_start", "Auto DIM：开始速度"),
    ("auto_dim_reduce", "Auto DIM：降低速度"),
    ("auto_dim_level", "Auto DIM：降低等级"),
    ("ai_brightness", "AI 亮度"),
    ("ai_brightness_custom", "AI 亮度级别"),
    ("ai_light_sensor", "AI 光传感器"),
    ("osd_transparency", "OSD 透明度"),
    ("osd_timeout", "OSD 显示时间"),
    ("osd_x", "OSD 水平位置"),
    ("osd_y", "OSD 垂直位置"),
    ("info_on_screen", "屏幕信息"),
    ("power_led", "电源指示灯"),
    ("rgb_led", "RGB 灯效开关"),
    ("rgb_brightness", "RGB 亮度"),
    ("auto_scan", "自动扫描输入"),
    ("hdmi_cec", "HDMI CEC"),
    ("ultra_low_power", "超低功耗"),
    ("audio_volume", "音量"),
    ("audio_mute", "静音"),
    ("input_source", "输入源"),
    ("type_c_pd_charge", "Type-C 充电"),
    ("kvm_upstream", "KVM 上行"),
    ("pbp", "画面并排"),
    ("presence_sensing", "人体感应"),
    ("adaptive_dim", "自适应调暗"),
    ("mode", "显示器模式"),
    ("gaming_mode", "游戏模式"),
    ("professional_mode", "专业模式"),
    ("hdcr", "HDCR"),
    ("pip_pbp_mode", "画中画 / 分屏模式"),
    ("pip_source", "画中画输入源"),
    ("navi_key_up", "导航键：上"),
    ("navi_key_down", "导航键：下"),
    ("navi_key_left", "导航键：左"),
    ("navi_key_right", "导航键：右"),
    ("refresh_rate_hz", "当前刷新率（Hz）"),
    ("night_vision", "夜视"),
    ("hdr", "HDR 状态"),
    ("power_button", "电源键"),
    ("optix_scope_size", "Optix Scope 大小"),
    ("pbp_mode", "分屏模式"),
    ("eco_mode", "节能模式"),
    ("smart_crosshair_color", "智能准星颜色"),
    ("pbp_source_1", "分屏输入源 1"),
    ("pbp_source_2", "分屏输入源 2"),
    ("hdmi_2_1", "HDMI 2.1"),
    ("panel_resolution_type", "面板分辨率类型"),
    ("response_time", "响应时间"),
    ("pbp_source", "分屏输入源"),
    ("p1_source", "画面 1 输入源"),
    ("p2_source", "画面 2 输入源"),
    ("p3_source", "画面 3 输入源"),
    ("p4_source", "画面 4 输入源"),
    ("black_equalizer", "暗部平衡"),
    ("game_latency_free", "游戏零延迟"),
    ("aspect_ratio", "画面比例"),
    ("free_sync_status", "FreeSync 状态"),
    ("audio_select", "音频来源"),
    ("eco_friendly", "环保模式"),
    ("auto_brightness_control", "自动亮度控制"),
    ("auto_brightness_custom", "自动亮度：自定义"),
    ("ambient_rgb_light", "环境 RGB 灯光"),
    ("sound_tune", "声音调校"),
    ("dp_overclocking", "DP 超频"),
    ("local_dimming", "区域调光"),
    ("local_dimming_custom", "区域调光：自定义"),
    ("ai_dual_mode", "AI 双模式"),
    ("halo_dimming", "光晕调光"),
    ("brightness_uniformity", "亮度均匀度"),
    ("hue", "色调"),
    ("saturation_r", "饱和度 红"),
    ("saturation_g", "饱和度 绿"),
    ("saturation_b", "饱和度 蓝"),
    ("saturation_c", "饱和度 青"),
    ("saturation_m", "饱和度 品红"),
    ("saturation_y", "饱和度 黄"),
    ("hue_r", "色调 红"),
    ("hue_g", "色调 绿"),
    ("hue_b", "色调 蓝"),
    ("hue_c", "色调 青"),
    ("hue_m", "色调 品红"),
    ("hue_y", "色调 黄"),
];

/// Chinese option labels by the catalog's English option label.
const OPTION_ZH: &[(&str, &str)] = &[
    ("Off", "关"),
    ("Level 1", "等级 1"),
    ("Level 2", "等级 2"),
    ("Level 3", "等级 3"),
    ("Level 4", "等级 4"),
    ("Level 5", "等级 5"),
    ("Slow", "慢"),
    ("Normal", "正常"),
    ("Fast", "快"),
    ("Custom", "自定义"),
    ("Auto", "自动"),
    ("Native", "原生"),
    ("Dynamic", "动态"),
    ("Uniform", "均匀"),
    ("Adaptive", "自适应"),
    ("Top left", "左上"),
    ("Top right", "右上"),
    ("Bottom left", "左下"),
    ("Bottom right", "右下"),
    ("Small", "小"),
    ("Medium", "中"),
    ("Large", "大"),
    ("Full screen", "全屏"),
    ("After 24 hours", "24 小时后"),
    ("16:10 (forced)", "16:10（强制）"),
    ("24.5\"", "24.5 英寸"),
    ("27\"", "27 英寸"),
    ("19\"", "19 英寸"),
    ("24\"", "24 英寸"),
    ("Peak 1300 nits", "峰值 1300 尼特"),
    ("Peak 1500 nits", "峰值 1500 尼特"),
    ("Cust. (True Black 500)", "自定义（True Black 500）"),
    ("Cust. (Peak 1000)", "自定义（峰值 1000）"),
    ("Cust. (Peak 1300)", "自定义（峰值 1300）"),
    ("Uniform HDR", "均匀 HDR"),
    ("Glow Sync +", "Glow Sync +"),
    ("Echo Vision", "Echo Vision"),
    ("Mystic Light", "Mystic Light"),
    ("Peak 1000 nits", "峰值 1000 尼特"),
];

const MODES: &[(&str, &str, &str)] = &[
    ("eco", "省电", "Eco"),
    ("user", "用户", "User"),
    ("premium_color", "高级感配色", "Premium Color"),
    ("fps", "FPS", "FPS"),
    ("racing", "比赛", "Racing"),
    ("rts", "RTS", "RTS"),
    ("rpg", "RPG", "RPG"),
    ("black_white", "黑白", "Black-White"),
    ("reader", "阅读", "Reader"),
    ("cinema", "影院", "Cinema"),
    ("designer", "设计师", "Designer"),
    // The protocol's `hdr` (mode index 8, GI's "HDR") is the OSD's sRGB: read back as mode 8 with
    // the OSD on sRGB and HDR off (operator, 2026-11-28).
    ("srgb", "sRGB", "sRGB"),
    ("adobe_rgb", "Adobe RGB", "Adobe RGB"),
    ("display_p3", "Display-P3", "Display-P3"),
    // GI uses these names for model 145 in every language.
    ("moba", "MOBA", "MOBA"),
    ("arpg", "ARPG", "ARPG"),
    ("brg", "BRG", "BRG"),
    // GI names mode 8 "HDR", not "sRGB", on these older models. Whether their OSD says so is unknown.
    ("hdr_mode", "HDR", "HDR"),
    ("calibration_1", "校准 1", "Calibration 1"),
    ("calibration_2", "校准 2", "Calibration 2"),
    ("calibration_3", "校准 3", "Calibration 3"),
];

fn english_label(id: &str) -> Option<&'static str> {
    moncontrol_protocol::MODELS.iter().flat_map(|m| m.id.catalog()).find(|s| s.id == id).map(|s| s.label)
}

/// The OSD's own names where the catalog's (Gaming Intelligence's) differ: (id, zh, en).
const OSD_NAMES: &[(&str, &str, &str)] = &[
    ("alarm_clock", "计时器", "Timer"),
    ("alarm_clock_preset", "计时器时长", "Timer Duration"),
    ("alarm_clock_position", "计时器位置", "Timer Position"),
    ("alarm_clock_x", "计时器 X", "Timer X"),
    ("alarm_clock_y", "计时器 Y", "Timer Y"),
    ("refresh_rate_overlay", "刷新率", "Refresh Rate"),
    ("info_on_screen", "屏幕信息", "Info. on Screen"),
    ("protect_notice", "面板保护提醒", "Protect Notice"),
    ("auto_scan", "自动扫描", "Auto Scan"),
    ("type_c_pd_charge", "Type-C PD 充电", "Type C PD Charging"),
    ("presence_sensing", "AI Care 传感器", "AI Care Sensor"),
    ("input_source", "输入源", "Input Source"),
    ("kvm_upstream", "KVM", "KVM"),
    ("mprt", "SLMB", "SLMB"),
    ("display_hdr", "DisplayHDR", "DisplayHDR"),
];

pub fn setting_label(id: &str, lang: Lang) -> String {
    if let Some((_, zh, en)) = OSD_NAMES.iter().find(|(k, _, _)| *k == id) {
        return if lang == Lang::Zh { zh } else { en }.to_string();
    }
    let zh = || SETTING_ZH.iter().find(|(k, _)| *k == id).map(|(_, v)| *v);
    match lang {
        Lang::Zh => zh().or_else(|| english_label(id)),
        Lang::En => english_label(id),
    }
    .unwrap_or(id)
    .to_string()
}

/// What a user needs to know before changing a setting: its side effects or limits, written for
/// people (the catalog's notes are evidence notes for developers). (id, zh, en).
const NOTES: &[(&str, &str, &str)] = &[
    (
        "screen_size",
        "16:10 不能与 DSC 或画中画/分屏同时开启。24.5 英寸和 27 英寸会黑屏数秒，刷新率可能降到 60 Hz，需要在电脑上调回。HDR 开启时不可用。",
        "16:10 can't be on together with DSC or PIP/PBP. 24.5\" and 27\" black out the screen for several seconds and may drop the refresh rate to 60 Hz; set it back on the computer. They're unavailable while HDR is on.",
    ),
    (
        "adaptive_sync",
        "不能与 SLMB、画中画/分屏、画面比例或 Optix Scope 同时开启。OLED Anti-Flicker PRO 需要开启它。",
        "Can't be on together with SLMB, PIP/PBP, Screen Size or Optix Scope. OLED Anti-Flicker PRO needs it on.",
    ),
    (
        "mprt",
        "开启后会关闭 Adaptive-Sync；关闭 SLMB 后不会自动恢复。",
        "Turning on switches Adaptive-Sync off; it isn't restored when SLMB is turned off.",
    ),
    ("dsc", "不能与画中画/分屏或画面比例同时开启。", "Can't be on together with PIP/PBP or Screen Size."),
    ("optix_scope", "开启后会关闭 Adaptive-Sync 和画中画。", "Turning on switches Adaptive-Sync and PIP off."),
    (
        "pip",
        "开启后会关闭 Adaptive-Sync、Optix Scope、HDMI CEC 和 DSC，并禁用 DisplayHDR；关闭画中画后 Adaptive-Sync 不会自动恢复。",
        "Turning on switches Adaptive-Sync, Optix Scope, HDMI CEC and DSC off and disables DisplayHDR. Adaptive-Sync isn't restored when PIP closes.",
    ),
    (
        "protect_notice",
        "显示器何时提醒运行面板保护；不会自动开始。",
        "When the monitor reminds you to run Panel Protect. It never starts it.",
    ),
    ("static_screen_detection", "关闭会降低防烧屏保护。", "Off reduces burn-in protection."),
    ("multi_icon_detection", "关闭会降低防烧屏保护。", "Off reduces burn-in protection."),
    (
        "ai_brightness",
        "“自动”和“自定义”会接管亮度，并关闭自适应调暗。",
        "Auto and Custom take over brightness and turn Adaptive Dim off.",
    ),
    (
        "ai_light_sensor",
        "开启后会在所有模式中禁用对比度、色温和低蓝光，并禁用 sRGB、Adobe RGB 和 Display-P3 模式。",
        "Turning on disables Contrast, Color Temperature and Low Blue Light in every mode, and the sRGB, Adobe RGB and Display-P3 modes.",
    ),
    (
        "rgb_led",
        "显示器基础灯效开关（不含 Glow Sync）；RGB 光效由灯效控制程序单独管理。",
        "Basic monitor LED switch (Glow Sync excluded); RGB effects are managed separately.",
    ),
    ("ultra_low_power", "改变显示器的待机行为。", "Changes how the monitor behaves in standby."),
    (
        "audio_mute",
        "取消静音后可能立即以当前音量播放声音。",
        "Unmuting may play audio at the current volume right away.",
    ),
    (
        "type_c_pd_charge",
        "关闭会切断对所连笔记本电脑的 USB-C 供电。",
        "Turning it off cuts USB-C power to a connected laptop.",
    ),
    ("pbp", "在测试设备上开启 PBP 导致画面错乱。", "Turning on PBP garbled the picture on the test unit."),
    (
        "presence_sensing",
        "离开时可能会关闭屏幕或锁定电脑。",
        "It can blank the screen or lock your computer when you leave.",
    ),
    (
        "adaptive_dim",
        "将 AI 亮度设为“自动”或“自定义”时会关闭此项。",
        "Turning AI Brightness to Auto or Custom switches this off.",
    ),
    ("kvm_upstream", "共享 USB Type B 上行接口的输入源。", "The inputs that share the USB Type B upstream port."),
];

/// Why a setting the monitor itself turned off is unavailable, when known (shown only then).
const UNAVAILABLE: &[(&str, &str, &str)] = &[
    ("brightness", "AI 亮度为“自动”或“自定义”时不可用。", "Unavailable while AI Brightness is Auto or Custom."),
    (
        "contrast",
        "AI 光线感应开启时及部分图像模式下不可用。",
        "Unavailable while AI Light Sensor is on and in some picture modes.",
    ),
    ("saturation", "当前图像模式下不可用。", "Unavailable in the current picture mode."),
    (
        "mprt",
        "画中画、PBP 或 16:10 画面比例开启时不可用。",
        "Unavailable while PIP, PBP or the 16:10 screen size is on.",
    ),
    ("display_hdr", "仅在 HDR 开启时可选。", "Only available while HDR is on."),
    ("hdr_brightness", "仅在 HDR 开启时生效。", "Only applies while HDR is on."),
];

pub fn unavailable_reason(id: &str, lang: Lang) -> Option<&'static str> {
    UNAVAILABLE.iter().find(|(k, _, _)| *k == id).map(|(_, zh, en)| if lang == Lang::Zh { *zh } else { *en })
}

/// Short labels for a row shown one level under its parent (a switch disclosure's child, an
/// indented level), where the parent already names the subject: (setting, Chinese, English).
/// The full label stays the control's accessible name, and every other place (tray quick
/// controls, Preferences, dialogs) uses it.
const CONTEXT_LABELS: &[(&str, &str, &str)] = &[
    ("static_screen_start", "开始时间", "Starting In"),
    ("static_screen_required", "所需时间", "Time Required"),
    ("static_screen_level", "降低等级", "Reducing Level"),
    ("multi_logo_level", "降低等级", "Reducing Level"),
    ("multi_icon_level", "降低等级", "Reducing Level"),
    ("taskbar_level", "降低等级", "Reducing Level"),
    ("boundary_level", "降低等级", "Reducing Level"),
    ("v_split_level", "降低等级", "Reducing Level"),
    ("auto_dim_start", "开始速度", "Starting Speed"),
    ("auto_dim_reduce", "降低速度", "Reducing Speed"),
    ("auto_dim_level", "降低等级", "Reducing Level"),
    ("crosshair_icon", "图标", "Icon"),
    ("crosshair_color_mode", "颜色", "Color"),
    ("crosshair_size", "大小", "Size"),
    ("crosshair_x", "位置 X", "Position X"),
    ("crosshair_y", "位置 Y", "Position Y"),
    ("optix_scope_ratio", "倍率", "Ratio"),
];

/// The short label of `id` under its parent ([`CONTEXT_LABELS`]), else its full label.
pub fn context_label(id: &str, lang: Lang) -> String {
    CONTEXT_LABELS
        .iter()
        .find(|(k, _, _)| *k == id)
        .map_or_else(|| setting_label(id, lang), |(_, zh, en)| if lang == Lang::Zh { zh } else { en }.to_string())
}

pub fn setting_note(id: &str, lang: Lang) -> Option<&'static str> {
    NOTES.iter().find(|(k, _, _)| *k == id).map(|(_, zh, en)| if lang == Lang::Zh { *zh } else { *en })
}

/// The label of option `value` of setting `id` (enum domains), else the number the OSD shows.
pub fn option_label(id: &str, value: i32, lang: Lang) -> String {
    use moncontrol_protocol::catalog::Domain;
    let mut settings = moncontrol_protocol::MODELS.iter().flat_map(|m| m.id.catalog()).filter(|s| s.id == id);
    let setting = settings.clone().next();
    // Models offer different options, so take the first one that names this value.
    let en = settings.find_map(|s| match s.domain {
        Domain::Enum { options } => options.iter().find(|(v, _)| *v == value).map(|(_, l)| *l),
        Domain::Bool => Some(if value == 0 { "Off" } else { "On" }),
        _ => None,
    });
    // Options the OSD names differently from the catalog.
    if let Some((_, _, zh, en)) = OPTION_OVERRIDES.iter().find(|(k, v, _, _)| *k == id && *v == value) {
        return if lang == Lang::Zh { zh } else { en }.to_string();
    }
    match (en, lang) {
        (Some("On"), Lang::Zh) => "开".to_string(),
        (Some(en), Lang::Zh) => OPTION_ZH.iter().find(|(k, _)| *k == en).map_or(en, |(_, v)| *v).to_string(),
        (Some(en), Lang::En) => en.to_string(),
        // A number as the OSD counts it: OLED Care levels start at 1, the protocol's at 0.
        (None, _) => (value + setting.map_or(0, |s| s.ui_offset)).to_string(),
    }
}

/// Option labels as the OSD writes them, where they differ from the catalog's: (setting, value,
/// Chinese, English).
const OPTION_OVERRIDES: &[(&str, i32, &str, &str)] = &[
    ("screen_size", 1, "4:3（强制）", "4:3 (Forced)"),
    ("screen_size", 2, "16:9（强制）", "16:9 (Forced)"),
    ("screen_size", 5, "16:10（强制）", "16:10 (Forced)"),
    ("screen_size", 7, "24.5 英寸", "24.5\""),
    ("screen_size", 8, "27 英寸", "27\""),
];

/// The label of `value` from the setting's own `domain`, never another model's: its option name,
/// on/off, or the number the OSD shows (`ui_value`).
pub fn reported_label(domain: moncontrol_protocol::catalog::Domain, ui_value: i32, value: i32, lang: Lang) -> String {
    use moncontrol_protocol::catalog::Domain;
    let en = match domain {
        Domain::Enum { options } => options.iter().find(|(v, _)| *v == value).map(|(_, l)| *l),
        Domain::Bool if value == 0 => Some("Off"),
        Domain::Bool if value == 1 => Some("On"),
        _ => None,
    };
    match (en, lang) {
        (None, _) => ui_value.to_string(),
        (Some("On"), Lang::Zh) => "开".to_string(),
        (Some(en), Lang::Zh) => {
            let mode = MODES.iter().find(|(_, _, e)| *e == en).map(|(_, zh, _)| *zh);
            OPTION_ZH.iter().find(|(k, _)| *k == en).map(|(_, v)| *v).or(mode).unwrap_or(en).to_string()
        }
        (Some(en), Lang::En) => en.to_string(),
    }
}

pub fn mode_label(key: &str, lang: Lang) -> String {
    MODES
        .iter()
        .find(|(k, _, _)| *k == key)
        .map_or(key, |(_, zh, en)| if lang == Lang::Zh { zh } else { en })
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use moncontrol_protocol::MODELS;

    #[test]
    fn every_label_exists_in_both_languages() {
        for lang in [Lang::Zh, Lang::En] {
            for key in Key::ALL {
                assert!(!text(*key, lang).is_empty(), "{key:?} {lang:?}");
            }
            for m in MODELS {
                for s in m.id.catalog() {
                    let label = setting_label(s.id, lang);
                    assert!(!label.is_empty() && label != s.id, "{} {lang:?}", s.id);
                    assert!(SETTING_ZH.iter().any(|(k, _)| *k == s.id), "no Chinese label for {}", s.id);
                }
                for mode in m.id.picture_modes() {
                    assert!(MODES.iter().any(|(k, _, _)| k == mode), "no label for mode {mode}");
                    assert!(!mode_label(mode, lang).is_empty());
                }
            }
        }
        assert_eq!(option_label("pixel_shift", 0, Lang::Zh), "慢");
        assert_eq!(option_label("multi_logo_level", 0, Lang::Zh), "等级 1");
        assert_eq!(option_label("color_temperature", 5, Lang::Zh), "自定义");
        for lang in [Lang::En, Lang::Zh] {
            assert_eq!(option_label("static_screen_level", 0, lang), "1", "levels count from 1, as on the OSD");
            assert_eq!(option_label("auto_dim_level", 5, lang), "6");
            assert_eq!(option_label("brightness", 70, lang), "70");
        }
        assert_eq!(mode_label("premium_color", Lang::Zh), "高级感配色");
        assert_eq!(setting_note("multi_icon_detection", Lang::En), Some("Off reduces burn-in protection."));
        assert_eq!(setting_note("multi_icon_detection", Lang::Zh), Some("关闭会降低防烧屏保护。"));
        // Notes are written for people: every one exists in both languages, ends as a sentence,
        // names a catalogued setting, and never leaks the catalog's developer notes.
        for (id, zh, en) in NOTES {
            assert!(MODELS.iter().any(|m| m.id.catalog().iter().any(|s| s.id == *id)), "{id}");
            assert!(en.ends_with('.') && zh.ends_with('。'), "{id}");
            assert!(!en.contains("protocol") && !en.contains("tested") && !en.contains("UI level"), "{id}");
        }
        assert_eq!(setting_note("corner_uniformity", Lang::En), None, "developer notes stay out of the UI");
        assert_eq!(setting_label("alarm_clock", Lang::En), "Timer", "the OSD's name wins");
        assert_eq!(setting_label("presence_sensing", Lang::En), "AI Care Sensor");
        assert_eq!(setting_label("adaptive_dim", Lang::En), "Adaptive Dim");
        assert_eq!(setting_label("adaptive_dim", Lang::Zh), "自适应调暗");
        assert_eq!(mode_label("black_white", Lang::En), "Black-White");
        for lang in [Lang::En, Lang::Zh] {
            assert_eq!(mode_label("srgb", lang), "sRGB", "mode 8 is the OSD's sRGB");
            assert_eq!(option_label("mode", 8, lang), "sRGB");
        }
        assert_eq!(setting_label("mprt", Lang::Zh), "SLMB", "the OSD's name for the anti-blur switch");
    }

    #[test]
    fn options_only_some_models_have_are_named() {
        use moncontrol_protocol::catalog::Domain;
        for lang in [Lang::En, Lang::Zh] {
            assert_eq!(option_label("screen_size", 3, lang), "1:1");
            assert_eq!(option_label("screen_size", 4, lang), "21:9");
            for s in moncontrol_protocol::MODELS.iter().flat_map(|m| m.id.catalog()) {
                let Domain::Enum { options } = s.domain else { continue };
                for &(v, name) in options {
                    let label = option_label(s.id, v, lang);
                    assert!(label != v.to_string() || name == label, "{} {v} shows as a number", s.id);
                }
            }
        }
    }

    #[test]
    fn a_reported_label_never_borrows_another_models_option() {
        use moncontrol_protocol::catalog::Domain;
        assert_eq!(option_label("color_temperature", 1, Lang::En), "6500K", "the MPG 322UR QD-OLED X24's");
        assert_eq!(reported_label(Domain::Numeric, 1, 1, Lang::En), "1");
        assert_eq!(reported_label(Domain::Range { min: 0, max: 6 }, 7, 6, Lang::Zh), "7", "as the OSD counts it");
        assert_eq!(reported_label(Domain::Bool, 1, 1, Lang::Zh), "开");
        assert_eq!(reported_label(Domain::Bool, 2, 2, Lang::En), "2", "not a known switch value");
        let options = Domain::Enum { options: &[(0, "Reader"), (1, "Off")] };
        assert_eq!(reported_label(options, 0, 0, Lang::Zh), "阅读");
        assert_eq!(reported_label(options, 1, 1, Lang::Zh), "关");
        assert_eq!(reported_label(options, 9, 9, Lang::En), "9");
    }

    #[test]
    fn model_specific_options_use_the_reported_domain() {
        let hdr = [
            ("True Black 500", "True Black 500"),
            ("Peak 1300 nits", "峰值 1300 尼特"),
            ("EOTF Boost", "EOTF Boost"),
            ("Cust. (True Black 500)", "自定义（True Black 500）"),
            ("Cust. (Peak 1300)", "自定义（峰值 1300）"),
            ("Uniform HDR", "均匀 HDR"),
        ];
        for (key, id, expected) in [
            ("meg_x", "display_hdr", &hdr[..]),
            ("mpg341cqr_qd_oled_x36", "display_hdr", &hdr[..5]),
            ("mpgoled322urdy24", "display_hdr", &[hdr[0], ("Peak 1500 nits", "峰值 1500 尼特"), hdr[2], hdr[5]][..]),
            (
                "meg_x",
                "rgb_led",
                &[
                    ("Off", "关"),
                    ("Glow Sync +", "Glow Sync +"),
                    ("Echo Vision", "Echo Vision"),
                    ("Mystic Light", "Mystic Light"),
                ][..],
            ),
        ] {
            let model = MODELS.iter().find(|m| m.key == key).unwrap();
            let domain = model.id.catalog().iter().find(|s| s.id == id).unwrap().domain;
            for (v, &(en, zh)) in expected.iter().enumerate() {
                let v = v as i32;
                assert_eq!(reported_label(domain, v, v, Lang::En), en);
                assert_eq!(reported_label(domain, v, v, Lang::Zh), zh);
            }
            assert!(!domain.contains(expected.len() as i32));
        }
    }

    #[test]
    fn language_resolution() {
        assert_eq!(resolve("system", Some("zh-Hans-CN")), Lang::Zh);
        assert_eq!(resolve("system", Some("en-GB")), Lang::En);
        assert_eq!(resolve("system", None), Lang::En);
        assert_eq!(resolve("zh", Some("en-GB")), Lang::Zh);
        assert_eq!(fmt(Key::Mismatch, Lang::En, &[("n", "2")]), "Sent, but 2 values read back differently");
    }
}
