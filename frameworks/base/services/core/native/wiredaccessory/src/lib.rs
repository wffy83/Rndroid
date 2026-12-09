// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServer's one API-34 WiredAccessoryManager object and original asynchronous routing.

#![deny(missing_docs)]
#![allow(dead_code)]

use native_audio_device_info_client as audio;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAudioManager};
use crate::extcon::{self, ExtconInfo};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher};
use crate::native_input_configuration::{InputManagerService, WiredAccessoryCallbacks};
use native_monitor_client::Monitor;
use native_framework::native_power_manager_client::PowerWakeLock;
use native_framework::native_uevent_owner::{UEvent, UEventObserver};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

mod resources { include!(concat!(env!("OUT_DIR"), "/wired_accessory_resource_ids.rs")); }

const TAG: &str = "WiredAccessoryManager";
const SOURCE_ANY: u32 = 0xffff_ff00;
const SW_HEADPHONE_INSERT: i32 = 2;
const SW_MICROPHONE_INSERT: i32 = 4;
const SW_LINEOUT_INSERT: i32 = 6;
const SW_HEADPHONE_BIT: u32 = 1 << SW_HEADPHONE_INSERT;
const SW_MICROPHONE_BIT: u32 = 1 << SW_MICROPHONE_INSERT;
const SW_LINEOUT_BIT: u32 = 1 << SW_LINEOUT_INSERT;
const SW_HEADPHONE_MICROPHONE_BITS: u32 = SW_HEADPHONE_BIT | SW_MICROPHONE_BIT;
const BIT_HEADSET: u32 = 1;
const BIT_HEADSET_NO_MIC: u32 = 2;
const BIT_USB_HEADSET_ANLG: u32 = 4;
const BIT_USB_HEADSET_DGTL: u32 = 8;
const BIT_HDMI_AUDIO: u32 = 16;
const BIT_LINEOUT: u32 = 32;
const SUPPORTED_HEADSETS: u32 = 63;
const MSG_NEW_DEVICE_STATE: i32 = 1;
const MSG_SYSTEM_READY: i32 = 2;

struct State { headset: u32, switch_values: u32 }

#[derive(Clone)]
struct UEventInfo { name: &'static str, state1: u32, state2: u32, state_n: u32 }
impl UEventInfo {
    fn new(name: &'static str, state1: u32, state2: u32, state_n: u32) -> Self {
        Self { name, state1, state2, state_n }
    }
    fn device_path(&self) -> String { format!("/devices/virtual/switch/{}", self.name) }
    fn state_path(&self) -> String { format!("/sys/class/switch/{}/state", self.name) }
    fn exists(&self) -> bool { Path::new(&self.state_path()).exists() }
    fn new_headset_state(&self, old: u32, switch: i32) -> u32 {
        let preserve = !(self.state1 | self.state2 | self.state_n);
        let set = if switch == 1 { self.state1 } else if switch == 2 { self.state2 }
            else if switch == self.state_n as i32 { self.state_n } else { 0 };
        old & preserve | set
    }
}

enum Message { SystemReady, NewDeviceState { headset: u32, previous: u32, name: String } }
// Every queued Message retains the same outer WAM until its original Handler dispatch ends.
struct Dispatch(Arc<WiredAccessoryManager>);
impl TypedEventDispatcher<Message> for Dispatch {
    fn dispatch(&self, event: Message) { self.try_dispatch(event).expect("wired accessory Handler failed") }
    fn try_dispatch(&self, event: Message) -> Result<(), CallbackFailure> {
        let manager = &self.0;
        manager.active_dispatches.fetch_add(1, Ordering::SeqCst);
        // Explicit teardown cancels queued work. A message already removed from the queue but
        // not yet dispatched may still enter here; it must not consume a released WakeLock.
        if manager.detached.load(Ordering::SeqCst) {
            if manager.active_dispatches.fetch_sub(1, Ordering::SeqCst) == 1 {
                manager.release_teardown_wake_lock();
            }
            return Ok(());
        }
        let result = (|| match event {
            Message::SystemReady => {
                manager.on_system_ready()?;
                manager.wake_lock.release().map_err(CallbackFailure::new)
            }
            Message::NewDeviceState { headset, previous, name } => {
                manager.set_devices_state(headset, previous, &name)?;
                manager.wake_lock.release().map_err(CallbackFailure::new)
            }
        })();
        if manager.active_dispatches.fetch_sub(1, Ordering::SeqCst) == 1
            && manager.detached.load(Ordering::SeqCst) {
            manager.release_teardown_wake_lock();
        }
        result
    }
}

/// One WAM instance, retained by InputManagerService's original callback field.
pub struct WiredAccessoryManager {
    self_weak: Weak<Self>,
    lock: Monitor,
    state: Mutex<State>,
    wake_lock: Arc<PowerWakeLock>,
    audio: NativeContextAudioManager,
    input: Mutex<Option<Arc<InputManagerService>>>,
    handler: Handler,
    use_dev_input_event: bool,
    extcon_infos: Vec<Arc<ExtconInfo>>,
    uevent_infos: Vec<UEventInfo>,
    extcon_observer: Mutex<Option<UEventObserver>>,
    switch_observer: Mutex<Option<UEventObserver>>,
    active_dispatches: AtomicUsize,
    detached: AtomicBool,
    teardown_wake_finalized: AtomicBool,
}

impl WiredAccessoryManager {
    /// Original field initialization and constructor order. This must run on SystemServer's
    /// current Looper, before the non-Watch callback is attached to the same Input instance.
    pub fn new(context: NativeApplicationContext, input: &Arc<InputManagerService>)
        -> Result<Arc<Self>, String> {
        // `mHandler` is an instance field initializer, preceding the Java constructor body.
        let handler = Looper::current_queue().ok_or_else(||
            "WiredAccessoryManager constructed without current Looper".to_owned())?
            .create_handler(true, false);
        let power = context.power_manager().map_err(|error| error.to_string())?
            .ok_or_else(|| "WiredAccessoryManager POWER_SERVICE is null".to_owned())?;
        let wake_lock = Arc::new(power.new_wake_lock(1, TAG).map_err(|error| error.to_string())?);
        wake_lock.set_reference_counted(false);
        let audio = context.audio_manager();
        let use_dev_input_event = context.context_boolean_classified(
            resources::CONFIG_USEDEVINPUTEVENTFORAUDIOJACK)
            .map_err(|error| error.to_string())?;
        // Java constructs ExtconObserver before generic WiredAccessoryObserver.
        let extcon_infos = extcon::audio_infos();
        let uevent_infos = Self::observed_switches(use_dev_input_event);
        let manager = Arc::new_cyclic(|weak| Self {
            self_weak: weak.clone(), lock: Monitor::new(),
            state: Mutex::new(State { headset: 0, switch_values: 0 }), wake_lock, audio,
            input: Mutex::new(Some(Arc::clone(input))), handler, use_dev_input_event,
            extcon_infos, uevent_infos, extcon_observer: Mutex::new(None),
            switch_observer: Mutex::new(None),
            active_dispatches: AtomicUsize::new(0), detached: AtomicBool::new(false),
            teardown_wake_finalized: AtomicBool::new(false),
        });
        manager.install_observers()?;
        Ok(manager)
    }

    fn observed_switches(use_dev_input_event: bool) -> Vec<UEventInfo> {
        let mut found = Vec::new();
        if !use_dev_input_event {
            let info = UEventInfo::new("h2w", BIT_HEADSET, BIT_HEADSET_NO_MIC, BIT_LINEOUT);
            if info.exists() { found.push(info); }
        }
        let info = UEventInfo::new("usb_audio", BIT_USB_HEADSET_ANLG, BIT_USB_HEADSET_DGTL, 0);
        if info.exists() { found.push(info); }
        let hdmi_audio = UEventInfo::new("hdmi_audio", BIT_HDMI_AUDIO, 0, 0);
        if hdmi_audio.exists() { found.push(hdmi_audio); }
        else {
            let hdmi = UEventInfo::new("hdmi", BIT_HDMI_AUDIO, 0, 0);
            if hdmi.exists() { found.push(hdmi); }
        }
        found
    }

    fn install_observers(&self) -> Result<(), String> {
        let owner = self.self_weak.clone();
        let extcon = UEventObserver::new(move || owner.upgrade(), Self::on_extcon_event);
        *self.extcon_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(extcon);
        let owner = self.self_weak.clone();
        let generic = UEventObserver::new(move || owner.upgrade(), Self::on_switch_event);
        *self.switch_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(generic);
        Ok(())
    }

    // Transfer the same observer out of
    // the short slot lock before owner calls; concurrent teardown either takes it from the slot
    // afterwards or sets detached so this operation stops it before dropping the local handle.
    fn finish_observer_use(&self, slot: &Mutex<Option<UEventObserver>>,
        observer: UEventObserver) {
        let mut observer = Some(observer);
        {
            let mut target = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !self.detached.load(Ordering::SeqCst) { *target = observer.take(); }
        }
        if let Some(observer) = observer { observer.stop_observing(); }
    }

    fn release_teardown_wake_lock(&self) {
        if !self.teardown_wake_finalized.swap(true, Ordering::SeqCst)
            && self.wake_lock.is_held() {
            self.wake_lock.release().expect("WAM teardown failed to release WakeLock");
        }
    }

    /// Explicit SystemServer teardown, never called during normal boot. UEvent registrations
    /// are removed before breaking their original strong outer references; queued messages are
    /// then cancelled, while a message already dispatching still retains this same object.
    pub fn detach(&self) {
        if self.detached.swap(true, Ordering::SeqCst) { return; }
        let extcon = self.extcon_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let switches = self.switch_observer.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(observer) = extcon.as_ref() { observer.stop_observing(); }
        if let Some(observer) = switches.as_ref() { observer.stop_observing(); }
        let _ = self.handler.remove_messages(MSG_NEW_DEVICE_STATE);
        let _ = self.handler.remove_messages(MSG_SYSTEM_READY);
        if self.active_dispatches.load(Ordering::SeqCst) == 0 {
            self.release_teardown_wake_lock();
        }
        let input = self.input.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(input);
        drop(extcon);
        drop(switches);
    }

    fn post(&self, message: Message, what: i32) -> Result<(), CallbackFailure> {
        let dispatcher: Arc<dyn TypedEventDispatcher<Message>> = Arc::new(Dispatch(
            self.self_weak.upgrade().expect("queued WAM message requires the live outer instance")));
        match self.handler.typed(dispatcher).send(message, MessageOptions { what,
            ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn update_locked(&self, name: &str, new_state: u32) -> Result<(), CallbackFailure> {
        let headset = new_state & SUPPORTED_HEADSETS;
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).headset;
        if previous == headset { return Ok(()); }
        let h2w = headset & (BIT_HEADSET | BIT_HEADSET_NO_MIC | BIT_LINEOUT);
        let usb = headset & (BIT_USB_HEADSET_ANLG | BIT_USB_HEADSET_DGTL);
        let h2w_valid = h2w != (BIT_HEADSET | BIT_HEADSET_NO_MIC | BIT_LINEOUT);
        let usb_valid = usb != (BIT_USB_HEADSET_ANLG | BIT_USB_HEADSET_DGTL);
        if !h2w_valid && !usb_valid { return Ok(()); }
        self.wake_lock.acquire().map_err(CallbackFailure::new)?;
        self.post(Message::NewDeviceState { headset, previous, name: String::new() },
            MSG_NEW_DEVICE_STATE)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).headset = headset;
        let _ = name; // Original updateLocked logs newName only when compile-time LOG is true.
        Ok(())
    }

    fn on_system_ready(&self) -> Result<(), CallbackFailure> {
        if self.use_dev_input_event {
            let input = self.input.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe, "WiredAccessoryManager Input owner was released")))?;
            let mut values = 0;
            for (code, bit) in [(SW_HEADPHONE_INSERT, SW_HEADPHONE_BIT),
                (SW_MICROPHONE_INSERT, SW_MICROPHONE_BIT), (SW_LINEOUT_INSERT, SW_LINEOUT_BIT)] {
                if input.get_switch_state(-1, SOURCE_ANY, code) == 1 { values |= bit; }
            }
            self.notify_wired_accessory_changed(0, values,
                SW_HEADPHONE_BIT | SW_MICROPHONE_BIT | SW_LINEOUT_BIT)?;
        }
        if extcon::extcon_exists() { self.init_extcon() } else { self.init_switches() }
    }

    fn set_devices_state(&self, headset: u32, previous: u32, name: &str)
        -> Result<(), CallbackFailure> {
        let _guard = self.lock.enter();
        for bit in [BIT_HEADSET, BIT_HEADSET_NO_MIC, BIT_USB_HEADSET_ANLG,
            BIT_USB_HEADSET_DGTL, BIT_HDMI_AUDIO, BIT_LINEOUT] {
            if (headset & bit) == (previous & bit) { continue; }
            let state = i32::from(headset & bit != 0);
            let (output, input) = match bit {
                BIT_HEADSET => (audio::DEVICE_OUT_WIRED_HEADSET, audio::DEVICE_IN_WIRED_HEADSET),
                BIT_HEADSET_NO_MIC => (audio::DEVICE_OUT_WIRED_HEADPHONE, 0),
                BIT_USB_HEADSET_ANLG => (audio::DEVICE_OUT_ANLG_DOCK_HEADSET, 0),
                BIT_USB_HEADSET_DGTL => (audio::DEVICE_OUT_DGTL_DOCK_HEADSET, 0),
                BIT_HDMI_AUDIO => (audio::DEVICE_OUT_HDMI, 0),
                BIT_LINEOUT => (audio::DEVICE_OUT_LINE, 0),
                _ => unreachable!(),
            };
            self.audio.set_wired_device_connection_state(output, state, "", name)
                .map_err(CallbackFailure::new)?;
            if input != 0 {
                self.audio.set_wired_device_connection_state(input, state, "", name)
                    .map_err(CallbackFailure::new)?;
            }
        }
        Ok(())
    }

    fn init_switches(&self) -> Result<(), CallbackFailure> {
        let observer = self.switch_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().expect("constructed switch observer");
        let result = (|| {
        {
            let _guard = self.lock.enter();
            for info in &self.uevent_infos {
                if let Ok(contents) = std::fs::read_to_string(info.state_path()) {
                    if let Ok(value) = contents.trim().parse::<i32>() {
                        if value > 0 { self.update_switch_locked(&info.device_path(), info.name, value)?; }
                    }
                }
            }
        }
        for info in &self.uevent_infos {
            observer.start_observing(&format!("DEVPATH={}", info.device_path()))?;
            if self.detached.load(Ordering::Acquire) {
                observer.stop_observing();
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                    "WAM switch observer registered during teardown")));
            }
        }
        Ok(())
        })();
        self.finish_observer_use(&self.switch_observer, observer);
        result
    }

    fn update_switch_locked(&self, path: &str, name: &str, value: i32)
        -> Result<(), CallbackFailure> {
        for info in &self.uevent_infos {
            if path == info.device_path() {
                let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).headset;
                return self.update_locked(name, info.new_headset_state(previous, value));
            }
        }
        Ok(())
    }

    fn on_switch_event(&self, event: &UEvent) -> Result<(), CallbackFailure> {
        let path = event.get("DEVPATH");
        let name = event.get("SWITCH_NAME");
        let value = event.get("SWITCH_STATE");
        let value = match value.as_deref().and_then(|value| value.parse::<i32>().ok()) {
            Some(value) => value,
            None => {
                let mut message: Vec<u16> = "Could not parse switch state from event ".encode_utf16().collect();
                message.extend(event.to_string_units()?);
                native_framework::native_log_output::error_nullable(
                    native_framework::native_log_output::SYSTEM,
                    Some(&TAG.encode_utf16().collect::<Vec<_>>()), Some(&message))?;
                return Ok(());
            }
        };
        let _guard = self.lock.enter();
        let path = path.ok_or_else(|| native_framework::native_throwable_sdk::null_pointer_message(None))?;
        self.update_switch_locked(&path, name.as_deref().unwrap_or(""), value)
    }

    fn init_extcon(&self) -> Result<(), CallbackFailure> {
        let observer = self.extcon_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().expect("constructed extcon observer");
        let result = (|| {
        for info in &self.extcon_infos {
            if let Ok(state) = std::fs::read_to_string(info.state_path()) {
                self.update_extcon(info, &info.name(), state.trim())?;
            }
            if let Some(path) = info.device_path() {
                observer.start_observing(&format!("DEVPATH={path}"))?;
                if self.detached.load(Ordering::Acquire) {
                    observer.stop_observing();
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                        "WAM extcon observer registered during teardown")));
                }
            }
        }
        Ok(())
        })();
        self.finish_observer_use(&self.extcon_observer, observer);
        result
    }

    fn on_extcon_event(&self, event: &UEvent) -> Result<(), CallbackFailure> {
        let Some(path) = event.get("DEVPATH") else { return Ok(()); };
        if let Some(info) = self.extcon_infos.iter().find(|info| info.device_path().as_deref() == Some(path.as_str())) {
            let name = event.get("NAME");
            let state = event.get("STATE").ok_or_else(|| native_framework::native_throwable_sdk::null_pointer_message(None))?;
            self.update_extcon(info, name.as_deref().unwrap_or(""), &state)?;
        }
        Ok(())
    }

    fn update_extcon(&self, info: &ExtconInfo, name: &str, status: &str)
        -> Result<(), CallbackFailure> {
        let mut mask = 0;
        let mut state = 0;
        for (cable, bit) in [("HEADPHONE", BIT_HEADSET_NO_MIC),
            ("MICROPHONE", BIT_HEADSET), ("HDMI", BIT_HDMI_AUDIO), ("LINE-OUT", BIT_LINEOUT)] {
            if !info.has_cable_type(cable) { continue; }
            mask |= bit;
            if status.contains(&format!("{cable}=1")) { state |= bit; }
        }
        let _guard = self.lock.enter();
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).headset;
        self.update_locked(name, previous & !(mask & !state) | (mask & state))
    }
}

impl WiredAccessoryCallbacks for WiredAccessoryManager {
    fn notify_wired_accessory_changed(&self, _when_nanos: i64, values: u32, mask: u32)
        -> Result<(), CallbackFailure> {
        if self.detached.load(Ordering::Acquire) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "WiredAccessoryManager callback used after explicit teardown")));
        }
        let _guard = self.lock.enter();
        let (headset, switches) = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.switch_values = state.switch_values & !mask | values;
            (state.headset, state.switch_values)
        };
        let wired = match switches & (SW_HEADPHONE_BIT | SW_MICROPHONE_BIT | SW_LINEOUT_BIT) {
            0 => 0,
            SW_HEADPHONE_BIT => BIT_HEADSET_NO_MIC,
            SW_LINEOUT_BIT => BIT_LINEOUT,
            SW_HEADPHONE_MICROPHONE_BITS => BIT_HEADSET,
            SW_MICROPHONE_BIT => BIT_HEADSET,
            _ => 0,
        };
        self.update_locked("h2w", headset & !(BIT_HEADSET | BIT_HEADSET_NO_MIC | BIT_LINEOUT) | wired)
    }

    fn system_ready(&self) -> Result<(), CallbackFailure> {
        if self.detached.load(Ordering::Acquire) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "WiredAccessoryManager systemReady used after explicit teardown")));
        }
        let _guard = self.lock.enter();
        self.wake_lock.acquire().map_err(CallbackFailure::new)?;
        self.post(Message::SystemReady, MSG_SYSTEM_READY)
    }
}

/// SystemServer's original non-Watch `new WAM` then `setWiredAccessoryCallbacks` slot.
/// Holding this registration through normal boot preserves the Java callback/observer topology;
/// dropping it is an explicit service teardown, not a GC finalizer or boot-stage transition.
pub struct WiredAccessoryRegistration {
    manager: Arc<WiredAccessoryManager>,
    input: Arc<InputManagerService>,
    detached: AtomicBool,
}

impl WiredAccessoryRegistration {
    /// Constructs WAM completely before replacing the same Input instance's callback field.
    /// A constructor error leaves that field unchanged and drops only unpublished resources.
    pub fn attach(context: NativeApplicationContext, input: Arc<InputManagerService>)
        -> Result<Self, String> {
        let manager = WiredAccessoryManager::new(context, &input)?;
        let callback: Arc<dyn WiredAccessoryCallbacks> = manager.clone();
        input.set_wired_accessory_callbacks(callback);
        Ok(Self { manager, input, detached: AtomicBool::new(false) })
    }

    /// Clears only this registration's callback identity, then tears down its own observers.
    pub fn detach(&self) {
        if self.detached.swap(true, Ordering::AcqRel) { return; }
        let callback: Arc<dyn WiredAccessoryCallbacks> = self.manager.clone();
        self.input.clear_wired_accessory_callbacks_if_same(&callback);
        self.manager.detach();
    }
}

impl Drop for WiredAccessoryRegistration {
    fn drop(&mut self) { self.detach(); }
}
