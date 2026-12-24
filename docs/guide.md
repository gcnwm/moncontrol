# MonControl User Guide

[简体中文](guide.zh-CN.md)

This guide covers the MonControl desktop app on macOS, Windows, and Linux. For the command-line tool, see the [CLI Reference](cli.md).

## First Launch

Connect your monitor's USB upstream cable (USB-B or USB-C) before opening MonControl. On Windows, close MSI Gaming Intelligence first so it does not compete for the HID device.

On the first launch, MonControl opens the main window and saves your initial preferences.

After the first launch, startup depends on your platform and the **Keep running after the window closes** setting in **Preferences**:

- **macOS and Windows:** MonControl starts in the menu bar or system tray without opening the main window, and stays running when you close the main window. On macOS, the Dock icon and application menu appear while the main window is open and hide again when you close it.
- **Linux:** Because a Linux desktop may not have a system tray, **Keep running after the window closes** defaults to off. The main window opens at every launch and closing it quits the app. If your desktop has a tray and you want background mode, turn **Keep running after the window closes** on in **Preferences**.

MonControl enforces a single running instance. Launching it a second time focuses the running app and exits.

## Tray Panel

Click the MonControl icon in the menu bar or system tray to open the tray panel. Press `Escape` to close it. Right-click the tray icon for a menu with **Open MonControl**, **Check for Updates…** (macOS and Windows), and **Quit**.

The tray panel header shows:

- The connected monitor's title without brand and panel type (for example, `MPG 322UR X24`) and an **HDR** badge when HDR is active.
- Action buttons: **Clean screen** (shown only on models with Panel Protect), **Open MonControl**, and **Quit**.
- A picture-mode selector and the time recorded since the last screen cleaning.

Below the header are your quick controls. By default, MonControl shows:

- **Brightness**
- **SDR Brightness**
- **Low Blue Light**
- **Auto DIM Control**
- **Static Screen Detection**

Controls not supported by the connected monitor are skipped.

### Customising the Tray Panel

Open **Preferences** and scroll to **Quick controls** (this list is for the tray panel, separate from the quick controls on **Overview**). The two panes sit side by side:

- **In the tray** (left): shows the entries currently in the tray, in order.
- **Available** (right): lists **Layout** items (**Group**, **Separator**, **Space**) followed by the remaining writable settings grouped by OSD page.

To edit the list:

- Drag items between panes or reorder them in **In the tray**.
- Click **+** to add an item or **×** to remove it.
- With the keyboard, focus a row's drag handle and press the Up or Down arrow keys to move it.

**Group** headers are named automatically after the OSD menu of the first setting below them, and can be collapsed or expanded in the tray. Empty groups and leading or trailing separators and spaces are hidden in the tray.

## Main Window

The main window sidebar mirrors the monitor's own OSD menus. Use the sidebar or press `⌘1`–`⌘9` on macOS (`Ctrl+1`–`Ctrl+9` on Windows and Linux) to switch pages, and `⌘,` (`Ctrl+,`) to open **Preferences**.

### Overview

**Overview** gives a quick look at panel care, current monitor status, and the controls you use most.

- **OLED Care:** Shows **Since last cleaning** with **Last cleaning** and **Clean screen** on models with Panel Protect, plus **Protections** (which tells you whether any OLED Care switch is off), **Pixel Shift**, **Protect Notice**, and **Total use**. Usage time is what MonControl recorded while it could read the monitor, because the monitor does not report panel hours over USB.
- **Status:** Shows **HDR**, **Input Source**, **Adaptive-Sync**, and **Picture mode**. Unknown or unanswered readings show `—`.
- **Quick controls:** Holds your own list of controls in one card (defaults to **Brightness**), separate from the tray panel's list. While HDR is on, **Brightness** automatically becomes **HDR Brightness** unless **HDR Brightness** is already in the list.

Click any fact value (except **Total use**) to jump to the sidebar page it comes from.

#### Choosing Your Quick Controls

Click **Edit…** on **Quick controls** to open **Edit quick controls**. Drag or add settings between **On Overview** and **Available** (without groups, separators, or spaces), add **Picture mode** if you want it there, or click **Restore default**.

On read-only models, **Overview** shows a read-only note at the top (unless experimental writes are on), shows **Brightness** in **Status** in place of **Adaptive-Sync**, and omits **Quick controls**.

### Monitor Pages

Under **Monitor**, the sidebar lists seven OSD pages. If the connected model has none of a page's settings, the page stays in the sidebar and shows **MonControl can't read these settings on this model**:

- **AI Navigator:** **AI Crosshair** (icon, Adaptive or Custom color, size, and an interactive **Position** preview with precision X/Y fields), **AI Vision**, **AI Care Sensor** and **Adaptive Dim** (read-only), **AI Brightness** (with level), and **AI Light Sensor**.
- **Gaming Features:** **KVM** (read-only), **SLMB**, **Optix Scope** (with **Ratio**), **SDR Brightness**, **Corner Uniformity**, **DisplayHDR** (with **HDR Brightness** while HDR is on), **DSC**, **Adaptive-Sync**, **Timer** (four duration slots edited via **Edit durations…**, plus position), **Refresh Rate** overlay, and **Screen Size**.
- **Modes:** Picture-mode tabs at the top, followed by the current mode's picture settings (**Brightness**, **Contrast**, **Sharpness**, **Image Enhancement**, **Color Temperature** with custom RGB, **Low Blue Light**, **Saturation**, **Gamma**, and a collapsible **Six-axis color** group). Profile actions sit in the title bar.
- **Input Source:** Current **Input Source** (read-only), **Type C PD Charging** (read-only), and **Auto Scan**. MonControl does not switch inputs or USB-C power because either can drop the video signal or a laptop's power.
- **PIP/PBP:** **PIP** (size, ratio, position) and **PBP** (read-only).
- **OLED Care:** On models with Panel Protect, a **Panel** card with **Since last cleaning**, **Clean screen**, **Last cleaning**, **Protect Notice**, and **Panel Protect notifications**; followed by **Pixel Shift**, **Static Screen Detection**, **Element Detection** (Multi Logo, Multi Icon, Taskbar, Boundary, V-Split, on models that have them), and **Auto DIM Control**.
- **General:** **Power LED**, **Audio** (volume and mute), **RGB LED** (and brightness), **OSD Menu** (transparency, time out, X/Y position), **Ultra Low Power**, **HDMI CEC**, and **Info. on Screen**.

On any continuous slider (more than 10 steps), click the numeric value readout (or press `Return`/`Space` when focused) to type a number directly. Press `Enter` or leave the field to apply, or `Escape` to cancel. Numbers outside the setting's range are clamped to the nearest bound.

## Picture Modes and Saved Profiles

On the **Modes** page, each picture mode appears as a tab. Hover a tab to see its status:

- **Synced:** The monitor's current mode matches the copy saved by MonControl.
- **Saved:** MonControl has a saved copy for this mode.
- **Not saved** (marked with a dot): No copy is saved yet. Select that mode once on the monitor in SDR, or import/restore a backup, and MonControl saves it automatically.

### Automatic Backup

Whenever MonControl performs a trusted SDR read on a writable monitor, it automatically saves a copy of the current picture mode's settings. Auto-backup does not run in HDR or in demo mode.

### Switching Picture Modes

Click a saved mode tab on **Modes** (or choose a mode in the tray panel) to switch to it. Arrow keys do not switch mode tabs so you cannot trigger a write by accident.

A mode switch applies only that mode's picture settings (**Brightness**, **Contrast**, **Sharpness**, **Image Enhancement**, **Color Temperature** and custom RGB, **Low Blue Light**, **Saturation**, **Six-axis color**, and **Gamma**). Other settings stay as the monitor has them.

By default, MonControl asks before switching:

- Safe switches from a saved copy show **Apply**, **Apply & don't ask again**, and **Cancel**. You can re-enable the prompt later in **Preferences** → **Confirmations**.
- Switches with non-safe side effects, import/restore apply offers, and retries after the monitor state changed always ask with **Apply** and **Cancel**.

### Back Up, Import, and Restore

The title bar on **Modes** (and the **File** menu on macOS) provides three profile commands:

- **Back up profiles…:** Choose which saved modes to export and save them to a MonControl JSON backup file (`moncontrol-profiles.json`). Disabled when no profiles are saved.
- **More profile actions (`⋯`) → Import Gaming Intelligence profiles…:** Open a Gaming Intelligence profile export (`.txt` or `.json`), preview the modes in the file, and choose which ones to import.
- **More profile actions (`⋯`) → Restore profiles…:** Open a MonControl backup (`.json`), review which modes will **Add** or **Replace** saved copies, and restore the selected ones.

If an imported or restored file includes the picture mode currently active on the monitor, MonControl does not silently overwrite it. Instead, it asks to apply it (for example, **Apply “FPS” to the monitor now?**). Choose **Apply** to send it through the normal confirmed switch, or **Cancel** to keep the monitor's current settings for that mode. If HDR is on and the mode cannot be applied in HDR, MonControl skips it with a notice.

## HDR Behaviour

MonControl checks both the monitor's dedicated HDR query and its status report before planning any write. If either is unknown or they disagree, MonControl refuses all writes rather than guessing.

While HDR is on (on the MSI MPG 322UR QD-OLED X24):

- Settings that the monitor's OSD disables in HDR (**AI Vision**, **AI Brightness** and level, **AI Light Sensor**, **Optix Scope** and ratio, **SDR Brightness**, and **PIP/PBP**), plus the picture settings Gaming Intelligence does not send in HDR (**Brightness**, **Contrast**, **Color Temperature**, **Low Blue Light**, **Saturation**, **Six-axis color**, and **Gamma**), are greyed out with **Not available while HDR is on.** Custom RGB is also unavailable when Color Temperature or its Custom option is disabled.
- **DisplayHDR** becomes available on **Gaming Features**, and **HDR Brightness** appears under it. **HDR Brightness** is writable under **EOTF Boost** as well.
- The **sRGB**, **Adobe RGB**, **Display-P3**, and **Black-White** picture mode tabs are disabled.
- The **PIP/PBP** page shows a banner explaining that PIP/PBP is unavailable while HDR is on.
- Other supported settings (such as **Sharpness**, **Pixel Shift**, **Power LED**, **Audio**, and **OSD Menu**) remain writable.

While HDR is off (SDR), **DisplayHDR** is greyed out and **HDR Brightness** is hidden.

## Read-Only Models

Only the **MSI MPG 322UR QD-OLED X24** is writable today. All other supported models—both combined-report models and the 103 short-command models listed in the [README](../README.md#supported-monitors--compatibility)—are read-only.

On a read-only model:

- You can view the monitor's current picture mode and settings in the app and CLI.
- Short-command models answer one setting at a time, so a full read takes a few seconds. Any setting the monitor does not answer for displays as `—`. Because their OSD menu layouts are not confirmed, MonControl does not apply the MSI MPG 322UR QD-OLED X24's hiding rules, notes, or option name overrides to them.
- Every setting change, picture-mode switch, profile capture, and Panel Protect command is refused.

The only exception is [Experimental Writes](#experimental-writes) for eligible short-command models in a development build.

## Panel Protect and Reminders

Panel Protect controls appear only on models where the maintenance command is verified (currently the **MSI MPG 322UR QD-OLED X24**).

### Manual Screen Cleaning

- On **Overview** or **OLED Care**, click **Clean screen**. MonControl asks **Start screen cleaning?**; click **Start cleaning** to send the command.
- In the tray panel header, click the **Clean screen** icon. It turns into a **Confirm** button in place for 4 seconds; click **Confirm** to start cleaning, or wait for it to fold back.

During cleaning, the screen goes dark for a few minutes and recovers automatically. Keep the monitor powered on. MonControl disables writes while cleaning is active; click **Screen is back** if the monitor finishes early.

### Panel Protect Reminders

On **OLED Care**, **Protect Notice** sets when the monitor itself reminds you (`Auto` or `After 24 hours`). Changing it never starts cleaning.

**Panel Protect notifications** (on **OLED Care**) is off by default:

- **Off:** Your monitor's own OSD handles reminders.
- **On:** MonControl polls the monitor for reminder events and delivers them as native OS notifications, plus a banner with **Review reminder** on **Overview**, **OLED Care**, and the tray panel.

Clicking a notification or **Review reminder** opens a dialog with **Run Panel Protect**, **Later** (when the reminder supports postponing), and **Cancel**. Closing the dialog with **Dismiss** or `Escape` sends nothing to the monitor.

If notification permission is denied, notifications are unavailable in the current runtime (such as an unpackaged macOS build), or delivery fails, MonControl turns **Panel Protect notifications** back off so reminders continue to appear on the monitor's OSD.

## Preferences

Open **Preferences** from the gear button at the bottom of the sidebar or with `⌘,` (`Ctrl+,`). Sections appear in this order:

1. **Language:** Choose **System**, **中文**, or **English**. Changes apply immediately.
2. **Startup and background:**
   - **Keep running after the window closes:** Keep MonControl available in the menu bar or system tray after closing the main window. Default: on on macOS and Windows, off on Linux.
   - **Open at login:** Start MonControl automatically when you sign in. Managed by the OS; if the OS requires your approval in Login Items or Startup apps, MonControl shows a banner. Only installed packages can enable this.
3. **Updates** *(macOS and Windows only)*: Shows the running version, relative time since the last check, **Check Now**, **Check automatically** (**Off**, **Daily**, **Weekly**; default **Daily**), and **Update channel** (**Stable** or **Development**).
4. **Confirmations:** **Confirm before switching picture mode** (default on). Controls whether safe saved picture-mode switches prompt before applying.
5. **Quick controls:** The two-pane arranger for the tray panel (separate from **Overview**'s **Quick controls**).
6. **Command-line tool (moncontrol):** Install, update, or uninstall the bundled `moncontrol` CLI into your user directory without administrator privileges. If an unrelated file already exists at the target path, MonControl reports a conflict and leaves it untouched. If the install directory is not on your `PATH`, a banner shows which directory to add.
7. **Experimental** *(development builds only, when an eligible short-command model is connected)*: **Try changing brightness and contrast** for the connected model.
8. **Diagnostics:** **Diagnostic report** with **Create…**.

## Updates and Channels

Automatic updates are available on packaged macOS (Apple Silicon) and Windows (x86_64) builds. Linux packages do not self-update and hide the **Updates** section.

- **Automatic checks:** MonControl runs a quiet check at launch, then checks every 15 minutes whether a scheduled check is due (**Daily** by default, **Weekly**, or **Off**). Quiet checks only prompt when a newer update is available.
- **Manual checks:** Use **Check Now** in **Preferences**, or **Check for Updates…** in the application menu or tray menu, to see all outcomes including up-to-date status and errors.
- **Channels:** **Stable** follows tagged releases (`vX.Y.Z`). **Development** follows daily `dev` prereleases. Switching from **Development** back to **Stable** does not downgrade; you will be offered the next stable release with a higher version. Changing the frequency or channel does not start a check immediately.

## Experimental Writes

In a **development build** (a `dev` channel build or local debug build), owners of read-only short-command models that report their HDR state see **Preferences** → **Experimental** → **Try changing brightness and contrast**. Stable builds never offer or allow this.

- Off by default, enabled per model after confirming a warning dialog. Note your current brightness and contrast in the monitor's OSD before turning it on.
- Only **Brightness** and **Contrast** are unlocked, and only in the desktop app (not via the CLI or IPC).
- Requires HDR to be reported off and a recognized picture mode.
- Every change is sent once and read back twice, checking that the target value matches and that mode, HDR, and the other setting did not change. If anything differs or read-back fails, MonControl turns experimental writes off for that model automatically.
- Every attempt and its read-back result are recorded in the [Diagnostic Report](#diagnostic-report) so you can share the evidence in a monitor report.

## Diagnostic Report

Open **Preferences** → **Diagnostics** → **Diagnostic report** → **Create…** to generate a plain-text report for a GitHub issue.

- MonControl generates the report only when you ask and never sends it automatically.
- It reads connected MSI monitors using the same read-only probe as `moncontrol probe` (which can take up to a minute) and collects version, update channel, OS, recent changes in this session, and the last 20 KiB of the app log (for installed packages).
- Serial numbers, EDID, HID device paths, your user name, your home folder path, and saved profiles are excluded or redacted. Review the text in the dialog before sharing.
- Use **Copy**, **Save…** (`moncontrol-report.txt`), or **Open GitHub issue** (which opens the issue form chooser without prefilling any data).

## Where MonControl Stores Data

MonControl stores user data under your user account without requiring administrator privileges:

| Data | macOS | Windows | Linux |
| --- | --- | --- | --- |
| App preferences, usage, and `mode_profiles_v1.json` | `~/Library/Application Support/dev.zois.moncontrol/` | `%APPDATA%\dev.zois.moncontrol\` | `$XDG_DATA_HOME/dev.zois.moncontrol/` (default `~/.local/share/dev.zois.moncontrol/`) |
| Installed CLI (`Preferences` → `Command-line tool`) | `~/.local/bin/moncontrol` (symlink) | `%LOCALAPPDATA%\MonControl\bin\moncontrol.exe` (copy) | `~/.local/bin/moncontrol` (symlink, or copy from an AppImage) |
| CLI install metadata | `~/.local/share/moncontrol/cli-install.json` | `%LOCALAPPDATA%\MonControl\cli-install.json` | `~/.local/share/moncontrol/cli-install.json` |
| Local IPC socket and HID lock | `~/Library/Caches/moncontrol/` (`daemon.sock`, `hid.lock`) | Named pipe `\\.\pipe\moncontrol-<SID>` and `Local\MonControl_HID` mutex | `$XDG_RUNTIME_DIR/moncontrol/` (or `~/.cache/moncontrol/`) (`daemon.sock`, `hid.lock`) |
| App installation (installer) | `/Applications/MonControl.app` | `%LOCALAPPDATA%\Programs\MonControl\` | Wherever you keep the AppImage or extracted AppDir |

## Uninstalling

Before removing the app, open **Preferences** to:

1. Click **Uninstall** under **Command-line tool (moncontrol)** if you installed the CLI from Preferences.
2. Turn off **Open at login** if it is enabled.
3. Quit MonControl.

Then remove the application:

- **macOS:** Drag `MonControl.app` from `/Applications` to the Trash. To remove saved data, delete `~/Library/Application Support/dev.zois.moncontrol/` and `~/Library/Caches/moncontrol/`.
- **Windows:** Uninstall **MonControl** from Windows Settings → Installed apps. The uninstaller removes the app, its own **Open at login** registry entry, and the `PATH` entry it added (leaving any other entries untouched). For the portable ZIP, delete the extracted folder. To remove saved data, delete `%APPDATA%\dev.zois.moncontrol\` (and `%LOCALAPPDATA%\MonControl\` if present).
- **Linux:** Delete the AppImage or extracted AppDir. To remove saved data, delete `~/.local/share/dev.zois.moncontrol/` (or `$XDG_DATA_HOME/dev.zois.moncontrol/`), `~/.local/share/moncontrol/`, and `~/.cache/moncontrol/` (or `$XDG_RUNTIME_DIR/moncontrol/`). To remove the USB udev rule:

  ```sh
  sudo rm /etc/udev/rules.d/70-moncontrol.rules
  sudo udevadm control --reload-rules
  ```

  Then unplug and reconnect the monitor's USB cable.

## Troubleshooting

### Monitor Not Found

- Confirm the monitor's USB upstream cable (USB-B or USB-C) is connected to the computer, not just DisplayPort or HDMI video.
- Click **Retry** in the app or reconnect the USB cable.
- On Linux, make sure the udev rule is installed and that you reconnected the USB cable afterwards.
- If your monitor is an older MSI model that uses USB ID `0416:5020` or `1038:1126`, MonControl does not claim it automatically yet. Create a **Diagnostic report** or run `moncontrol probe` and open a monitor report issue.

### MSI Gaming Intelligence Is Running

If you see **MSI Gaming Intelligence is using the monitor. Quit it and try again.** — exit MSI Gaming Intelligence completely (including its system tray icon and background process) and click **Retry**.

### Linux USB Permissions

MonControl runs as your normal user—do not run it as `root`. Install `packaging/linux/70-moncontrol.rules` into `/etc/udev/rules.d/70-moncontrol.rules`, reload udev rules, and replug the USB cable. See [`packaging/linux/README-udev.txt`](../packaging/linux/README-udev.txt) for exact commands.

### Unknown Model

Several MSI monitors share the same USB ID (`1462:3FA3` or `1462:3FA4`). MonControl reads the model index reported by the monitor and refuses unrecognized models rather than sending incompatible packets. Open **Preferences** → **Diagnostics** → **Diagnostic report** → **Create…** (or run `moncontrol probe`) and submit a monitor report on GitHub.

### Setting Is Greyed Out

A setting is disabled when:

- **HDR is on** and the monitor's OSD or Gaming Intelligence disables that setting in HDR (**Not available while HDR is on.**)
- **A parent setting is off** or set to another option (for example, **Turn on PIP to change this.** or **Brightness** while **AI Brightness** is Auto/Custom).
- **The current picture mode or AI Light Sensor disables it** (on **Modes**, per-mode exclusions are hidden instead of greyed out).
- **The setting is read-only** (**Change this on the monitor.**) because changing it over USB can cut video, power, or lock the PC.
- **The monitor model is read-only**, or Panel Protect cleaning is in progress.

### Verification Mismatch or Reconnecting

After every write, MonControl re-reads the monitor to confirm the change took effect. If the monitor briefly drops off USB after a change (some scaler or mode changes re-enumerate USB) or read-back differs, MonControl disables writes and runs a read-only recovery sequence with delays of 1, 2, 4, and 8 seconds between reads (reading at about 1, 3, 7, and 15 seconds after the failure). It never resends the write automatically. If read-back still differs, the control reverts to the monitor's reported value and shows the error on that row (and as a toast in the tray panel).

### CLI / Daemon Version Mismatch

If `moncontrol` reports a protocol version mismatch (`daemon_version_mismatch`), the installed CLI is from a different MonControl version than the running desktop app. Open **Preferences** → **Command-line tool (moncontrol)** and click **Update** (or **Uninstall** and **Install**). On release builds, MonControl refreshes stale managed copies automatically on startup, except Unix symlinks pointing to another app path.
