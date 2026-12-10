// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

use crate::{
    MappingError,
    ev::{
        Axis, AxisOrBtn, Button, Code, Event, EventType,
        state::{AxisData, ButtonData, GamepadState},
    },
    ff::{
        Error as FfError,
        server::{self, FfMessage, Message},
    },
    mapping::{AxisRange, HalfAxisMapping, Mapping, MappingData, MappingDb, MatchKind},
    utils,
};

use fnv::FnvHashMap;
use gilrs_core::{
    self, AxisInfo, Error as PlatformError, Event as RawEvent, EventType as RawEventType,
};

use uuid::Uuid;

use std::cmp::Ordering;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{
    collections::VecDeque,
    env, error,
    fmt::{self, Display},
    fs,
    sync::mpsc::{Receiver, Sender},
    time::{Duration, SystemTime},
};

pub use gilrs_core::PowerInfo;

#[cfg(feature = "serde-serialize")]
use serde::{Deserialize, Serialize};

const DEFAULT_DEADZONE: f32 = 0.1;

/// Device filter parsed from SDL's `SDL_GAMECONTROLLER_IGNORE_DEVICES`,
/// `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` and
/// `SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD` environment variables.
/// Steam sets them for a game it starts with Steam Input turned on. The two
/// lists name the physical controllers that Steam reads itself. The third
/// variable tells the game to keep Steam's virtual gamepad even when a list
/// names it.
#[derive(Debug, Clone, Default)]
pub(crate) struct IgnoredDevices {
    ignore: Vec<(u16, u16)>,
    except: Option<Vec<(u16, u16)>>,
    allow_steam_virtual_gamepad: bool,
}

impl IgnoredDevices {
    fn from_env() -> Self {
        let ignore = env::var("SDL_GAMECONTROLLER_IGNORE_DEVICES").ok();
        let except = env::var("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT").ok();
        let allow = env::var("SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD").ok();
        if ignore.is_some() || except.is_some() || allow.is_some() {
            info!(
                "SDL_GAMECONTROLLER_IGNORE_DEVICES={:?}, \
                 SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT={:?}, \
                 SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD={:?}",
                ignore, except, allow
            );
        }
        Self::from_env_strings(ignore.as_deref(), except.as_deref(), allow.as_deref())
    }

    pub(crate) fn from_env_strings(
        ignore: Option<&str>,
        except: Option<&str>,
        allow_steam_virtual_gamepad: Option<&str>,
    ) -> Self {
        let ignore_list = ignore.map(Self::parse_list).unwrap_or_default();
        // Match SDL: if `EXCEPT` parses to no valid pairs (empty, malformed, or
        // unreadable `@file`), do not lock out all controllers.
        let except_list = except.and_then(|raw| {
            let parsed = Self::parse_list(raw);
            if parsed.is_empty() {
                None
            } else {
                Some(parsed)
            }
        });
        Self {
            ignore: ignore_list,
            except: except_list,
            allow_steam_virtual_gamepad: Self::parse_bool(allow_steam_virtual_gamepad),
        }
    }

    /// Reads a boolean the way SDL's `SDL_GetStringBoolean` does. A missing or
    /// empty value is false. A value that starts with `0`, or that is `false`
    /// in any letter case, is false. Every other value is true.
    fn parse_bool(raw: Option<&str>) -> bool {
        raw.is_some_and(|v| {
            !(v.is_empty() || v.starts_with('0') || v.eq_ignore_ascii_case("false"))
        })
    }

    fn parse_list(raw: &str) -> Vec<(u16, u16)> {
        let mut out = Vec::new();
        for token in raw.split(',') {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            if let Some(path) = token.strip_prefix('@') {
                if let Ok(contents) = fs::read_to_string(path.trim()) {
                    for line in contents.lines() {
                        out.extend(Self::parse_list(line));
                    }
                }
                continue;
            }
            if let Some((vid_str, pid_str)) = token.split_once('/') {
                if let (Some(vid), Some(pid)) = (Self::parse_u16(vid_str), Self::parse_u16(pid_str))
                {
                    out.push((vid, pid));
                }
            }
        }
        out
    }

    fn parse_u16(s: &str) -> Option<u16> {
        let s = s.trim();
        if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            u16::from_str_radix(hex, 16).ok()
        } else {
            s.parse::<u16>().ok()
        }
    }

    /// Whether gilrs hides this gamepad, by the rules of SDL's
    /// `SDL_ShouldIgnoreGamepad`.
    pub(crate) fn should_ignore(&self, gamepad: &gilrs_core::Gamepad) -> bool {
        // An SDL-style GUID stores the device's version in bytes 12 and 13,
        // little endian.
        let uuid = gamepad.uuid();
        let version = u16::from_le_bytes([uuid[12], uuid[13]]);
        self.should_ignore_ids(
            gamepad.vendor_id(),
            gamepad.product_id(),
            version,
            cfg!(target_os = "macos"),
        )
    }

    fn should_ignore_ids(
        &self,
        vendor: Option<u16>,
        product: Option<u16>,
        version: u16,
        macos: bool,
    ) -> bool {
        if self.ignore.is_empty() && self.except.is_none() {
            return false;
        }
        let (Some(vid), Some(pid)) = (vendor, product) else {
            return false;
        };
        // Steam's lists can name its own virtual gamepad, or leave it out of
        // `EXCEPT`. SDL keeps the virtual gamepad anyway when Steam also sets
        // `SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD`. On a Steam Deck in
        // Game Mode the virtual gamepad is the only controller a game can see.
        if self.allow_steam_virtual_gamepad && is_steam_virtual_gamepad(vid, pid, version, macos) {
            return false;
        }
        // A device whose ids are both 0 did not report real ids. `EXCEPT`
        // never hides it, and `IGNORE` hides it only when it names
        // `0x0000/0x0000`.
        if vid == 0 && pid == 0 {
            return self.ignore.contains(&(0, 0));
        }
        // Match SDL: when `EXCEPT` is active, it takes precedence and `IGNORE`
        // is not consulted. SDL compares ids exactly, so an id of `0x0000` in
        // a list matches only a device whose id is 0.
        if let Some(ref except) = self.except {
            return !except.contains(&(vid, pid));
        }
        self.ignore.contains(&(vid, pid))
    }
}

/// Whether a device is Steam's virtual gamepad, by SDL's
/// `SDL_IsJoystickSteamVirtualGamepad`. On macOS the virtual gamepad has the
/// ids of a wired Xbox 360 controller (`045e:028e`) and version 0. On other
/// systems it has Valve's vendor id and product id `0x11ff` (`28de:11ff`).
fn is_steam_virtual_gamepad(vid: u16, pid: u16, version: u16, macos: bool) -> bool {
    if macos {
        (vid, pid, version) == (0x045e, 0x028e, 0)
    } else {
        (vid, pid) == (0x28de, 0x11ff)
    }
}

/// Main object responsible of managing gamepads.
///
/// In order to get gamepad handle, use `gamepad()`, or `connected_gamepad()`. The main difference
/// between these two is that `gamepad()` will also return handle to gamepad that is currently
/// disconnected. However, both functions will return `None` if gamepad with given id has never
/// existed.
///
/// # Event loop
///
/// All interesting actions like button was pressed or new controller was connected are represented
/// by struct [`Event`](struct.Event.html). Use `next_event()` function to retrieve event from
/// queue.
///
/// ```
/// use gilrs::{Gilrs, Event, EventType, Button};
///
/// let mut gilrs = Gilrs::new().unwrap();
///
/// // Event loop
/// loop {
///     while let Some(event) = gilrs.next_event() {
///         match event {
///             Event { id, event: EventType::ButtonPressed(Button::South, _), .. } => {
///                 println!("Player {}: jump!", id)
///             }
///             Event { id, event: EventType::Disconnected, .. } => {
///                 println!("We lost player {}", id)
///             }
///             _ => (),
///         };
///     }
///     # break;
/// }
/// ```
///
/// # Cached gamepad state
///
/// `Gilrs` also menage cached gamepad state. Updating state is done automatically, unless it's
///  disabled by `GilrsBuilder::set_update_state(false)`. However, if you are using custom filters,
/// you still have to update state manually – to do this call `update()` method.
///
/// To access state you can use `Gamepad::state()` function. Gamepad also implement some state
/// related functions directly, see [`Gamepad`](struct.Gamepad.html) for more.
///
/// ## Counter
///
/// `Gilrs` has additional functionality, referred here as *counter*. The idea behind it is simple,
/// each time you end iteration of update loop, you call `Gilrs::inc()` which will increase
/// internal counter by one. When state of one if elements changes, value of counter is saved. When
/// checking state of one of elements you can tell exactly when this event happened. Timestamps are
/// not good solution here because they can tell you when *system* observed event, not when you
/// processed it. On the other hand, they are good when you want to implement key repeat or software
/// debouncing.
///
/// ```
/// use gilrs::{Gilrs, Button};
///
/// let mut gilrs = Gilrs::new().unwrap();
/// let mut player_one = None;
///
/// loop {
///     while let Some(ev) = gilrs.next_event() {
///         if player_one.is_none() {
///             player_one = Some(ev.id);
///         }
///
///         // Do other things with event
///     }
///
///     if let Some(id) = player_one {
///         let gamepad = gilrs.gamepad(id);
///
///         if gamepad.is_pressed(Button::DPadLeft) {
///             // go left
///         }
///
///         match gamepad.button_data(Button::South) {
///             Some(d) if d.is_pressed() && d.counter() == gilrs.counter() => {
///                 // jump only if button was observed to be pressed in this iteration
///             }
///             _ => ()
///         }
///     }
///
///     // Increase counter
///     gilrs.inc();
/// #   break;
/// }
///
#[derive(Debug)]
pub struct Gilrs {
    inner: gilrs_core::Gilrs,
    next_id: usize,
    tx: Sender<Message>,
    rx: Receiver<FfMessage>,
    counter: u64,
    mappings: MappingDb,
    ignored_devices: IgnoredDevices,
    default_filters: bool,
    events: VecDeque<Event>,
    axis_to_btn_pressed: f32,
    axis_to_btn_released: f32,
    pub(crate) update_state: bool,
    pub(crate) gamepads_data: Vec<GamepadData>,
}

impl Gilrs {
    /// Creates new `Gilrs` with default settings. See [`GilrsBuilder`](struct.GilrsBuilder.html)
    /// for more details.
    #[allow(clippy::result_large_err)]
    pub fn new() -> Result<Self, Error> {
        GilrsBuilder::new().build()
    }

    /// Returns next pending event. If there is no pending event, `None` is
    /// returned. This function will not block current thread and should be safe
    /// to call in async context. Doesn't block the thread it is run in
    pub fn next_event(&mut self) -> Option<Event> {
        self.next_event_inner(false, None)
    }

    /// Same as [Gilrs::next_event], but blocks the thread it is run in. Useful
    /// for apps that aren't run inside a loop and just react to the user's input,
    /// like GUI apps.
    ///
    /// ## Platform support
    ///
    /// This function is not supported on web and will always panic.
    pub fn next_event_blocking(&mut self, timeout: Option<Duration>) -> Option<Event> {
        self.next_event_inner(true, timeout)
    }

    fn next_event_inner(
        &mut self,
        is_blocking: bool,
        blocking_timeout: Option<Duration>,
    ) -> Option<Event> {
        use crate::ev::filter::{Filter, Jitter, axis_dpad_to_button, deadzone};

        let ev = if self.default_filters {
            let jitter_filter = Jitter::new();
            loop {
                let ev = self
                    .next_event_priv(is_blocking, blocking_timeout)
                    .filter_ev(&axis_dpad_to_button, self)
                    .filter_ev(&jitter_filter, self)
                    .filter_ev(&deadzone, self);

                // Skip all dropped events, there is no reason to return them
                match ev {
                    Some(ev) if ev.is_dropped() => (),
                    _ => break ev,
                }
            }
        } else {
            self.next_event_priv(is_blocking, blocking_timeout)
        };

        if self.update_state {
            if let Some(ref ev) = ev {
                self.update(ev);
            }
        }

        ev
    }

    /// Returns next pending event.
    fn next_event_priv(
        &mut self,
        is_blocking: bool,
        blocking_timeout: Option<Duration>,
    ) -> Option<Event> {
        #[cfg(not(target_arch = "wasm32"))]
        let deadline = if is_blocking {
            blocking_timeout.map(|t| Instant::now() + t)
        } else {
            None
        };

        loop {
            if let Ok(msg) = self.rx.try_recv() {
                return match msg {
                    FfMessage::EffectCompleted { event } => Some(event),
                };
            }
            if let Some(ev) = self.events.pop_front() {
                return Some(ev);
            }

            let event = if is_blocking {
                #[cfg(not(target_arch = "wasm32"))]
                let remaining = match deadline {
                    Some(d) => Some(d.checked_duration_since(Instant::now())?),
                    None => None,
                };
                #[cfg(target_arch = "wasm32")]
                let remaining = blocking_timeout;
                self.inner.next_event_blocking(remaining)
            } else {
                self.inner.next_event()
            };

            let RawEvent {
                id,
                event: event_type,
                time,
                ..
            } = event?;

            trace!("Original event: {:?}", event);
            let id = GamepadId(id);

            if !matches!(event_type, RawEventType::Connected)
                && self.gamepads_data.get(id.0).is_some_and(|d| d.ignored)
            {
                continue;
            }

            let event = match event_type {
                RawEventType::ButtonPressed(nec) => {
                    let nec = Code(nec);
                    match self.gamepad(id).axis_or_btn_name(nec) {
                        Some(AxisOrBtn::Btn(b)) => {
                            self.events.push_back(Event {
                                id,
                                time,
                                event: EventType::ButtonChanged(b, 1.0, nec),
                            });

                            EventType::ButtonPressed(b, nec)
                        }
                        Some(AxisOrBtn::Axis(a)) => EventType::AxisChanged(a, 1.0, nec),
                        None => {
                            self.events.push_back(Event {
                                id,
                                time,
                                event: EventType::ButtonChanged(Button::Unknown, 1.0, nec),
                            });

                            EventType::ButtonPressed(Button::Unknown, nec)
                        }
                    }
                }
                RawEventType::ButtonReleased(nec) => {
                    let nec = Code(nec);
                    match self.gamepad(id).axis_or_btn_name(nec) {
                        Some(AxisOrBtn::Btn(b)) => {
                            self.events.push_back(Event {
                                id,
                                time,
                                event: EventType::ButtonChanged(b, 0.0, nec),
                            });

                            EventType::ButtonReleased(b, nec)
                        }
                        Some(AxisOrBtn::Axis(a)) => EventType::AxisChanged(a, 0.0, nec),
                        None => {
                            self.events.push_back(Event {
                                id,
                                time,
                                event: EventType::ButtonChanged(Button::Unknown, 0.0, nec),
                            });

                            EventType::ButtonReleased(Button::Unknown, nec)
                        }
                    }
                }
                RawEventType::AxisValueChanged(val, raw_nec) => {
                    // Let's trust at least our backend code
                    let axis_info = *self.gamepad(id).inner.axis_info(raw_nec).unwrap();
                    let nec = Code(raw_nec);

                    if let Some(halves) = self.gamepads_data[id.0].mapping.half_axis(&raw_nec) {
                        process_half_axis(
                            id,
                            time,
                            nec,
                            val,
                            &axis_info,
                            halves,
                            &mut self.gamepads_data[id.0].half_axis_pressed,
                            self.axis_to_btn_pressed,
                            self.axis_to_btn_released,
                            &mut self.events,
                        );
                        continue;
                    }

                    match self.gamepad(id).axis_or_btn_name(nec) {
                        Some(AxisOrBtn::Btn(b)) => {
                            let val = mapped_btn_value(
                                &axis_info,
                                val,
                                self.gamepad(id).is_axis_inverted(nec),
                            );

                            if val >= self.axis_to_btn_pressed
                                && !self.gamepad(id).state().is_pressed(nec)
                            {
                                self.events.push_back(Event {
                                    id,
                                    time,
                                    event: EventType::ButtonChanged(b, val, nec),
                                });

                                EventType::ButtonPressed(b, nec)
                            } else if val <= self.axis_to_btn_released
                                && self.gamepad(id).state().is_pressed(nec)
                            {
                                self.events.push_back(Event {
                                    id,
                                    time,
                                    event: EventType::ButtonChanged(b, val, nec),
                                });

                                EventType::ButtonReleased(b, nec)
                            } else {
                                EventType::ButtonChanged(b, val, nec)
                            }
                        }
                        Some(AxisOrBtn::Axis(a)) => {
                            let val = mapped_axis_value(
                                &axis_info,
                                val,
                                a,
                                self.gamepad(id).is_axis_inverted(nec),
                            );
                            EventType::AxisChanged(a, val, nec)
                        }
                        None => EventType::AxisChanged(
                            Axis::Unknown,
                            axis_value(&axis_info, val, Axis::Unknown),
                            nec,
                        ),
                    }
                }
                RawEventType::Connected => {
                    let inner_gp = self.inner.gamepad(id.0).unwrap();
                    let ignored = self.ignored_devices.should_ignore(inner_gp);
                    let data =
                        GamepadData::new(id, self.tx.clone(), inner_gp, &self.mappings, ignored);
                    match id.0.cmp(&self.gamepads_data.len()) {
                        Ordering::Equal => {
                            self.gamepads_data.push(data);
                        }
                        Ordering::Less => {
                            self.gamepads_data[id.0] = data;
                        }
                        Ordering::Greater => {
                            error!(
                                "Platform implementation error: got Connected event with \
                                 id {}, when expected id {}",
                                id.0,
                                self.gamepads_data.len()
                            );
                        }
                    }

                    if ignored {
                        continue;
                    }

                    EventType::Connected
                }
                RawEventType::Disconnected => {
                    let _ = self.tx.send(Message::Close { id: id.0 });

                    EventType::Disconnected
                }
                _ => {
                    unimplemented!()
                }
            };

            return Some(Event { id, event, time });
        }
    }

    /// Updates internal state according to `event`.
    ///
    /// Please note, that it's not necessary to call this function unless you modify events by using
    /// additional filters and disabled automatic updates when creating `Gilrs`.
    pub fn update(&mut self, event: &Event) {
        use crate::EventType::*;

        let counter = self.counter;

        let data = match self.gamepads_data.get_mut(event.id.0) {
            Some(d) => d,
            None => return,
        };

        match event.event {
            ButtonPressed(_, nec) => {
                data.state.set_btn_pressed(nec, true, counter, event.time);
            }
            ButtonReleased(_, nec) => {
                data.state.set_btn_pressed(nec, false, counter, event.time);
            }
            ButtonRepeated(_, nec) => {
                data.state.set_btn_repeating(nec, counter, event.time);
            }
            ButtonChanged(_, value, nec) => {
                data.state.set_btn_value(nec, value, counter, event.time);
            }
            AxisChanged(_, value, nec) => {
                data.state
                    .update_axis(nec, AxisData::new(value, counter, event.time));
            }
            Disconnected | Connected | Dropped | ForceFeedbackEffectCompleted => (),
        }
    }

    /// Increases internal counter by one. Counter data is stored with state and can be used to
    /// determine when last event happened. You probably want to use this function in your update
    /// loop after processing events.
    pub fn inc(&mut self) {
        // Counter is 62bit. See `ButtonData`.
        if self.counter == 0x3FFF_FFFF_FFFF_FFFF {
            self.counter = 0;
        } else {
            self.counter += 1;
        }
    }

    /// Returns counter. Counter data is stored with state and can be used to determine when last
    /// event happened.
    pub fn counter(&self) -> u64 {
        self.counter
    }

    /// Sets counter to 0.
    pub fn reset_counter(&mut self) {
        self.counter = 0;
    }

    fn finish_gamepads_creation(&mut self) {
        let tx = self.tx.clone();
        for id in 0..self.inner.last_gamepad_hint() {
            let gamepad = self.inner.gamepad(id).unwrap();
            let ignored = self.ignored_devices.should_ignore(gamepad);
            self.gamepads_data.push(GamepadData::new(
                GamepadId(id),
                tx.clone(),
                gamepad,
                &self.mappings,
                ignored,
            ))
        }
    }

    /// Returns handle to gamepad with given ID. Unlike `connected_gamepad()`, this function will
    /// also return handle to gamepad that is currently disconnected.
    ///
    /// ```
    /// # let mut gilrs = gilrs::Gilrs::new().unwrap();
    /// use gilrs::{Button, EventType};
    ///
    /// loop {
    ///     while let Some(ev) = gilrs.next_event() {
    ///         // unwrap() should never panic because we use id from event
    ///         let is_up_pressed = gilrs.gamepad(ev.id).is_pressed(Button::DPadUp);
    ///
    ///         match ev.event {
    ///             EventType::ButtonPressed(Button::South, _) if is_up_pressed => {
    ///                 // do something…
    ///             }
    ///             _ => (),
    ///         }
    ///     }
    ///     # break;
    /// }
    /// ```
    pub fn gamepad(&self, id: GamepadId) -> Gamepad<'_> {
        Gamepad {
            inner: self.inner.gamepad(id.0).unwrap(),
            data: &self.gamepads_data[id.0],
        }
    }

    /// Returns a reference to connected gamepad or `None`.
    pub fn connected_gamepad(&self, id: GamepadId) -> Option<Gamepad<'_>> {
        // Make sure that it will not panic even with invalid GamepadId, so ConnectedGamepadIterator
        // will always work.
        if let Some(data) = self.gamepads_data.get(id.0) {
            if data.ignored {
                return None;
            }
            let inner = self.inner.gamepad(id.0)?;

            if inner.is_connected() {
                Some(Gamepad { inner, data })
            } else {
                None
            }
        } else {
            None
        }
    }

    /// Returns iterator over all connected gamepads and their ids.
    ///
    /// ```
    /// # let gilrs = gilrs::Gilrs::new().unwrap();
    /// for (id, gamepad) in gilrs.gamepads() {
    ///     assert!(gamepad.is_connected());
    ///     println!("Gamepad with id {} and name {} is connected",
    ///              id, gamepad.name());
    /// }
    /// ```
    pub fn gamepads(&self) -> ConnectedGamepadsIterator<'_> {
        ConnectedGamepadsIterator(self, 0)
    }

    /// Adds `ev` at the end of internal event queue. It can later be retrieved with `next_event()`.
    pub fn insert_event(&mut self, ev: Event) {
        self.events.push_back(ev);
    }

    pub(crate) fn ff_sender(&self) -> &Sender<Message> {
        &self.tx
    }

    /// Sets gamepad's mapping and returns SDL2 representation of them. Returned mappings may not be
    /// compatible with SDL2 - if it is important, use
    /// [`set_mapping_strict()`](#method.set_mapping_strict).
    ///
    /// The `name` argument can be a string slice with custom gamepad name or `None`. If `None`,
    /// gamepad name reported by driver will be used.
    ///
    /// # Errors
    ///
    /// This function return error if `name` contains comma, `mapping` have axis and button entry
    /// for same element (for example `Axis::LetfTrigger` and `Button::LeftTrigger`) or gamepad does
    /// not have any element with `EvCode` used in mapping. `Button::Unknown` and
    /// `Axis::Unknown` are not allowd as keys to `mapping` – in this case,
    /// `MappingError::UnknownElement` is returned.
    ///
    /// Error is also returned if this function is not implemented or gamepad is not connected.
    ///
    /// # Example
    ///
    /// ```
    /// use gilrs::{Mapping, Button};
    ///
    /// # let mut gilrs = gilrs::Gilrs::new().unwrap();
    /// let mut data = Mapping::new();
    /// // …
    ///
    /// // or `match gilrs.set_mapping(0, &data, None) {`
    /// match gilrs.set_mapping(0, &data, "Custom name") {
    ///     Ok(sdl) => println!("SDL2 mapping: {}", sdl),
    ///     Err(e) => println!("Failed to set mapping: {}", e),
    /// };
    /// ```
    ///
    /// See also `examples/mapping.rs`.
    pub fn set_mapping<'b, O: Into<Option<&'b str>>>(
        &mut self,
        gamepad_id: usize,
        mapping: &MappingData,
        name: O,
    ) -> Result<String, MappingError> {
        if let Some(gamepad) = self.inner.gamepad(gamepad_id) {
            if !gamepad.is_connected() {
                return Err(MappingError::NotConnected);
            }

            let name = match name.into() {
                Some(s) => s,
                None => gamepad.name(),
            };

            let (mapping, s) = Mapping::from_data(
                mapping,
                gamepad.buttons(),
                gamepad.axes(),
                name,
                Uuid::from_bytes(gamepad.uuid()),
            )?;

            // We checked if gamepad is connected, so it should never panic
            let data = &mut self.gamepads_data[gamepad_id];
            data.mapping = mapping;

            Ok(s)
        } else {
            Err(MappingError::NotConnected)
        }
    }

    /// Similar to [`set_mapping()`](#method.set_mapping) but returned string should be compatible
    /// with SDL2.
    ///
    /// # Errors
    ///
    /// Returns `MappingError::NotSdl2Compatible` if `mapping` have an entry for `Button::{C, Z}`
    /// or `Axis::{LeftZ, RightZ}`.
    pub fn set_mapping_strict<'b, O: Into<Option<&'b str>>>(
        &mut self,
        gamepad_id: usize,
        mapping: &MappingData,
        name: O,
    ) -> Result<String, MappingError> {
        if mapping.button(Button::C).is_some()
            || mapping.button(Button::Z).is_some()
            || mapping.axis(Axis::LeftZ).is_some()
            || mapping.axis(Axis::RightZ).is_some()
        {
            Err(MappingError::NotSdl2Compatible)
        } else {
            self.set_mapping(gamepad_id, mapping, name)
        }
    }

    pub(crate) fn next_ff_id(&mut self) -> usize {
        // TODO: reuse free ids
        let id = self.next_id;
        self.next_id = match self.next_id.checked_add(1) {
            Some(x) => x,
            None => panic!("Failed to assign ID to new effect"),
        };
        id
    }
}

/// Allow to create `Gilrs ` with customized behaviour.
pub struct GilrsBuilder {
    mappings: MappingDb,
    default_filters: bool,
    axis_to_btn_pressed: f32,
    axis_to_btn_released: f32,
    update_state: bool,
    env_mappings: bool,
    included_mappings: bool,
    force_feedback: bool,
}

impl GilrsBuilder {
    /// Create builder with default settings. Use `build()` to create `Gilrs`.
    pub fn new() -> Self {
        GilrsBuilder {
            mappings: MappingDb::new(),
            default_filters: true,
            axis_to_btn_pressed: 0.75,
            axis_to_btn_released: 0.65,
            update_state: true,
            env_mappings: true,
            included_mappings: true,
            force_feedback: true,
        }
    }

    /// If `true`, use [`axis_dpad_to_button`](ev/filter/fn.axis_dpad_to_button.html),
    /// [`Jitter`](ev/filter/struct.Jitter.html) and [`deadzone`](ev/filter/fn.deadzone.html)
    /// filters with default parameters. Defaults to `true`.
    pub fn with_default_filters(mut self, default_filters: bool) -> Self {
        self.default_filters = default_filters;

        self
    }

    /// If `true`, enables force feedback support. Defaults to `true`.
    pub fn with_force_feedback(mut self, enable_ff: bool) -> Self {
        self.force_feedback = enable_ff;

        self
    }

    /// Adds SDL mappings.
    pub fn add_mappings(mut self, mappings: &str) -> Self {
        self.mappings.insert(mappings);

        self
    }

    /// If true, will add SDL mappings from `SDL_GAMECONTROLLERCONFIG` environment variable.
    /// Defaults to true.
    pub fn add_env_mappings(mut self, env_mappings: bool) -> Self {
        self.env_mappings = env_mappings;

        self
    }

    /// If true, will add SDL mappings included from
    /// https://github.com/gabomdq/SDL_GameControllerDB. Defaults to true.
    pub fn add_included_mappings(mut self, included_mappings: bool) -> Self {
        self.included_mappings = included_mappings;

        self
    }

    /// Sets values on which `ButtonPressed` and `ButtonReleased` events will be emitted. `build()`
    /// will return error if `pressed ≤ released` or if one of values is outside [0.0, 1.0].
    ///
    /// Defaults to 0.75 for `pressed` and 0.65 for `released`.
    pub fn set_axis_to_btn(mut self, pressed: f32, released: f32) -> Self {
        self.axis_to_btn_pressed = pressed;
        self.axis_to_btn_released = released;

        self
    }

    /// Disable or enable automatic state updates. You should use this if you use custom filters;
    /// in this case you have to update state manually anyway.
    pub fn set_update_state(mut self, enabled: bool) -> Self {
        self.update_state = enabled;

        self
    }

    /// Creates `Gilrs`.
    #[allow(clippy::result_large_err)]
    pub fn build(mut self) -> Result<Gilrs, Error> {
        if self.included_mappings {
            self.mappings.add_included_mappings();
        }

        if self.env_mappings {
            self.mappings.add_env_mappings();
        }

        debug!("Loaded {} mappings.", self.mappings.len());

        if self.axis_to_btn_pressed <= self.axis_to_btn_released
            || self.axis_to_btn_pressed < 0.0
            || self.axis_to_btn_pressed > 1.0
            || self.axis_to_btn_released < 0.0
            || self.axis_to_btn_released > 1.0
        {
            return Err(Error::InvalidAxisToBtn);
        }

        let mut is_dummy = false;
        let inner = match gilrs_core::Gilrs::new() {
            Ok(g) => g,
            Err(PlatformError::NotImplemented(g)) => {
                is_dummy = true;

                g
            }
            Err(PlatformError::Other(e)) => return Err(Error::Other(e)),
            Err(_) => unimplemented!(),
        };

        let (tx, rx) = server::init(self.force_feedback);

        let ignored_devices = if self.env_mappings {
            IgnoredDevices::from_env()
        } else {
            IgnoredDevices::default()
        };

        let mut gilrs = Gilrs {
            inner,
            next_id: 0,
            tx,
            rx,
            counter: 0,
            mappings: self.mappings,
            ignored_devices,
            default_filters: self.default_filters,
            events: VecDeque::new(),
            axis_to_btn_pressed: self.axis_to_btn_pressed,
            axis_to_btn_released: self.axis_to_btn_released,
            update_state: self.update_state,
            gamepads_data: Vec::new(),
        };
        gilrs.finish_gamepads_creation();

        if is_dummy {
            Err(Error::NotImplemented(gilrs))
        } else {
            Ok(gilrs)
        }
    }
}

impl Default for GilrsBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Iterator over all connected gamepads.
pub struct ConnectedGamepadsIterator<'a>(&'a Gilrs, usize);

impl<'a> Iterator for ConnectedGamepadsIterator<'a> {
    type Item = (GamepadId, Gamepad<'a>);

    fn next(&mut self) -> Option<(GamepadId, Gamepad<'a>)> {
        loop {
            if self.1 == self.0.inner.last_gamepad_hint() {
                return None;
            }

            if let Some(gp) = self.0.connected_gamepad(GamepadId(self.1)) {
                let idx = self.1;
                self.1 += 1;
                return Some((GamepadId(idx), gp));
            }

            self.1 += 1;
        }
    }
}

/// Represents handle to game controller.
///
/// Using this struct you can access cached gamepad state, information about gamepad such as name
/// or UUID and manage force feedback effects.
#[derive(Debug, Copy, Clone)]
pub struct Gamepad<'a> {
    data: &'a GamepadData,
    inner: &'a gilrs_core::Gamepad,
}

impl Gamepad<'_> {
    /// Returns the mapping name if it exists otherwise returns the os provided name.
    pub fn name(&self) -> &str {
        if let Some(map_name) = self.map_name() {
            map_name
        } else {
            self.os_name()
        }
    }

    /// if `mapping_source()` is `SdlMappings` returns the name of the mapping used by the gamepad.
    /// Otherwise returns `None`.
    pub fn map_name(&self) -> Option<&str> {
        self.data.map_name()
    }

    /// Returns the name of the gamepad supplied by the OS.
    pub fn os_name(&self) -> &str {
        self.inner.name()
    }

    /// Returns gamepad's UUID.
    ///
    /// It is recommended to process with the [UUID crate](https://crates.io/crates/uuid).
    /// Use `Uuid::from_bytes` method to create a `Uuid` from the returned bytes.
    pub fn uuid(&self) -> [u8; 16] {
        self.inner.uuid()
    }

    /// Returns the vendor ID, as assigned by the USB-IF, when available.
    pub fn vendor_id(&self) -> Option<u16> {
        self.inner.vendor_id()
    }

    /// Returns the product ID, as assigned by the vendor, when available.
    pub fn product_id(&self) -> Option<u16> {
        self.inner.product_id()
    }

    /// Returns cached gamepad state.
    pub fn state(&self) -> &GamepadState {
        &self.data.state
    }

    /// Returns true if gamepad is connected.
    pub fn is_connected(&self) -> bool {
        !self.data.ignored && self.inner.is_connected()
    }

    /// Examines cached gamepad state to check if given button is pressed. Panics if `btn` is
    /// `Unknown`.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version have to check which `Code` is mapped to element of
    /// gamepad.
    pub fn is_pressed(&self, btn: Button) -> bool {
        self.data.is_pressed(btn)
    }

    /// Examines cached gamepad state to check axis's value. Panics if `axis` is `Unknown`.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version have to check which `Code` is mapped to element of
    /// gamepad.
    pub fn value(&self, axis: Axis) -> f32 {
        self.data.value(axis)
    }

    /// Returns button state and when it changed.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version have to check which `Code` is mapped to element of
    /// gamepad.
    pub fn button_data(&self, btn: Button) -> Option<&ButtonData> {
        self.data.button_data(btn)
    }

    /// Returns axis state and when it changed.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version have to check which `Code` is mapped to element of
    /// gamepad.
    pub fn axis_data(&self, axis: Axis) -> Option<&AxisData> {
        self.data.axis_data(axis)
    }

    /// Returns device's power supply state. See [`PowerInfo`](enum.PowerInfo.html) for details.
    pub fn power_info(&self) -> PowerInfo {
        self.inner.power_info()
    }

    /// Returns source of gamepad mapping. Can be used to filter gamepads which do not provide
    /// unified controller layout.
    ///
    /// ```
    /// use gilrs::MappingSource;
    /// # let mut gilrs = gilrs::Gilrs::new().unwrap();
    ///
    /// for (_, gamepad) in gilrs.gamepads().filter(
    ///     |gp| gp.1.mapping_source() != MappingSource::None)
    /// {
    ///     println!("{} is ready to use!", gamepad.name());
    /// }
    /// ```
    pub fn mapping_source(&self) -> MappingSource {
        if self.data.mapping.is_default() {
            // TODO: check if it's Driver or None
            MappingSource::Driver
        } else {
            MappingSource::SdlMappings
        }
    }

    /// Returns true if force feedback is supported by device.
    pub fn is_ff_supported(&self) -> bool {
        self.inner.is_ff_supported()
    }

    /// Change gamepad position used by force feedback effects.
    pub fn set_listener_position<Vec3: Into<[f32; 3]>>(
        &self,
        position: Vec3,
    ) -> Result<(), FfError> {
        if !self.is_connected() {
            Err(FfError::Disconnected(self.id()))
        } else if !self.is_ff_supported() {
            Err(FfError::FfNotSupported(self.id()))
        } else {
            self.data.tx.send(Message::SetListenerPosition {
                id: self.data.id.0,
                position: position.into(),
            })?;
            Ok(())
        }
    }

    /// Returns `AxisOrBtn` mapped to `Code`.
    pub fn axis_or_btn_name(&self, ec: Code) -> Option<AxisOrBtn> {
        self.data.axis_or_btn_name(ec)
    }

    pub(crate) fn is_axis_inverted(&self, ec: Code) -> bool {
        self.data.is_axis_inverted(ec)
    }

    /// Returns `Code` associated with `btn`.
    pub fn button_code(&self, btn: Button) -> Option<Code> {
        self.data.button_code(btn)
    }

    /// Returns `Code` associated with `axis`.
    pub fn axis_code(&self, axis: Axis) -> Option<Code> {
        self.data.axis_code(axis)
    }

    /// Returns area in which axis events should be ignored.
    pub fn deadzone(&self, axis: Code) -> Option<f32> {
        self.inner.axis_info(axis.0).map(|i| {
            let range = i.max as f32 - i.min as f32;

            if range == 0.0 {
                0.0
            } else {
                i.deadzone
                    .map(|d| d as f32 / range * 2.0)
                    .unwrap_or(DEFAULT_DEADZONE)
            }
        })
    }

    /// Returns ID of gamepad.
    pub fn id(&self) -> GamepadId {
        self.data.id
    }

    pub(crate) fn mapping(&self) -> &Mapping {
        &self.data.mapping
    }
}

#[cfg(target_os = "linux")]
pub use gilrs_core::LinuxGamepadExt;
#[cfg(target_os = "linux")]
use std::path::Path;

#[cfg(target_os = "linux")]
impl LinuxGamepadExt for Gamepad<'_> {
    /// Returns the device node of gamepad.
    fn devpath(&self) -> &Path {
        self.inner.devpath()
    }
}

#[derive(Debug)]
pub(crate) struct GamepadData {
    state: GamepadState,
    mapping: Mapping,
    tx: Sender<Message>,
    id: GamepadId,
    ignored: bool,
    half_axis_pressed: FnvHashMap<(gilrs_core::EvCode, bool), bool>,
    // Flags used by the deadzone filter.
    pub(crate) have_sent_nonzero_for_axis: [bool; 6],
}

impl GamepadData {
    fn new(
        id: GamepadId,
        tx: Sender<Message>,
        gamepad: &gilrs_core::Gamepad,
        db: &MappingDb,
        ignored: bool,
    ) -> Self {
        let uuid = Uuid::from_bytes(gamepad.uuid());
        let vid = gamepad.vendor_id().unwrap_or(0);
        let pid = gamepad.product_id().unwrap_or(0);
        if ignored {
            info!(
                "Ignoring gamepad '{}' ({:04x}:{:04x}, uuid {}) due to \
                 SDL_GAMECONTROLLER_IGNORE_DEVICES",
                gamepad.name(),
                vid,
                pid,
                uuid
            );
            return GamepadData {
                state: GamepadState::new(),
                mapping: Mapping::new(),
                tx,
                id,
                ignored: true,
                half_axis_pressed: FnvHashMap::default(),
                have_sent_nonzero_for_axis: Default::default(),
            };
        }

        let (mapping, source_desc) = match db.get_with_kind(uuid) {
            Some((s, kind)) => {
                match Mapping::parse_sdl_mapping(s, gamepad.buttons(), gamepad.axes()) {
                    Ok(result) => {
                        let kind_label = match kind {
                            MatchKind::Exact => "exact",
                            MatchKind::VersionBlind => "version-blind",
                        };
                        let desc = format!("sdl:{} ({})", result.name(), kind_label);
                        (result, desc)
                    }
                    Err(e) => {
                        warn!(
                            "Unable to parse SDL mapping for UUID {uuid}\n\t{e:?}\n\tDefault \
                         mapping will be used.",
                        );
                        (
                            Mapping::default(gamepad),
                            "default (parse error)".to_owned(),
                        )
                    }
                }
            }
            None => {
                if !uuid.is_nil() {
                    warn!("No mapping found for UUID {uuid}\n\tDefault mapping will be used.");
                }
                (Mapping::default(gamepad), "default".to_owned())
            }
        };

        info!(
            "Gamepad {} '{}' ({:04x}:{:04x}, uuid {}): mapping={}, axes={}, buttons={}",
            id.0,
            gamepad.name(),
            vid,
            pid,
            uuid,
            source_desc,
            gamepad.axes().len(),
            gamepad.buttons().len()
        );

        if gamepad.is_ff_supported() && gamepad.is_connected() {
            if let Some(device) = gamepad.ff_device() {
                let _ = tx.send(Message::Open { id: id.0, device });
            }
        }

        GamepadData {
            state: GamepadState::new(),
            mapping,
            tx,
            id,
            ignored: false,
            half_axis_pressed: FnvHashMap::default(),
            have_sent_nonzero_for_axis: Default::default(),
        }
    }

    /// if `mapping_source()` is `SdlMappings` returns the name of the mapping used by the gamepad.
    /// Otherwise returns `None`.
    ///
    /// Warning: Mappings are set after event `Connected` is processed, therefore this function will
    /// always return `None` before first calls to `Gilrs::next_event()`.
    pub fn map_name(&self) -> Option<&str> {
        if self.mapping.is_default() {
            None
        } else {
            Some(self.mapping.name())
        }
    }

    /// Examines cached gamepad state to check if the given button is pressed. Panics if `btn` is
    /// `Unknown`.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version has to check which `Code` is mapped to element of
    /// gamepad.
    pub fn is_pressed(&self, btn: Button) -> bool {
        assert_ne!(btn, Button::Unknown);

        if let Some(key) = self.mapping.half_axis_rev(&AxisOrBtn::Btn(btn)) {
            return self.half_axis_pressed.get(&key).copied().unwrap_or(false);
        }

        self.button_code(btn)
            .or_else(|| btn.to_nec())
            .map(|nec| self.state.is_pressed(nec))
            .unwrap_or(false)
    }

    /// Examines cached gamepad state to check axis's value. Panics if `axis` is `Unknown`.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version has to check which `Code` is mapped to element of
    /// gamepad.
    pub fn value(&self, axis: Axis) -> f32 {
        assert_ne!(axis, Axis::Unknown);

        self.axis_code(axis)
            .map(|nec| self.state.value(nec))
            .unwrap_or(0.0)
    }

    /// Returns button state and when it changed.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version has to check which `Code` is mapped to element of
    /// gamepad.
    pub fn button_data(&self, btn: Button) -> Option<&ButtonData> {
        self.button_code(btn)
            .and_then(|nec| self.state.button_data(nec))
    }

    /// Returns axis state and when it changed.
    ///
    /// If you know `Code` of the element that you want to examine, it's recommended to use methods
    /// directly on `State`, because this version has to check which `Code` is mapped to element of
    /// gamepad.
    pub fn axis_data(&self, axis: Axis) -> Option<&AxisData> {
        self.axis_code(axis)
            .and_then(|nec| self.state.axis_data(nec))
    }

    /// Returns `AxisOrBtn` mapped to `Code`.
    pub fn axis_or_btn_name(&self, ec: Code) -> Option<AxisOrBtn> {
        self.mapping.map(&ec.0)
    }

    /// Whether the mapping inverts the axis at `ec` (a trailing `~`).
    pub(crate) fn is_axis_inverted(&self, ec: Code) -> bool {
        self.mapping.is_inverted(&ec.0)
    }

    /// Returns `Code` associated with `btn`.
    pub fn button_code(&self, btn: Button) -> Option<Code> {
        self.mapping.map_rev(&AxisOrBtn::Btn(btn)).map(Code)
    }

    /// Returns `Code` associated with `axis`.
    pub fn axis_code(&self, axis: Axis) -> Option<Code> {
        self.mapping.map_rev(&AxisOrBtn::Axis(axis)).map(Code)
    }
}

/// Source of gamepad mappings.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MappingSource {
    /// Gamepad uses SDL mappings.
    SdlMappings,
    /// Gamepad does not use any mappings but driver should provide unified controller layout.
    Driver,
    /// Gamepad does not use any mappings and most gamepad events will probably be `Button::Unknown`
    /// or `Axis::Unknown`
    None,
}

/// Gamepad ID.
///
/// It's not possible to create an instance of this type directly, but you can obtain one from a Gamepad
/// handle or any event. ID is valid for the entire lifetime of the `Gilrs` context.
#[derive(Copy, Clone, Eq, PartialEq, Debug, Hash)]
#[cfg_attr(feature = "serde-serialize", derive(Serialize, Deserialize))]
pub struct GamepadId(pub(crate) usize);

impl From<GamepadId> for usize {
    fn from(x: GamepadId) -> usize {
        x.0
    }
}

impl Display for GamepadId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

fn axis_value(info: &AxisInfo, val: i32, axis: Axis) -> f32 {
    let mut range = info.max as f32 - info.min as f32;
    let mut val = val as f32 - info.min as f32;

    if let Some(i_range) = info.max.checked_sub(info.min) {
        // Only consider adjusting range & val if calculating the range doesn't cause overflow.  If
        // the range is so large overflow occurs, adjusting values by 1.0 would be insignificant.
        if i_range % 2 == 1 {
            // Add one to range and val, so the value is centered (like 127/255) will be mapped 0.0
            range += 1.0;
            val += 1.0;
        }
    }

    val = val / range * 2.0 - 1.0;

    if gilrs_core::IS_Y_AXIS_REVERSED
        && (axis == Axis::LeftStickY || axis == Axis::RightStickY || axis == Axis::DPadY)
        && val != 0.0
    {
        val = -val;
    }

    utils::clamp(val, -1.0, 1.0)
}

fn mapped_axis_value(info: &AxisInfo, val: i32, axis: Axis, inverted: bool) -> f32 {
    let val = axis_value(info, val, axis);
    if inverted && val != 0.0 { -val } else { val }
}

fn mapped_btn_value(info: &AxisInfo, val: i32, inverted: bool) -> f32 {
    let val = btn_value(info, val);
    if inverted { 1.0 - val } else { val }
}

#[allow(clippy::too_many_arguments)]
fn process_half_axis(
    id: GamepadId,
    time: SystemTime,
    nec: Code,
    raw_val: i32,
    axis_info: &AxisInfo,
    halves: HalfAxisMapping,
    half_pressed: &mut FnvHashMap<(gilrs_core::EvCode, bool), bool>,
    axis_to_btn_pressed: f32,
    axis_to_btn_released: f32,
    out: &mut VecDeque<Event>,
) {
    // Use `Axis::Unknown` so platform Y-inversion does not flip a half-axis
    // before splitting into its `+aN` (upper) and `-aN` (lower) halves.
    let norm = axis_value(axis_info, raw_val, Axis::Unknown);
    for (is_upper, target) in [(true, halves.upper), (false, halves.lower)] {
        let Some(half) = target else {
            continue;
        };
        let raw_half = if is_upper {
            norm.max(0.0)
        } else {
            (-norm).max(0.0)
        };
        let val = utils::clamp(
            if half.inverted {
                1.0 - raw_half
            } else {
                raw_half
            },
            0.0,
            1.0,
        );
        match half.target {
            AxisOrBtn::Btn(b) => {
                let pressed_slot = half_pressed.entry((nec.0, is_upper)).or_insert(false);
                if val >= axis_to_btn_pressed && !*pressed_slot {
                    *pressed_slot = true;
                    out.push_back(Event {
                        id,
                        time,
                        event: EventType::ButtonPressed(b, nec),
                    });
                    out.push_back(Event {
                        id,
                        time,
                        event: EventType::ButtonChanged(b, val, nec),
                    });
                } else if val <= axis_to_btn_released && *pressed_slot {
                    *pressed_slot = false;
                    out.push_back(Event {
                        id,
                        time,
                        event: EventType::ButtonReleased(b, nec),
                    });
                    out.push_back(Event {
                        id,
                        time,
                        event: EventType::ButtonChanged(b, val, nec),
                    });
                } else {
                    out.push_back(Event {
                        id,
                        time,
                        event: EventType::ButtonChanged(b, val, nec),
                    });
                }
            }
            AxisOrBtn::Axis(a) => {
                let mut axis_val = match half.output {
                    AxisRange::LowerHalf => -val,
                    AxisRange::UpperHalf | AxisRange::Full => val,
                };
                if gilrs_core::IS_Y_AXIS_REVERSED
                    && (a == Axis::LeftStickY || a == Axis::RightStickY || a == Axis::DPadY)
                    && axis_val != 0.0
                {
                    axis_val = -axis_val;
                }
                out.push_back(Event {
                    id,
                    time,
                    event: EventType::AxisChanged(a, utils::clamp(axis_val, -1.0, 1.0), nec),
                });
            }
        }
    }
}

fn btn_value(info: &AxisInfo, val: i32) -> f32 {
    let range = info.max as f32 - info.min as f32;
    let mut val = val as f32 - info.min as f32;
    val /= range;

    utils::clamp(val, 0.0, 1.0)
}

/// Error type which can be returned when creating `Gilrs`.
#[non_exhaustive]
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Error {
    /// Gilrs does not support the current platform, but you can use dummy context from this error if
    /// gamepad input is not essential.
    NotImplemented(Gilrs),
    /// Either `pressed ≤ released` or one of values is outside [0.0, 1.0] range.
    InvalidAxisToBtn,
    /// Platform specific error.
    Other(Box<dyn error::Error + Send + Sync + 'static>),
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotImplemented(_) => f.write_str("Gilrs does not support current platform."),
            Error::InvalidAxisToBtn => f.write_str(
                "Either `pressed ≤ released` or one of values is outside [0.0, 1.0] range.",
            ),
            Error::Other(ref e) => e.fmt(f),
        }
    }
}

impl error::Error for Error {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Error::Other(e) => Some(e.as_ref()),
            _ => None,
        }
    }
}

const _: () = {
    const fn assert_send<T: Send>() {}

    #[cfg(not(target_arch = "wasm32"))]
    assert_send::<Gilrs>();
};

#[cfg(test)]
mod tests {
    use super::{
        Axis, AxisInfo, AxisOrBtn, AxisRange, Button, Code, EventType, FnvHashMap, GamepadId,
        HalfAxisMapping, IgnoredDevices, SystemTime, VecDeque, axis_value, btn_value,
        mapped_axis_value, mapped_btn_value, process_half_axis,
    };
    use crate::mapping::HalfAxisTarget;
    use gilrs_core::native_ev_codes as nec;

    #[test]
    fn axis_value_documented_case() {
        let info = AxisInfo {
            min: 0,
            max: 255,
            deadzone: None,
        };
        let axis = Axis::LeftStickY;
        assert_eq!(0., axis_value(&info, 127, axis));
    }

    #[test]
    fn axis_value_overflow() {
        let info = AxisInfo {
            min: i32::MIN,
            max: i32::MAX,
            deadzone: None,
        };
        let axis = Axis::LeftStickY;

        assert_eq!(0., axis_value(&info, -1, axis));
        assert_eq!(0., axis_value(&info, 0, axis));
        assert_eq!(0., axis_value(&info, 1, axis));

        assert_eq!(1.0, axis_value(&info, i32::MIN, axis));
        assert_eq!(-1.0, axis_value(&info, i32::MAX, axis));
    }

    #[test]
    fn btn_value_overflow() {
        let info = AxisInfo {
            min: i32::MIN,
            max: i32::MAX,
            deadzone: None,
        };

        assert_eq!(0.5, btn_value(&info, -1));
        assert_eq!(0.5, btn_value(&info, 0));
        assert_eq!(0.5, btn_value(&info, 1));

        assert_eq!(0.0, btn_value(&info, i32::MIN));
        assert_eq!(1.0, btn_value(&info, i32::MAX));
    }

    #[test]
    fn inverted_axis_and_trigger_values() {
        let stick = AxisInfo {
            min: 0,
            max: 255,
            deadzone: None,
        };
        assert_eq!(0.0, mapped_axis_value(&stick, 127, Axis::RightStickX, true));
        assert_eq!(
            -mapped_axis_value(&stick, 255, Axis::RightStickX, false),
            mapped_axis_value(&stick, 255, Axis::RightStickX, true)
        );
        assert_eq!(
            -mapped_axis_value(&stick, 0, Axis::RightStickY, false),
            mapped_axis_value(&stick, 0, Axis::RightStickY, true)
        );

        let trigger = AxisInfo {
            min: i16::MIN as i32,
            max: i16::MAX as i32,
            deadzone: None,
        };
        // An inverted trigger (e.g. `lefttrigger:a4~`) rests at `max` (0.0) and
        // pulls toward `min` (1.0).
        assert_eq!(0.0, mapped_btn_value(&trigger, i16::MAX as i32, true));
        assert_eq!(1.0, mapped_btn_value(&trigger, i16::MIN as i32, true));
        assert_eq!(0.0, mapped_btn_value(&trigger, i16::MIN as i32, false));
        assert_eq!(1.0, mapped_btn_value(&trigger, i16::MAX as i32, false));
    }

    #[test]
    fn half_axis_split_triggers_emit_independent_events() {
        let info = AxisInfo {
            min: i16::MIN as i32,
            max: i16::MAX as i32,
            deadzone: None,
        };
        let halves = HalfAxisMapping {
            upper: Some(HalfAxisTarget {
                target: AxisOrBtn::Btn(Button::LeftTrigger2),
                output: AxisRange::Full,
                inverted: false,
            }),
            lower: Some(HalfAxisTarget {
                target: AxisOrBtn::Btn(Button::RightTrigger2),
                output: AxisRange::Full,
                inverted: false,
            }),
        };
        let nec = Code(nec::AXIS_LEFTZ);
        let mut pressed = FnvHashMap::default();
        let mut out = VecDeque::new();
        let now = SystemTime::UNIX_EPOCH;

        // Pull LT (+a2) fully.
        process_half_axis(
            GamepadId(0),
            now,
            nec,
            i16::MAX as i32,
            &info,
            halves,
            &mut pressed,
            0.75,
            0.65,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|e| matches!(e.event, EventType::ButtonPressed(Button::LeftTrigger2, _)))
        );
        assert!(out.iter().any(|e| matches!(
            e.event,
            EventType::ButtonChanged(Button::LeftTrigger2, v, _) if (v - 1.0).abs() < 1e-4
        )));
        assert!(
            !out.iter()
                .any(|e| matches!(e.event, EventType::ButtonPressed(Button::RightTrigger2, _)))
        );
        assert_eq!(pressed.get(&(nec.0, true)), Some(&true));
        assert_eq!(pressed.get(&(nec.0, false)), Some(&false));

        // Pull RT (-a2) fully: LT must release and RT must press.
        out.clear();
        process_half_axis(
            GamepadId(0),
            now,
            nec,
            i16::MIN as i32,
            &info,
            halves,
            &mut pressed,
            0.75,
            0.65,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|e| matches!(e.event, EventType::ButtonReleased(Button::LeftTrigger2, _)))
        );
        assert!(
            out.iter()
                .any(|e| matches!(e.event, EventType::ButtonPressed(Button::RightTrigger2, _)))
        );
        assert!(out.iter().any(|e| matches!(
            e.event,
            EventType::ButtonChanged(Button::RightTrigger2, v, _) if (v - 1.0).abs() < 1e-4
        )));
        assert_eq!(pressed.get(&(nec.0, true)), Some(&false));
        assert_eq!(pressed.get(&(nec.0, false)), Some(&true));

        // Return to center: RT must release.
        out.clear();
        process_half_axis(
            GamepadId(0),
            now,
            nec,
            0,
            &info,
            halves,
            &mut pressed,
            0.75,
            0.65,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|e| matches!(e.event, EventType::ButtonReleased(Button::RightTrigger2, _)))
        );
        assert_eq!(pressed.get(&(nec.0, false)), Some(&false));
    }

    #[test]
    fn half_axis_dpad_emits_both_directions() {
        let info = AxisInfo {
            min: 0,
            max: 255,
            deadzone: None,
        };
        let halves = HalfAxisMapping {
            upper: Some(HalfAxisTarget {
                target: AxisOrBtn::Btn(Button::DPadDown),
                output: AxisRange::Full,
                inverted: false,
            }),
            lower: Some(HalfAxisTarget {
                target: AxisOrBtn::Btn(Button::DPadUp),
                output: AxisRange::Full,
                inverted: false,
            }),
        };
        let nec = Code(nec::AXIS_LSTICKY);
        let mut pressed = FnvHashMap::default();
        let mut out = VecDeque::new();
        let now = SystemTime::UNIX_EPOCH;

        // Raw 255 (+1.0) -> DPadDown
        process_half_axis(
            GamepadId(0),
            now,
            nec,
            255,
            &info,
            halves,
            &mut pressed,
            0.75,
            0.65,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|e| matches!(e.event, EventType::ButtonPressed(Button::DPadDown, _)))
        );
        assert!(
            !out.iter()
                .any(|e| matches!(e.event, EventType::ButtonPressed(Button::DPadUp, _)))
        );

        // Raw 0 (-1.0) -> DPadDown released, DPadUp pressed
        out.clear();
        process_half_axis(
            GamepadId(0),
            now,
            nec,
            0,
            &info,
            halves,
            &mut pressed,
            0.75,
            0.65,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|e| matches!(e.event, EventType::ButtonReleased(Button::DPadDown, _)))
        );
        assert!(
            out.iter()
                .any(|e| matches!(e.event, EventType::ButtonPressed(Button::DPadUp, _)))
        );
    }

    #[test]
    fn ignored_devices_env_parsing() {
        // Steam Input hides the physical Steam Deck (28de:1205) and Stadia (18d1:9400)
        // controllers while keeping Steam Virtual Gamepad (28de:11ff).
        let ignore =
            IgnoredDevices::from_env_strings(Some("0x28DE/0x1205, 0x18D1/0x9400"), None, None);
        // `EXCEPT` keeps only Steam Virtual Gamepad and takes precedence over `IGNORE`, as in SDL.
        let except =
            IgnoredDevices::from_env_strings(Some("0x28DE/0x11FF"), Some("0x28DE/0x11FF"), None);
        // A malformed or missing `@file` in `EXCEPT` must not lock out all controllers.
        let bad_except = IgnoredDevices::from_env_strings(None, Some("@/nonexistent/file"), None);
        // SDL has no wildcard. An id of `0x0000` matches only a device whose id is 0.
        let zero =
            IgnoredDevices::from_env_strings(Some("0x18D1/0x0000, 0x0000/0x0000"), None, None);

        let cases = [
            (&ignore, 0x28de, 0x1205, true),
            (&ignore, 0x18d1, 0x9400, true),
            (&ignore, 0x28de, 0x11ff, false),
            (&ignore, 0x054c, 0x09cc, false),
            (&except, 0x28de, 0x11ff, false),
            (&except, 0x28de, 0x1205, true),
            (&except, 0x18d1, 0x9400, true),
            (&bad_except, 0x28de, 0x1205, false),
            (&zero, 0x18d1, 0x9400, false),
            (&zero, 0x28de, 0x11ff, false),
            (&zero, 0x18d1, 0x0000, true),
            (&zero, 0x0000, 0x0000, true),
        ];
        for (devices, vid, pid, hidden) in cases {
            assert_eq!(
                devices.should_ignore_ids(Some(vid), Some(pid), 0, false),
                hidden,
                "{vid:04x}:{pid:04x} with {devices:?}"
            );
        }
        assert!(!ignore.should_ignore_ids(None, None, 0, false));
    }

    #[test]
    fn steam_virtual_gamepad_kept_when_steam_allows_it() {
        // Steam can name its own virtual gamepad in `IGNORE`, or leave it out
        // of `EXCEPT`. Each list below hides every device in `devices` unless
        // the allow variable keeps it.
        let lists = [
            (Some("0x28DE/0x11FF, 0x28DE/0x1205, 0x045E/0x028E"), None),
            (None, Some("0x054C/0x0CE6")),
        ];
        // Vendor id, product id, version, whether the game runs on macOS, and
        // whether the allow variable keeps the device.
        let devices = [
            // Steam Virtual Gamepad on Linux and Windows.
            (0x28de, 0x11ff, 0x0001, false, true),
            // The Steam Deck's physical controls.
            (0x28de, 0x1205, 0x0001, false, false),
            // Steam Virtual Gamepad on macOS.
            (0x045e, 0x028e, 0x0000, true, true),
            // A physical wired Xbox 360 controller on macOS.
            (0x045e, 0x028e, 0x0114, true, false),
            // On macOS, Valve's Linux and Windows ids are an ordinary device.
            (0x28de, 0x11ff, 0x0001, true, false),
        ];
        for (ignore, except) in lists {
            for allow in ["1", "true", "TRUE"] {
                let allowed = IgnoredDevices::from_env_strings(ignore, except, Some(allow));
                for (vid, pid, version, macos, kept) in devices {
                    assert_eq!(
                        allowed.should_ignore_ids(Some(vid), Some(pid), version, macos),
                        !kept,
                        "{vid:04x}:{pid:04x} v{version:04x} macos={macos} with {allowed:?}"
                    );
                }
            }
            // Without the allow variable, the lists hide the virtual gamepad
            // like any other device.
            for allow in [None, Some(""), Some("0"), Some("false"), Some("FALSE")] {
                let devices = IgnoredDevices::from_env_strings(ignore, except, allow);
                assert!(
                    devices.should_ignore_ids(Some(0x28de), Some(0x11ff), 0x0001, false),
                    "allow={allow:?}"
                );
            }
        }
    }
}
