//! In-memory mirror of Gaming Intelligence's `ProfileInfo` for the MPG 322UR QD-OLED X24.
//!
//! Only the state the MPG 322UR QD-OLED X24 code paths read or write is modelled. Every field keeps the
//! app's three properties (`value`, `enabled`, `visible`) so the write builder can emit
//! `0xFF` for disabled fields exactly like `ConvertProfileCMDToByte`.

use super::fields::{CMD_FIELDS, Cmd, NUM_FIELDS, Num};
use super::mode::Mode;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CmdState {
    pub value: i32,
    pub enabled: bool,
    pub visible: bool,
}

/// Picture-mode availability list (`List<ModeInfo>`); only the `Enabled` bit matters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeList {
    enabled: [bool; Mode::COUNT],
}

impl Default for ModeList {
    fn default() -> Self {
        // ModeInfo.Enabled defaults to false in the app; SyncStatusToProfile sets the MPG 322UR QD-OLED X24 ones.
        Self { enabled: [false; Mode::COUNT] }
    }
}

impl ModeList {
    pub fn get(&self, m: Mode) -> bool {
        self.enabled[m as usize]
    }
    pub fn set(&mut self, m: Mode, on: bool) {
        self.enabled[m as usize] = on;
    }
    pub fn iter(&self) -> impl Iterator<Item = (Mode, bool)> + '_ {
        Mode::ALL.iter().map(move |&m| (m, self.get(m)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// `ProfileInfo.Type`: the picture mode this profile belongs to (encoded at byte 71).
    pub mode: Mode,
    /// Gaming.HDMIConsoleMode (MAG401QR20 only), outside the MPG 322UR QD-OLED X24 command table.
    pub hdmi_console_mode: CmdState,
    cmds: Vec<CmdState>,
    nums: Vec<i32>,
}

impl Profile {
    /// Equivalent to `new ProfileInfo(mode)` in the app (app defaults for value/enabled/visible).
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            hdmi_console_mode: CmdState { value: 0, enabled: true, visible: true },
            cmds: CMD_FIELDS
                .iter()
                .map(|f| CmdState { value: f.default, enabled: f.default_enabled, visible: f.default_visible })
                .collect(),
            nums: NUM_FIELDS.iter().map(|f| f.default).collect(),
        }
    }

    pub fn cmd(&self, c: Cmd) -> CmdState {
        self.cmds[c.0 as usize]
    }
    pub fn value(&self, c: Cmd) -> i32 {
        self.cmds[c.0 as usize].value
    }
    pub fn enabled(&self, c: Cmd) -> bool {
        self.cmds[c.0 as usize].enabled
    }
    pub fn set_value(&mut self, c: Cmd, v: i32) {
        self.cmds[c.0 as usize].value = v;
    }
    pub fn set_enabled(&mut self, c: Cmd, on: bool) {
        self.cmds[c.0 as usize].enabled = on;
    }
    pub fn set_visible(&mut self, c: Cmd, on: bool) {
        self.cmds[c.0 as usize].visible = on;
    }

    pub fn num(&self, n: Num) -> i32 {
        self.nums[n.0 as usize]
    }
    pub fn flag(&self, n: Num) -> bool {
        self.nums[n.0 as usize] != 0
    }
    pub fn set_num(&mut self, n: Num, v: i32) {
        self.nums[n.0 as usize] = v;
    }
    pub fn set_flag(&mut self, n: Num, on: bool) {
        self.nums[n.0 as usize] = on as i32;
    }

    /// Iterate BaseCmd fields as (path, state).
    pub fn cmd_fields(&self) -> impl Iterator<Item = (&'static str, CmdState)> + '_ {
        CMD_FIELDS.iter().zip(self.cmds.iter()).map(|(f, s)| (f.path, *s))
    }
    /// Iterate plain fields as (path, is_bool, value).
    pub fn num_fields(&self) -> impl Iterator<Item = (&'static str, bool, i32)> + '_ {
        NUM_FIELDS.iter().zip(self.nums.iter()).map(|(f, v)| (f.path, f.is_bool, *v))
    }

    pub fn find_cmd(path: &str) -> Option<Cmd> {
        CMD_FIELDS.iter().position(|f| f.path == path).map(|i| Cmd(i as u16))
    }
    pub fn find_num(path: &str) -> Option<Num> {
        NUM_FIELDS.iter().position(|f| f.path == path).map(|i| Num(i as u16))
    }
    pub fn command_type(c: Cmd) -> u16 {
        CMD_FIELDS[c.0 as usize].command_type
    }
    pub fn path(c: Cmd) -> &'static str {
        CMD_FIELDS[c.0 as usize].path
    }
}
