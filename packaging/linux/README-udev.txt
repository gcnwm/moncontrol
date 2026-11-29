MonControl Linux USB permissions
===============================

MonControl runs as your normal user. Do not run the app or CLI as root.
On a systemd/logind desktop, install the supplied rule once:

  sudo install -m 644 70-moncontrol.rules /etc/udev/rules.d/70-moncontrol.rules
  sudo udevadm control --reload-rules

Then unplug and reconnect the monitor's USB cable. The active local seat receives
access to the supported monitor's hidraw interface through TAG+="uaccess".
The rule does not change input source, KVM, or any monitor settings.
On desktops without logind/uaccess, ask your distribution about local USB access;
do not substitute a world-writable hidraw rule.

The rule is also in usr/share/moncontrol inside the AppDir. Without extracting:

  ./MonControl-<version>-<build>-linux-<arch>.AppImage --print-udev-rules

If FUSE is unavailable, use the tarball or your AppImage runtime's
--appimage-extract option, then run MonControl.AppDir/AppRun (or squashfs-root/AppRun).
AppRun --print-udev-rules also works from an extracted directory.

Preferences can optionally install moncontrol into ~/.local/bin. Inside an
AppImage it copies the CLI rather than linking to the temporary mount, so it
continues working after the app exits. Add ~/.local/bin to PATH yourself if needed.
Updates and uninstall refuse files that no longer match the recorded managed hash.

To remove this USB rule:
  sudo rm /etc/udev/rules.d/70-moncontrol.rules
  sudo udevadm control --reload-rules
Then reconnect the monitor's USB cable.
