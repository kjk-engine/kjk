// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.
#![cfg_attr(target_os = "windows", allow(dead_code))]

mod parser;

use crate::ev::{self, Axis, AxisOrBtn, Button};
use gilrs_core::EvCode;
use gilrs_core::native_ev_codes as nec;

use std::collections::HashMap;
use std::env;
use std::error::Error;
use std::fmt::{Display, Formatter, Result as FmtResult, Write as _};

use fnv::FnvHashMap;
use uuid::Uuid;
use vec_map::VecMap;

pub(crate) use self::parser::AxisRange;
use self::parser::{Error as ParserError, ErrorKind as ParserErrorKind, Parser, Token};

/// Platform name used by SDL mappings
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd"))]
const SDL_PLATFORM_NAME: &str = "Linux";
#[cfg(target_os = "macos")]
const SDL_PLATFORM_NAME: &str = "Mac OS X";
#[cfg(target_os = "windows")]
const SDL_PLATFORM_NAME: &str = "Windows";
#[cfg(all(
    not(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd")),
    not(target_os = "macos"),
    not(target_os = "windows")
))]
const SDL_PLATFORM_NAME: &str = "Unknown";

#[derive(Debug, Clone, Copy)]
#[cfg_attr(test, derive(PartialEq))]
pub(crate) struct HalfAxisTarget {
    pub target: AxisOrBtn,
    pub output: AxisRange,
    pub inverted: bool,
}

#[derive(Debug, Clone, Copy, Default)]
#[cfg_attr(test, derive(PartialEq))]
pub(crate) struct HalfAxisMapping {
    pub upper: Option<HalfAxisTarget>,
    pub lower: Option<HalfAxisTarget>,
}

#[derive(Debug)]
#[cfg_attr(test, derive(PartialEq))]
/// Store mappings from one `EvCode` (`u16`) to another.
///
/// This struct is internal, `MappingData` is exported in public interface as `Mapping`.
pub struct Mapping {
    mappings: FnvHashMap<EvCode, AxisOrBtn>,
    /// Axes split into upper (`+aN`) and/or lower (`-aN`) halves (for example,
    /// combined trigger axes `lefttrigger:+a2,righttrigger:-a2` or axis D-pads).
    half_axes: FnvHashMap<EvCode, HalfAxisMapping>,
    /// Axes mapped with a trailing `~`, whose values are inverted.
    inverted: Vec<EvCode>,
    name: String,
    default: bool,
    hats_mapped: u8,
}

impl Mapping {
    pub fn new() -> Self {
        Mapping {
            mappings: FnvHashMap::default(),
            half_axes: FnvHashMap::default(),
            inverted: Vec::new(),
            name: String::new(),
            default: false,
            hats_mapped: 0,
        }
    }

    pub fn default(gamepad: &gilrs_core::Gamepad) -> Self {
        use self::Axis as Ax;
        use self::AxisOrBtn::*;

        macro_rules! fnv_map {
            ( $( $key:expr => $elem:expr ),* ) => {
                {
                    let mut map = FnvHashMap::default();
                    $(
                        map.insert($key, $elem);
                    )*

                    map
                }
            };
        }

        let mut mappings = fnv_map![
            nec::BTN_SOUTH => Btn(Button::South),
            nec::BTN_EAST => Btn(Button::East),
            nec::BTN_C => Btn(Button::C),
            nec::BTN_NORTH => Btn(Button::North),
            nec::BTN_WEST => Btn(Button::West),
            nec::BTN_Z => Btn(Button::Z),
            nec::BTN_LT => Btn(Button::LeftTrigger),
            nec::BTN_RT => Btn(Button::RightTrigger),
            nec::BTN_LT2 => Btn(Button::LeftTrigger2),
            nec::BTN_RT2 => Btn(Button::RightTrigger2),
            nec::BTN_SELECT => Btn(Button::Select),
            nec::BTN_START => Btn(Button::Start),
            nec::BTN_MODE => Btn(Button::Mode),
            nec::BTN_LTHUMB => Btn(Button::LeftThumb),
            nec::BTN_RTHUMB => Btn(Button::RightThumb),
            nec::BTN_DPAD_UP => Btn(Button::DPadUp),
            nec::BTN_DPAD_DOWN => Btn(Button::DPadDown),
            nec::BTN_DPAD_LEFT => Btn(Button::DPadLeft),
            nec::BTN_DPAD_RIGHT => Btn(Button::DPadRight),

            nec::AXIS_LT => Btn(Button::LeftTrigger),
            nec::AXIS_RT => Btn(Button::RightTrigger),
            nec::AXIS_LT2 => Btn(Button::LeftTrigger2),
            nec::AXIS_RT2 => Btn(Button::RightTrigger2),

            nec::AXIS_LSTICKX => Axis(Ax::LeftStickX),
            nec::AXIS_LSTICKY => Axis(Ax::LeftStickY),
            nec::AXIS_LEFTZ => Axis(Ax::LeftZ),
            nec::AXIS_RSTICKX => Axis(Ax::RightStickX),
            nec::AXIS_RSTICKY => Axis(Ax::RightStickY),
            nec::AXIS_RIGHTZ => Axis(Ax::RightZ),
            nec::AXIS_DPADX => Axis(Ax::DPadX),
            nec::AXIS_DPADY => Axis(Ax::DPadY)
        ];

        // Remove all mappings that don't have corresponding element in gamepad. Partial fix to #83
        let axes = [
            nec::AXIS_DPADX,
            nec::AXIS_DPADY,
            nec::AXIS_LEFTZ,
            nec::AXIS_LSTICKX,
            nec::AXIS_LSTICKY,
            nec::AXIS_RSTICKX,
            nec::AXIS_RSTICKY,
            nec::AXIS_LT,
            nec::AXIS_LT2,
            nec::AXIS_RT,
            nec::AXIS_RT2,
            nec::AXIS_RIGHTZ,
        ];
        let btns = [
            nec::BTN_SOUTH,
            nec::BTN_NORTH,
            nec::BTN_WEST,
            nec::BTN_WEST,
            nec::BTN_C,
            nec::BTN_Z,
            nec::BTN_LT,
            nec::BTN_LT2,
            nec::BTN_RT,
            nec::BTN_RT2,
            nec::BTN_SELECT,
            nec::BTN_START,
            nec::BTN_MODE,
            nec::BTN_LTHUMB,
            nec::BTN_RTHUMB,
            nec::BTN_DPAD_DOWN,
            nec::BTN_DPAD_LEFT,
            nec::BTN_DPAD_RIGHT,
            nec::BTN_DPAD_UP,
        ];

        for axis in &axes {
            if !gamepad.axes().contains(axis) {
                mappings.remove(axis);
            }
        }

        for btn in &btns {
            if !gamepad.buttons().contains(btn) {
                mappings.remove(btn);
            }
        }

        Mapping {
            mappings,
            half_axes: FnvHashMap::default(),
            inverted: Vec::new(),
            name: String::new(),
            default: true,
            hats_mapped: 0,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn from_data(
        data: &MappingData,
        buttons: &[EvCode],
        axes: &[EvCode],
        name: &str,
        uuid: Uuid,
    ) -> Result<(Self, String), MappingError> {
        use crate::constants::*;

        if !Self::is_name_valid(name) {
            return Err(MappingError::InvalidName);
        }

        let mut mappings = FnvHashMap::default();
        let mut sdl_mappings = format!("{},{},", uuid.as_simple(), name);

        {
            let mut add_button = |ident, ev_code, mapped_btn| {
                Self::add_button(
                    ident,
                    ev_code,
                    mapped_btn,
                    buttons,
                    &mut sdl_mappings,
                    &mut mappings,
                )
            };

            for (button, &ev_code) in &data.buttons {
                match button as u16 {
                    BTN_SOUTH => add_button("a", ev_code, Button::South)?,
                    BTN_EAST => add_button("b", ev_code, Button::East)?,
                    BTN_WEST => add_button("x", ev_code, Button::West)?,
                    BTN_NORTH => add_button("y", ev_code, Button::North)?,
                    BTN_LT => add_button("leftshoulder", ev_code, Button::LeftTrigger)?,
                    BTN_RT => add_button("rightshoulder", ev_code, Button::RightTrigger)?,
                    BTN_LT2 => add_button("lefttrigger", ev_code, Button::LeftTrigger2)?,
                    BTN_RT2 => add_button("righttrigger", ev_code, Button::RightTrigger2)?,
                    BTN_SELECT => add_button("back", ev_code, Button::Select)?,
                    BTN_START => add_button("start", ev_code, Button::Start)?,
                    BTN_MODE => add_button("guide", ev_code, Button::Mode)?,
                    BTN_LTHUMB => add_button("leftstick", ev_code, Button::LeftThumb)?,
                    BTN_RTHUMB => add_button("rightstick", ev_code, Button::RightThumb)?,
                    BTN_DPAD_UP => add_button("dpup", ev_code, Button::DPadUp)?,
                    BTN_DPAD_DOWN => add_button("dpdown", ev_code, Button::DPadDown)?,
                    BTN_DPAD_LEFT => add_button("dpleft", ev_code, Button::DPadLeft)?,
                    BTN_DPAD_RIGHT => add_button("dpright", ev_code, Button::DPadRight)?,
                    BTN_C => add_button("c", ev_code, Button::C)?,
                    BTN_Z => add_button("z", ev_code, Button::Z)?,
                    BTN_UNKNOWN => return Err(MappingError::UnknownElement),
                    _ => unreachable!(),
                }
            }
        }

        {
            let mut add_axis = |ident, ev_code, mapped_axis| {
                Self::add_axis(
                    ident,
                    ev_code,
                    mapped_axis,
                    axes,
                    &mut sdl_mappings,
                    &mut mappings,
                )
            };

            for (axis, &ev_code) in &data.axes {
                match axis as u16 {
                    AXIS_LSTICKX => add_axis("leftx", ev_code, Axis::LeftStickX)?,
                    AXIS_LSTICKY => add_axis("lefty", ev_code, Axis::LeftStickY)?,
                    AXIS_RSTICKX => add_axis("rightx", ev_code, Axis::RightStickX)?,
                    AXIS_RSTICKY => add_axis("righty", ev_code, Axis::RightStickY)?,
                    AXIS_LEFTZ => add_axis("leftz", ev_code, Axis::LeftZ)?,
                    AXIS_RIGHTZ => add_axis("rightz", ev_code, Axis::RightZ)?,
                    AXIS_UNKNOWN => return Err(MappingError::UnknownElement),
                    _ => unreachable!(),
                }
            }
        }

        let mapping = Mapping {
            mappings,
            half_axes: FnvHashMap::default(),
            inverted: Vec::new(),
            name: name.to_owned(),
            default: false,
            hats_mapped: 0,
        };

        Ok((mapping, sdl_mappings))
    }

    pub fn parse_sdl_mapping(
        line: &str,
        buttons: &[EvCode],
        axes: &[EvCode],
    ) -> Result<Self, ParseSdlMappingError> {
        let mut mapping = Mapping::new();
        let mut parser = Parser::new(line);

        let mut uuid: Option<Uuid> = None;
        while let Some(token) = parser.next_token() {
            if let Err(ref e) = token {
                if e.kind() == &ParserErrorKind::EmptyValue {
                    continue;
                }
            }

            let token = token?;

            match token {
                Token::Platform(platform) => {
                    if platform != SDL_PLATFORM_NAME {
                        warn!("Mappings for different platform – {}", platform);
                    }
                }
                Token::Uuid(v) => uuid = Some(v),

                Token::Name(name) => mapping.name = name.to_owned(),
                Token::AxisMapping {
                    from,
                    to,
                    input,
                    output,
                    inverted,
                } => {
                    let axis = axes.get(from as usize).cloned();
                    if let Some(axis) = axis {
                        match input {
                            AxisRange::Full => {
                                mapping.half_axes.remove(&axis);
                                mapping.mappings.insert(axis, to);
                                if inverted && !mapping.inverted.contains(&axis) {
                                    mapping.inverted.push(axis);
                                }
                            }
                            AxisRange::UpperHalf => {
                                mapping.mappings.remove(&axis);
                                mapping.half_axes.entry(axis).or_default().upper =
                                    Some(HalfAxisTarget {
                                        target: to,
                                        output,
                                        inverted,
                                    });
                            }
                            AxisRange::LowerHalf => {
                                mapping.mappings.remove(&axis);
                                mapping.half_axes.entry(axis).or_default().lower =
                                    Some(HalfAxisTarget {
                                        target: to,
                                        output,
                                        inverted,
                                    });
                            }
                        }
                    } else {
                        warn!(
                            "SDL-mapping {} {}: Unknown axis a{}",
                            uuid.unwrap(),
                            mapping.name,
                            from
                        )
                    }
                }
                Token::ButtonMapping { from, to, .. } => {
                    let btn = buttons.get(from as usize).cloned();

                    if let Some(btn) = btn {
                        mapping.mappings.insert(btn, to);
                    } else {
                        warn!(
                            "SDL-mapping {} {}: Unknown button b{}",
                            uuid.unwrap(),
                            mapping.name,
                            from
                        )
                    }
                }
                Token::HatMapping {
                    hat, direction, to, ..
                } => {
                    if hat != 0 {
                        warn!(
                            "Hat mappings are only supported for dpads (requested to map hat \
                             {}.{} to {:?}",
                            hat, direction, to
                        );
                    } else {
                        // We  don't have anything like "hat" in gilrs, so let's jus assume that
                        // user want to map dpad axes.
                        //
                        // We have to add mappings for axes AND buttons, because axis_dpad_to_button
                        // filter may transform event to button event.
                        let (from_axis, from_btn) = match direction {
                            1 => (nec::AXIS_DPADY, nec::BTN_DPAD_UP),
                            4 => (nec::AXIS_DPADY, nec::BTN_DPAD_DOWN),
                            2 => (nec::AXIS_DPADX, nec::BTN_DPAD_RIGHT),
                            8 => (nec::AXIS_DPADX, nec::BTN_DPAD_LEFT),
                            0 => continue, // FIXME: I have no idea what 0 means here
                            _ => return Err(ParseSdlMappingError::UnknownHatDirection),
                        };

                        if to.is_button() {
                            match to {
                                AxisOrBtn::Btn(Button::DPadLeft | Button::DPadRight) => {
                                    mapping
                                        .mappings
                                        .insert(from_axis, AxisOrBtn::Axis(Axis::DPadX));
                                }
                                AxisOrBtn::Btn(Button::DPadUp | Button::DPadDown) => {
                                    mapping
                                        .mappings
                                        .insert(from_axis, AxisOrBtn::Axis(Axis::DPadY));
                                }
                                _ => (),
                            }
                            mapping.mappings.insert(from_btn, to);
                        } else {
                            mapping.mappings.insert(from_axis, to);
                        }

                        mapping.hats_mapped |= direction as u8;
                    }
                }
            }
        }

        Ok(mapping)
    }

    fn add_button(
        ident: &str,
        ev_code: EvCode,
        mapped_btn: Button,
        buttons: &[EvCode],
        sdl_mappings: &mut String,
        mappings: &mut FnvHashMap<EvCode, AxisOrBtn>,
    ) -> Result<(), MappingError> {
        let n_btn = buttons
            .iter()
            .position(|&x| x == ev_code)
            .ok_or(MappingError::InvalidCode(ev::Code(ev_code)))?;
        let _ = write!(sdl_mappings, "{}:b{},", ident, n_btn);
        mappings.insert(ev_code, AxisOrBtn::Btn(mapped_btn));
        Ok(())
    }

    fn add_axis(
        ident: &str,
        ev_code: EvCode,
        mapped_axis: Axis,
        axes: &[EvCode],
        sdl_mappings: &mut String,
        mappings: &mut FnvHashMap<EvCode, AxisOrBtn>,
    ) -> Result<(), MappingError> {
        let n_axis = axes
            .iter()
            .position(|&x| x == ev_code)
            .ok_or(MappingError::InvalidCode(ev::Code(ev_code)))?;
        let _ = write!(sdl_mappings, "{}:a{},", ident, n_axis);
        mappings.insert(ev_code, AxisOrBtn::Axis(mapped_axis));
        Ok(())
    }

    fn is_name_valid(name: &str) -> bool {
        !name.chars().any(|x| x == ',')
    }

    pub fn map(&self, code: &EvCode) -> Option<AxisOrBtn> {
        self.mappings.get(code).cloned()
    }

    pub(crate) fn half_axis(&self, code: &EvCode) -> Option<HalfAxisMapping> {
        self.half_axes.get(code).copied()
    }

    pub(crate) fn half_axis_rev(&self, el: &AxisOrBtn) -> Option<(EvCode, bool)> {
        for (&code, halves) in &self.half_axes {
            if halves.upper.is_some_and(|h| &h.target == el) {
                return Some((code, true));
            }
            if halves.lower.is_some_and(|h| &h.target == el) {
                return Some((code, false));
            }
        }
        None
    }

    pub fn is_inverted(&self, code: &EvCode) -> bool {
        self.inverted.contains(code)
    }

    pub fn map_rev(&self, el: &AxisOrBtn) -> Option<EvCode> {
        self.mappings
            .iter()
            .find(|x| x.1 == el)
            .map(|x| *x.0)
            .or_else(|| {
                self.half_axes
                    .iter()
                    .find(|(_, halves)| {
                        halves.upper.is_some_and(|h| &h.target == el)
                            || halves.lower.is_some_and(|h| &h.target == el)
                    })
                    .map(|(code, _)| *code)
            })
    }

    pub fn is_default(&self) -> bool {
        self.default
    }

    /// Return bit field with mapped hats. Only for mappings created from SDL format this function
    /// can return non-zero value.
    pub fn hats_mapped(&self) -> u8 {
        self.hats_mapped
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ParseSdlMappingError {
    UnknownHatDirection,
    ParseError(ParserError),
}

impl From<ParserError> for ParseSdlMappingError {
    fn from(f: ParserError) -> Self {
        ParseSdlMappingError::ParseError(f)
    }
}

impl Error for ParseSdlMappingError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if let ParseSdlMappingError::ParseError(ref err) = self {
            Some(err)
        } else {
            None
        }
    }
}

impl Display for ParseSdlMappingError {
    fn fmt(&self, fmt: &mut Formatter<'_>) -> FmtResult {
        match self {
            ParseSdlMappingError::UnknownHatDirection => {
                fmt.write_str("hat direction wasn't 1, 2, 4 or 8")
            }
            ParseSdlMappingError::ParseError(_) => fmt.write_str("parsing error"),
        }
    }
}

/// Whether `uuid` follows SDL's standard hardware GUID layout:
/// `[bus_lo, 0x00, crc_lo, crc_hi, vid_lo, vid_hi, 0, 0, pid_lo, pid_hi, 0, 0, ver_lo, ver_hi, drv, drv_data]`.
fn is_hardware_guid(uuid: Uuid) -> bool {
    let b = uuid.as_bytes();
    b[1] == 0
        && b[6] == 0
        && b[7] == 0
        && b[10] == 0
        && b[11] == 0
        && (b[4] != 0 || b[5] != 0)
        && (b[8] != 0 || b[9] != 0)
}

/// Canonicalize a hardware SDL GUID by zeroing bytes 2..4 (SDL 2.26+ CRC16),
/// since `gilrs-core` backends emit zero CRC bytes while Steam's
/// `SDL_GAMECONTROLLERCONFIG` includes a CRC16.
fn strip_crc(uuid: Uuid) -> Uuid {
    if !is_hardware_guid(uuid) {
        return uuid;
    }
    let mut b = *uuid.as_bytes();
    b[2] = 0;
    b[3] = 0;
    Uuid::from_bytes(b)
}

/// Canonicalize a hardware SDL GUID by zeroing both CRC16 (bytes 2..4) and
/// firmware/kernel version (bytes 12..14) for SDL-style version-blind fallback.
fn strip_crc_and_version(uuid: Uuid) -> Uuid {
    let mut b = *uuid.as_bytes();
    b[2] = 0;
    b[3] = 0;
    b[12] = 0;
    b[13] = 0;
    Uuid::from_bytes(b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MatchKind {
    Exact,
    VersionBlind,
}

/// Built-in overrides for Windows WGI (`RawGameController`) where the upstream
/// `platform:Windows` DirectInput mapping in `SDL_GameControllerDB` disagrees
/// with WGI's HID-ordered axes and buttons. Loaded after `gamecontrollerdb.txt`
/// and before `SDL_GAMECONTROLLERCONFIG` so user/Steam env overrides still win.
///
/// Google Stadia Controller (`18d1:9400`): its HID report descriptor exposes
/// axes `[X(LX), Y(LY), Z(RX), Rz(RY), Accelerator(RT), Brake(LT)]` and buttons
/// `[A, B, X, Y, LB, RB, Back, Start, Guide, L3, R3]` — identical to Linux and
/// macOS. The upstream `platform:Windows` DirectInput line (`rightx:a3,righty:a4,
/// start:b9,...`) leaves right-stick X unmapped, maps RT (`a4`) to `righty`
/// (camera pitch), and breaks Start (`b7`).
#[cfg(any(all(target_os = "windows", feature = "wgi"), test))]
pub(crate) const WGI_INCLUDED_OVERRIDES: &str = "\
03000000d11800000094000000000000,Google Stadia Controller,a:b0,b:b1,back:b6,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,guide:b8,leftshoulder:b4,leftstick:b9,lefttrigger:a5,leftx:a0,lefty:a1,rightshoulder:b5,rightstick:b10,righttrigger:a4,rightx:a2,righty:a3,start:b7,x:b2,y:b3,platform:Windows,\n";

#[derive(Debug, Clone, PartialEq, Eq)]
enum VersionBlindEntry {
    /// All entries sharing `(bustype, vid, pid, drv)` agree on their control layout
    /// (or an explicit `SDL_GAMECONTROLLERCONFIG` override supplied this entry).
    Unique(String),
    /// Multiple database entries for the same `(bustype, vid, pid, drv)` use
    /// conflicting layouts across firmware/kernel revisions; refuse to guess.
    Ambiguous,
}

/// The control-mapping body of an SDL line (after `uuid,name,`), ignoring the
/// human-readable name when comparing sibling firmware revisions.
fn mapping_body(line: &str) -> &str {
    let mut parts = line.splitn(3, ',');
    let _ = parts.next();
    let _ = parts.next();
    parts.next().unwrap_or("")
}

#[derive(Debug)]
pub struct MappingDb {
    mappings: HashMap<Uuid, String>,
    version_blind: HashMap<Uuid, VersionBlindEntry>,
}

impl MappingDb {
    pub fn new() -> Self {
        MappingDb {
            mappings: HashMap::new(),
            version_blind: HashMap::new(),
        }
    }

    pub fn add_included_mappings(&mut self) {
        self.insert_with_mode(
            include_str!(concat!(env!("OUT_DIR"), "/gamecontrollerdb.txt")),
            SDL_PLATFORM_NAME,
            false,
        );
        #[cfg(all(target_os = "windows", feature = "wgi"))]
        self.insert_with_mode(WGI_INCLUDED_OVERRIDES, SDL_PLATFORM_NAME, true);
    }

    pub fn add_env_mappings(&mut self) {
        if let Ok(mapping) = env::var("SDL_GAMECONTROLLERCONFIG") {
            self.insert_with_mode(&mapping, SDL_PLATFORM_NAME, true);
        }
    }

    pub fn insert(&mut self, s: &str) {
        self.insert_with_mode(s, SDL_PLATFORM_NAME, true);
    }

    #[cfg(test)]
    pub(crate) fn insert_for_platform(
        &mut self,
        s: &str,
        target_platform: &str,
        is_override: bool,
    ) {
        self.insert_with_mode(s, target_platform, is_override);
    }

    fn insert_with_mode(&mut self, s: &str, target_platform: &str, is_override: bool) {
        for mapping in s.lines() {
            let pat = "platform:";
            if let Some(offset) = mapping.find(pat).map(|o| o + pat.len()) {
                let s = &mapping[offset..];
                let end = s.find(',').unwrap_or(s.len());

                if &s[..end] != target_platform {
                    continue;
                }
            }

            if let Some(uuid) = mapping
                .split(',')
                .next()
                .and_then(|s| Uuid::parse_str(s).ok())
            {
                let key = strip_crc(uuid);
                self.mappings.insert(key, mapping.to_owned());
                if is_hardware_guid(uuid) {
                    let vb_key = strip_crc_and_version(uuid);
                    if is_override {
                        self.version_blind
                            .insert(vb_key, VersionBlindEntry::Unique(mapping.to_owned()));
                    } else {
                        let new_body = mapping_body(mapping);
                        match self.version_blind.get_mut(&vb_key) {
                            None => {
                                self.version_blind
                                    .insert(vb_key, VersionBlindEntry::Unique(mapping.to_owned()));
                            }
                            Some(VersionBlindEntry::Unique(existing))
                                if mapping_body(existing) == new_body =>
                            {
                                *existing = mapping.to_owned();
                            }
                            Some(entry) => {
                                *entry = VersionBlindEntry::Ambiguous;
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub fn get(&self, uuid: Uuid) -> Option<&str> {
        self.get_with_kind(uuid).map(|(s, _)| s)
    }

    pub(crate) fn get_with_kind(&self, uuid: Uuid) -> Option<(&str, MatchKind)> {
        let key = strip_crc(uuid);
        if let Some(m) = self.mappings.get(&key) {
            return Some((m.as_str(), MatchKind::Exact));
        }
        if is_hardware_guid(uuid) {
            let vb_key = strip_crc_and_version(uuid);
            if let Some(VersionBlindEntry::Unique(m)) = self.version_blind.get(&vb_key) {
                return Some((m.as_str(), MatchKind::VersionBlind));
            }
        }
        None
    }

    pub fn len(&self) -> usize {
        self.mappings.len()
    }
}

/// Stores data used to map gamepad buttons and axes.
///
/// After you add all mappings, use
/// [`Gamepad::set_mapping(…)`](struct.Gamepad.html#method.set_mapping) to change mapping of
/// existing gamepad.
///
/// See `examples/mapping.rs` for more detailed example.
#[derive(Debug, Clone, Default)]
// Re-exported as Mapping
pub struct MappingData {
    buttons: VecMap<EvCode>,
    axes: VecMap<EvCode>,
}

impl MappingData {
    /// Creates new `Mapping`.
    pub fn new() -> Self {
        MappingData {
            buttons: VecMap::with_capacity(18),
            axes: VecMap::with_capacity(11),
        }
    }

    /// Returns `EvCode` associated with button index.
    pub fn button(&self, idx: Button) -> Option<ev::Code> {
        self.buttons.get(idx as usize).cloned().map(ev::Code)
    }

    /// Returns `EvCode` associated with axis index.
    pub fn axis(&self, idx: Axis) -> Option<ev::Code> {
        self.axes.get(idx as usize).cloned().map(ev::Code)
    }

    /// Inserts new button mapping.
    pub fn insert_btn(&mut self, from: ev::Code, to: Button) -> Option<ev::Code> {
        self.buttons.insert(to as usize, from.0).map(ev::Code)
    }

    /// Inserts new axis mapping.
    pub fn insert_axis(&mut self, from: ev::Code, to: Axis) -> Option<ev::Code> {
        self.axes.insert(to as usize, from.0).map(ev::Code)
    }

    /// Removes button and returns associated `NativEvCode`.
    pub fn remove_button(&mut self, idx: Button) -> Option<ev::Code> {
        self.buttons.remove(idx as usize).map(ev::Code)
    }

    /// Removes axis and returns associated `NativEvCode`.
    pub fn remove_axis(&mut self, idx: Axis) -> Option<ev::Code> {
        self.axes.remove(idx as usize).map(ev::Code)
    }
}

/// The error type for functions related to gamepad mapping.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MappingError {
    /// Gamepad does not have element referenced by `EvCode`.
    InvalidCode(ev::Code),
    /// Name contains comma (',').
    InvalidName,
    /// This function is not implemented for current platform.
    NotImplemented,
    /// Gamepad is not connected.
    NotConnected,
    /// Same gamepad element is referenced by axis and button.
    DuplicatedEntry,
    /// `Mapping` with `Button::Unknown` or `Axis::Unknown`.
    UnknownElement,
    /// `Mapping` have button or axis that are not present in SDL2.
    NotSdl2Compatible,
}

impl Error for MappingError {}

impl Display for MappingError {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        let sbuf;
        let s = match self {
            MappingError::InvalidCode(code) => {
                sbuf = format!("gamepad does not have element with {}", code);
                sbuf.as_ref()
            }
            MappingError::InvalidName => "name can not contain comma",
            MappingError::NotImplemented => {
                "current platform does not implement setting custom mappings"
            }
            MappingError::NotConnected => "gamepad is not connected",
            MappingError::DuplicatedEntry => {
                "same gamepad element is referenced by axis and button"
            }
            MappingError::UnknownElement => "Button::Unknown and Axis::Unknown are not allowed",
            MappingError::NotSdl2Compatible => "one of buttons or axes is not compatible with SDL2",
        };

        f.write_str(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ev::{Axis, Button};
    use gilrs_core::EvCode;
    use gilrs_core::native_ev_codes as nec;
    use uuid::Uuid;
    // Do not include platform, mapping from (with UUID modified)
    // https://github.com/gabomdq/SDL_GameControllerDB/blob/master/gamecontrollerdb.txt
    const TEST_STR: &str = "03000000260900008888000000010001,GameCube {WiseGroup USB \
                            box},a:b0,b:b2,y:b3,x:b1,start:b7,rightshoulder:b6,dpup:h0.1,dpleft:\
                            h0.8,dpdown:h0.4,dpright:h0.2,leftx:a0,lefty:a1,rightx:a2,righty:a3,\
                            lefttrigger:a4,righttrigger:a5,";

    const BUTTONS: [EvCode; 15] = [
        nec::BTN_SOUTH,
        nec::BTN_EAST,
        nec::BTN_C,
        nec::BTN_NORTH,
        nec::BTN_WEST,
        nec::BTN_Z,
        nec::BTN_LT,
        nec::BTN_RT,
        nec::BTN_LT2,
        nec::BTN_RT2,
        nec::BTN_SELECT,
        nec::BTN_START,
        nec::BTN_MODE,
        nec::BTN_LTHUMB,
        nec::BTN_RTHUMB,
    ];

    const AXES: [EvCode; 12] = [
        nec::AXIS_LSTICKX,
        nec::AXIS_LSTICKY,
        nec::AXIS_LEFTZ,
        nec::AXIS_RSTICKX,
        nec::AXIS_RSTICKY,
        nec::AXIS_RIGHTZ,
        nec::AXIS_DPADX,
        nec::AXIS_DPADY,
        nec::AXIS_RT,
        nec::AXIS_LT,
        nec::AXIS_RT2,
        nec::AXIS_LT2,
    ];

    #[test]
    fn mapping() {
        Mapping::parse_sdl_mapping(TEST_STR, &BUTTONS, &AXES).unwrap();
    }

    #[test]
    fn inverted_axis_mapping() {
        let s =
            "030000007e0500006920000000000000,Test Pad,leftx:a0,lefty:a1~,rightx:a2,righty:a3~,";
        let m = Mapping::parse_sdl_mapping(s, &BUTTONS, &AXES).unwrap();
        assert!(!m.is_inverted(&AXES[0]));
        assert!(m.is_inverted(&AXES[1]));
        assert!(!m.is_inverted(&AXES[2]));
        assert!(m.is_inverted(&AXES[3]));
    }

    #[test]
    fn from_data() {
        let uuid = Uuid::nil();
        let name = "Best Gamepad";
        let buttons = BUTTONS.iter().cloned().map(ev::Code).collect::<Vec<_>>();
        let axes = AXES.iter().cloned().map(ev::Code).collect::<Vec<_>>();

        let mut data = MappingData::new();
        data.insert_axis(axes[0], Axis::LeftStickX);
        data.insert_axis(axes[1], Axis::LeftStickY);
        data.insert_axis(axes[2], Axis::LeftZ);
        data.insert_axis(axes[3], Axis::RightStickX);
        data.insert_axis(axes[4], Axis::RightStickY);
        data.insert_axis(axes[5], Axis::RightZ);

        data.insert_btn(buttons[0], Button::South);
        data.insert_btn(buttons[1], Button::East);
        data.insert_btn(buttons[3], Button::North);
        data.insert_btn(buttons[4], Button::West);
        data.insert_btn(buttons[5], Button::Select);
        data.insert_btn(buttons[6], Button::Start);
        data.insert_btn(buttons[7], Button::DPadDown);
        data.insert_btn(buttons[8], Button::DPadLeft);
        data.insert_btn(buttons[9], Button::RightThumb);

        let (mappings, sdl_mappings) =
            Mapping::from_data(&data, &BUTTONS, &AXES, name, uuid).unwrap();
        let sdl_mappings = Mapping::parse_sdl_mapping(&sdl_mappings, &BUTTONS, &AXES).unwrap();
        assert_eq!(mappings, sdl_mappings);

        let incorrect_mappings = Mapping::from_data(&data, &BUTTONS, &AXES, "Inval,id name", uuid);
        assert_eq!(Err(MappingError::InvalidName), incorrect_mappings);

        data.insert_btn(ev::Code(nec::BTN_DPAD_RIGHT), Button::DPadRight);
        let incorrect_mappings = Mapping::from_data(&data, &BUTTONS, &AXES, name, uuid);
        assert_eq!(
            Err(MappingError::InvalidCode(ev::Code(nec::BTN_DPAD_RIGHT))),
            incorrect_mappings
        );

        data.insert_btn(ev::Code(BUTTONS[3]), Button::Unknown);
        let incorrect_mappings = Mapping::from_data(&data, &BUTTONS, &AXES, name, uuid);
        assert_eq!(Err(MappingError::UnknownElement), incorrect_mappings);
    }

    #[test]
    fn with_mappings() {
        let mappings = format!(
            "\nShould be ignored\nThis also should,be ignored\n\n{}",
            TEST_STR
        );
        let mut db = MappingDb::new();
        db.add_included_mappings();
        db.insert(&mappings);

        assert_eq!(
            Some(TEST_STR),
            db.get(Uuid::parse_str("03000000260900008888000000010001").unwrap())
        );
    }

    #[test]
    fn half_axis_mapping_preserves_both_halves() {
        let steam_win = "03000000de280000ff11000000000000,Steam Virtual Gamepad,\
            a:b0,b:b1,back:b6,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,\
            leftshoulder:b4,leftstick:b8,lefttrigger:+a2,leftx:a0,lefty:a1,\
            rightshoulder:b5,rightstick:b9,righttrigger:-a2,rightx:a3,righty:a4,\
            start:b7,x:b2,y:b3,";
        let m = Mapping::parse_sdl_mapping(steam_win, &BUTTONS, &AXES).unwrap();
        let halves = m.half_axis(&AXES[2]).expect("a2 should be a half-axis");
        assert_eq!(
            halves.upper.map(|h| h.target),
            Some(AxisOrBtn::Btn(Button::LeftTrigger2))
        );
        assert_eq!(
            halves.lower.map(|h| h.target),
            Some(AxisOrBtn::Btn(Button::RightTrigger2))
        );
        assert_eq!(m.map(&AXES[2]), None);
        assert_eq!(
            m.map_rev(&AxisOrBtn::Btn(Button::LeftTrigger2)),
            Some(AXES[2])
        );
        assert_eq!(
            m.map_rev(&AxisOrBtn::Btn(Button::RightTrigger2)),
            Some(AXES[2])
        );
        assert_eq!(m.map(&AXES[3]), Some(AxisOrBtn::Axis(Axis::RightStickX)));
        assert_eq!(m.map(&AXES[4]), Some(AxisOrBtn::Axis(Axis::RightStickY)));
        assert_eq!(m.map(&BUTTONS[7]), Some(AxisOrBtn::Btn(Button::Start)));
    }

    #[test]
    fn crc16_and_version_blind_guid_fallback() {
        let mut db = MappingDb::new();
        let included_steam = "03000000de280000ff11000001000000,Steam Virtual Gamepad,\
            a:b0,start:b7,leftx:a0,lefty:a1,rightx:a3,righty:a4,lefttrigger:a2,righttrigger:a5,platform:Linux,";
        let included_stadia = "05000000d11800000094000000010000,Google Stadia Controller,\
            a:b0,start:b7,leftx:a0,lefty:a1,rightx:a2,righty:a3,righttrigger:a4,lefttrigger:a5,platform:Linux,";
        // Conflicting siblings for the same (bus, vid, pid) must NOT guess via version-blind fallback.
        let conflict_v1 = "03000000c82d00000161000000010000,Pad V1,a:b0,b:b1,platform:Linux,";
        let conflict_v2 = "03000000c82d00000161000000020000,Pad V2,a:b1,b:b0,platform:Linux,";
        db.insert_for_platform(included_steam, "Linux", false);
        db.insert_for_platform(included_stadia, "Linux", false);
        db.insert_for_platform(conflict_v1, "Linux", false);
        db.insert_for_platform(conflict_v2, "Linux", false);

        // Steam SDL 2.26+ override carrying a non-zero CRC16 in bytes 2..4 must override
        // the zero-CRC included entry and match gilrs-core's zero-CRC UUID.
        let env_crc_steam = "0300a067de280000ff11000001000000,Steam Virtual Gamepad Custom,\
            a:b0,start:b7,leftx:a0,lefty:a1,rightx:a3,righty:a4,lefttrigger:a2,righttrigger:a5,platform:Linux,";
        db.insert_for_platform(env_crc_steam, "Linux", true);

        let zero_crc = Uuid::parse_str("03000000de280000ff11000001000000").unwrap();
        assert_eq!(
            db.get_with_kind(zero_crc),
            Some((env_crc_steam, MatchKind::Exact))
        );

        // Stadia Bluetooth with a newer firmware version (0x0200 instead of 0x0100)
        // must match via version-blind fallback instead of dropping to Mapping::default.
        let newer_bt_stadia = Uuid::parse_str("05000000d11800000094000000020000").unwrap();
        assert_eq!(
            db.get_with_kind(newer_bt_stadia),
            Some((included_stadia, MatchKind::VersionBlind))
        );

        // Conflicting sibling layouts still match their exact versions, while an
        // unseen version returns None rather than picking an arbitrary sibling.
        let exact_v1 = Uuid::parse_str("03000000c82d00000161000000010000").unwrap();
        let unseen_v3 = Uuid::parse_str("03000000c82d00000161000000030000").unwrap();
        assert_eq!(
            db.get_with_kind(exact_v1),
            Some((conflict_v1, MatchKind::Exact))
        );
        assert_eq!(db.get_with_kind(unseen_v3), None);

        // Nil UUID (Xbox / WGI Gamepad) must never falsely match.
        assert_eq!(db.get_with_kind(Uuid::nil()), None);
    }

    #[test]
    fn emulated_controller_layouts_across_platforms() {
        let full_db = include_str!("../../SDL_GameControllerDB/gamecontrollerdb.txt");
        // Distinct EvCodes across every platform (on macOS, AXIS_LEFTZ/RIGHTZ/RT/LT
        // alias usage 0, so we pick 10 guaranteed-distinct EvCodes for a0..a9).
        let axes: [EvCode; 10] = [
            nec::AXIS_LSTICKX,
            nec::AXIS_LSTICKY,
            nec::AXIS_RSTICKX,
            nec::AXIS_RSTICKY,
            nec::AXIS_RT2,
            nec::AXIS_LT2,
            nec::AXIS_DPADX,
            nec::AXIS_DPADY,
            nec::BTN_DPAD_UP,
            nec::BTN_DPAD_DOWN,
        ];
        for i in 0..axes.len() {
            assert!(
                !BUTTONS.contains(&axes[i]),
                "test axis {i} must not collide with BUTTONS"
            );
            for j in (i + 1)..axes.len() {
                assert_ne!(axes[i], axes[j], "test axes {i} and {j} must be distinct");
            }
        }

        // --- Windows WGI ---
        let mut win_db = MappingDb::new();
        win_db.insert_for_platform(full_db, "Windows", false);
        win_db.insert_for_platform(WGI_INCLUDED_OVERRIDES, "Windows", true);

        // Google Stadia Controller on Windows WGI:
        // HID-ordered axes [a0=LX, a1=LY, a2=RX, a3=RY, a4=RT, a5=LT] and
        // HID-ordered buttons [b0=A, b1=B, b2=X, b3=Y, b4=LB, b5=RB, b6=Back, b7=Start, b8=Guide, b9=L3, b10=R3].
        let stadia_win_uuid = Uuid::parse_str("03000000d11800000094000000000000").unwrap();
        let stadia_win_line = win_db.get(stadia_win_uuid).expect("Windows Stadia entry");
        let stadia_win = Mapping::parse_sdl_mapping(stadia_win_line, &BUTTONS, &axes).unwrap();
        assert_eq!(
            stadia_win.map(&axes[0]),
            Some(AxisOrBtn::Axis(Axis::LeftStickX))
        );
        assert_eq!(
            stadia_win.map(&axes[1]),
            Some(AxisOrBtn::Axis(Axis::LeftStickY))
        );
        assert_eq!(
            stadia_win.map(&axes[2]),
            Some(AxisOrBtn::Axis(Axis::RightStickX))
        );
        assert_eq!(
            stadia_win.map(&axes[3]),
            Some(AxisOrBtn::Axis(Axis::RightStickY))
        );
        assert_eq!(
            stadia_win.map(&axes[4]),
            Some(AxisOrBtn::Btn(Button::RightTrigger2))
        );
        assert_eq!(
            stadia_win.map(&axes[5]),
            Some(AxisOrBtn::Btn(Button::LeftTrigger2))
        );
        assert_eq!(
            stadia_win.map(&BUTTONS[7]),
            Some(AxisOrBtn::Btn(Button::Start))
        );

        // DualShock 4 & DualSense on Windows WGI (regression check).
        for guid in [
            "030000004c050000cc09000000000000",
            "030000004c050000e60c000000000000",
        ] {
            let line = win_db.get(Uuid::parse_str(guid).unwrap()).expect(guid);
            let m = Mapping::parse_sdl_mapping(line, &BUTTONS, &axes).unwrap();
            assert_eq!(m.map(&axes[2]), Some(AxisOrBtn::Axis(Axis::RightStickX)));
            assert_eq!(m.map(&axes[3]), Some(AxisOrBtn::Btn(Button::LeftTrigger2)));
            assert_eq!(m.map(&axes[4]), Some(AxisOrBtn::Btn(Button::RightTrigger2)));
            assert_eq!(m.map(&axes[5]), Some(AxisOrBtn::Axis(Axis::RightStickY)));
            assert_eq!(m.map(&BUTTONS[9]), Some(AxisOrBtn::Btn(Button::Start)));
        }

        // Split-trigger raw DirectInput-style entry (Hori Fighting Commander Octa:
        // `lefttrigger:+a2,righttrigger:-a2`).
        let hori_win_line = win_db
            .get(Uuid::parse_str("030000000d0f00006401000000000000").unwrap())
            .expect("Windows Hori Fighting Commander Octa");
        let hori_win = Mapping::parse_sdl_mapping(hori_win_line, &BUTTONS, &axes).unwrap();
        let halves = hori_win.half_axis(&axes[2]).expect("split trigger axis");
        assert_eq!(
            halves.upper.map(|h| h.target),
            Some(AxisOrBtn::Btn(Button::LeftTrigger2))
        );
        assert_eq!(
            halves.lower.map(|h| h.target),
            Some(AxisOrBtn::Btn(Button::RightTrigger2))
        );
        assert_eq!(
            hori_win.map(&axes[0]),
            Some(AxisOrBtn::Axis(Axis::LeftStickX))
        );
        assert_eq!(
            hori_win.map(&axes[1]),
            Some(AxisOrBtn::Axis(Axis::LeftStickY))
        );
        assert_eq!(
            hori_win.map(&BUTTONS[7]),
            Some(AxisOrBtn::Btn(Button::Start))
        );

        // --- Linux evdev ---
        let mut linux_db = MappingDb::new();
        linux_db.insert_for_platform(full_db, "Linux", false);

        // Stadia USB + BT, including unseen firmware versions via version-blind fallback.
        for guid in [
            "03000000d11800000094000011010000",
            "03000000d11800000094000099020000",
            "05000000d11800000094000000010000",
            "05000000d11800000094000099020000",
        ] {
            let line = linux_db.get(Uuid::parse_str(guid).unwrap()).expect(guid);
            let m = Mapping::parse_sdl_mapping(line, &BUTTONS, &axes).unwrap();
            assert_eq!(m.map(&axes[2]), Some(AxisOrBtn::Axis(Axis::RightStickX)));
            assert_eq!(m.map(&axes[3]), Some(AxisOrBtn::Axis(Axis::RightStickY)));
            assert_eq!(m.map(&axes[4]), Some(AxisOrBtn::Btn(Button::RightTrigger2)));
            assert_eq!(m.map(&axes[5]), Some(AxisOrBtn::Btn(Button::LeftTrigger2)));
            assert_eq!(m.map(&BUTTONS[7]), Some(AxisOrBtn::Btn(Button::Start)));
        }

        // Steam Virtual Gamepad on Linux (exact and with Steam CRC16).
        for guid in [
            "03000000de280000ff11000001000000",
            "0300a067de280000ff11000001000000",
        ] {
            let line = linux_db.get(Uuid::parse_str(guid).unwrap()).expect(guid);
            let m = Mapping::parse_sdl_mapping(line, &BUTTONS, &axes).unwrap();
            assert_eq!(m.map(&axes[2]), Some(AxisOrBtn::Btn(Button::LeftTrigger2)));
            assert_eq!(m.map(&axes[3]), Some(AxisOrBtn::Axis(Axis::RightStickX)));
            assert_eq!(m.map(&axes[4]), Some(AxisOrBtn::Axis(Axis::RightStickY)));
            assert_eq!(m.map(&axes[5]), Some(AxisOrBtn::Btn(Button::RightTrigger2)));
            assert_eq!(m.map(&BUTTONS[7]), Some(AxisOrBtn::Btn(Button::Start)));
        }

        // Valve Steam Deck on Linux (exact v0110 and v0111 entries; unseen revisions
        // stay ambiguous because v0110 and v0111 differ in paddle/misc buttons, while
        // kjk's `pad::linux::valve_mappings` provides exact kernel-matched mappings).
        for guid in [
            "03000000de2800000512000010010000",
            "03000000de2800000512000011010000",
        ] {
            let line = linux_db.get(Uuid::parse_str(guid).unwrap()).expect(guid);
            let m = Mapping::parse_sdl_mapping(line, &BUTTONS, &axes).unwrap();
            assert_eq!(m.map(&axes[2]), Some(AxisOrBtn::Axis(Axis::RightStickX)));
            assert_eq!(m.map(&axes[3]), Some(AxisOrBtn::Axis(Axis::RightStickY)));
            assert_eq!(m.map(&axes[8]), Some(AxisOrBtn::Btn(Button::RightTrigger2)));
            assert_eq!(m.map(&axes[9]), Some(AxisOrBtn::Btn(Button::LeftTrigger2)));
            assert_eq!(m.map(&BUTTONS[12]), Some(AxisOrBtn::Btn(Button::Start)));
        }

        // --- macOS IOKit ---
        let mut mac_db = MappingDb::new();
        mac_db.insert_for_platform(full_db, "Mac OS X", false);
        for guid in [
            "03000000d11800000094000000010000",
            "03000000d11800000094000099020000",
        ] {
            let line = mac_db.get(Uuid::parse_str(guid).unwrap()).expect(guid);
            let m = Mapping::parse_sdl_mapping(line, &BUTTONS, &axes).unwrap();
            assert_eq!(m.map(&axes[2]), Some(AxisOrBtn::Axis(Axis::RightStickX)));
            assert_eq!(m.map(&axes[3]), Some(AxisOrBtn::Axis(Axis::RightStickY)));
            assert_eq!(m.map(&axes[4]), Some(AxisOrBtn::Btn(Button::RightTrigger2)));
            assert_eq!(m.map(&axes[5]), Some(AxisOrBtn::Btn(Button::LeftTrigger2)));
            assert_eq!(m.map(&BUTTONS[7]), Some(AxisOrBtn::Btn(Button::Start)));
        }
    }
}
