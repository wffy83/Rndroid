// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/display/DisplayManager.java
// Copyright (C) 2012 The Android Open Source Project

//! DisplayManager's Native Binder query boundary; no display authority or fallback provider.
//! Internal Native encoding is not a compatibility endpoint for the Java IDisplayManager wire.

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_manager_interface;
#[cfg(not(native_framework_libcore))]
extern crate native_display_info;

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode,
    FIRST_CALL_TRANSACTION};
use binder::{declare_binder_interface, Interface, SpIBinder, Status, StatusCode};
use crate::native_display_info::DisplayInfo;
use native_binder_death::proxy;
use crate::native_overlay_properties::OverlayProperties;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::sync::Arc;

/// Original one-way display-event callback. Registration remains a DMS/Global consumer action.
pub trait NativeDisplayManagerCallback: Interface {
    /// Delivers an event on the original Binder calling thread.
    fn on_display_event(&self, display_id: i32, event: i32) -> binder::Result<()>;
}
declare_binder_interface! {
    NativeDisplayManagerCallback["android.hardware.display.INativeDisplayManagerCallback"] {
        native: BnNativeDisplayManagerCallback(callback_transact),
        proxy: BpNativeDisplayManagerCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_callback,
    }
}
impl NativeDisplayManagerCallback for Binder<BnNativeDisplayManagerCallback> {
    fn on_display_event(&self, display_id: i32, event: i32) -> binder::Result<()> {
        self.0.on_display_event(display_id, event)
    }
}
impl NativeDisplayManagerCallback for BpNativeDisplayManagerCallback {
    fn on_display_event(&self, display_id: i32, event: i32) -> binder::Result<()> {
        proxy::transact(&self.binder, FIRST_CALL_TRANSACTION, binder::binder_impl::FLAG_ONEWAY, false, |mut data| {
            data.write(&display_id)?; data.write(&event)
        })?;
        Ok(())
    }
}
fn callback_transact(
    service: &dyn NativeDisplayManagerCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    let mut dispatch = Transaction::enter(callback_endpoint())?;
    let result = (|| {
        let decoded = (|| {
            let display_id = data.read()?;
            let event = data.read()?;
            no_trailing_data(data)?;
            Ok((display_id, event))
        })();
        let (display_id, event) = match decoded {
            Ok(value) => value,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        match service.on_display_event(display_id, event) {
            Ok(()) => Ok(()),
            Err(error) => dispatch.recover_service_failure(&error, reply),
        }
    })();
    dispatch.finish(data, reply);
    result
}

const GET_DISPLAY_INFO: TransactionCode = FIRST_CALL_TRANSACTION;
const GET_WIDE_COLOR_SPACE: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const GET_OVERLAY_SUPPORT: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const IS_UID_PRESENT: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const GET_DISPLAY_IDS: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const REGISTER_CALLBACK_WITH_EVENT_MASK: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const GET_BRIGHTNESS_INFO: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const GET_BRIGHTNESS: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const SET_BRIGHTNESS: TransactionCode = FIRST_CALL_TRANSACTION + 8;

/// Original BrightnessInfo value returned by the same DMS display-power controller.
/// It contains no cache, display identity or brightness authority.
#[derive(Clone, Copy, Debug)]
pub struct BrightnessInfo {
    /// Current brightness.
    pub brightness: f32,
    /// Brightness after the original controller adjustments.
    pub adjusted_brightness: f32,
    /// Current minimum supported brightness.
    pub brightness_minimum: f32,
    /// Current maximum supported brightness.
    pub brightness_maximum: f32,
    /// Original HIGH_BRIGHTNESS_MODE value.
    pub high_brightness_mode: i32,
    /// Threshold above which the high brightness range is used.
    pub high_brightness_transition_point: f32,
    /// Original BRIGHTNESS_MAX_REASON value.
    pub brightness_max_reason: i32,
}
impl BrightnessInfo {
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        Ok(Self { brightness: parcel.read()?, adjusted_brightness: parcel.read()?,
            brightness_minimum: parcel.read()?, brightness_maximum: parcel.read()?,
            high_brightness_mode: parcel.read()?, high_brightness_transition_point: parcel.read()?,
            brightness_max_reason: parcel.read()? })
    }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.brightness)?;
        parcel.write(&self.adjusted_brightness)?;
        parcel.write(&self.brightness_minimum)?;
        parcel.write(&self.brightness_maximum)?;
        parcel.write(&self.high_brightness_mode)?;
        parcel.write(&self.high_brightness_transition_point)?;
        parcel.write(&self.brightness_max_reason)
    }
}

// Same selected-class entry hooks as the existing AIDL generator. Only metadata lives here;
// transaction identity, tracing, observer, catch/finally policy and header failure handling stay
// in the one Framework Binder dispatch owner. No private scope/state or callback thread.
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        GET_DISPLAY_INFO => ("getDisplayInfo", "AIDL::java::IDisplayManager::getDisplayInfo::server"),
        GET_WIDE_COLOR_SPACE => ("getPreferredWideGamutColorSpaceId", "AIDL::java::IDisplayManager::getPreferredWideGamutColorSpaceId::server"),
        GET_OVERLAY_SUPPORT => ("getOverlaySupport", "AIDL::java::IDisplayManager::getOverlaySupport::server"),
        IS_UID_PRESENT => ("isUidPresentOnDisplay", "AIDL::java::IDisplayManager::isUidPresentOnDisplay::server"),
        GET_DISPLAY_IDS => ("getDisplayIds", "AIDL::java::IDisplayManager::getDisplayIds::server"),
        REGISTER_CALLBACK_WITH_EVENT_MASK => ("registerCallbackWithEventMask", "AIDL::java::IDisplayManager::registerCallbackWithEventMask::server"),
        GET_BRIGHTNESS_INFO => ("getBrightnessInfo", "AIDL::java::IDisplayManager::getBrightnessInfo::server"),
        GET_BRIGHTNESS => ("getBrightness", "AIDL::java::IDisplayManager::getBrightness::server"),
        SET_BRIGHTNESS => ("setBrightness", "AIDL::java::IDisplayManager::setBrightness::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.display.DisplayManagerService$BinderService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn callback_endpoint() -> Endpoint {
    Endpoint { binder_class: "android.hardware.display.DisplayManagerGlobal$DisplayManagerCallback",
        method_name: "onDisplayEvent", transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IDisplayManagerCallback::onDisplayEvent::server") }
}
extern "C" fn before_query_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
extern "C" fn before_callback_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    if code == FIRST_CALL_TRANSACTION {
        native_framework_binder_dispatch_client::preopen(callback_endpoint(), flags)
    } else { std::ptr::null_mut() }
}
fn configure_query(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_query_header);
}
fn configure_callback(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_callback_header);
}

/// Original Binder queries reached by ResourcesManager/DisplayManagerGlobal and Display access.
/// Display selection/access checks and identity clear/restore remain in the DMS implementation;
/// this transport must not infer them from an ID or implement them as constant answers.
pub trait NativeDisplayManager: Interface {
    /// Original brightness setting on the selected display-power controller.
    fn get_brightness(&self, display_id: i32) -> binder::Result<f32>;
    /// Original permission/validation/persistence remain in DMS, not in this transport.
    fn set_brightness(&self, display_id: i32, value: f32) -> binder::Result<()>;
    /// Original permission-checked, nullable BrightnessInfo query.
    fn get_brightness_info(&self, display_id: i32) -> binder::Result<Option<BrightnessInfo>>;
    /// Current DMS-selected display fields, including a genuinely absent/inaccessible display.
    fn get_display_info(&self, display_id: i32) -> binder::Result<Option<DisplayInfo>>;
    /// Original preferred wide-gamut ColorSpace ID; validation belongs to the Framework value.
    fn get_preferred_wide_gamut_color_space_id(&self) -> binder::Result<i32>;
    /// Retains the original DMS value during serialization; remote callers receive a new value.
    fn get_overlay_support(&self) -> binder::Result<Option<Arc<OverlayProperties>>>;
    /// Original owner-maintained display access UID set; not a caller permission inference.
    fn is_uid_present_on_display(&self, uid: i32, display_id: i32) -> binder::Result<bool>;
    /// Returns Mapper IDs visible to the original Binder caller, in display-ID order.
    fn get_display_ids(&self, include_disabled: bool) -> binder::Result<Vec<i32>>;
    /// Updates the original per-calling-PID callback record; zero mask is a valid update.
    fn register_callback_with_event_mask(&self, callback: Option<SpIBinder>, mask: i64) -> binder::Result<()>;
}

declare_binder_interface! {
    NativeDisplayManager["android.hardware.display.INativeDisplayManager"] {
        native: BnNativeDisplayManager(on_transact),
        proxy: BpNativeDisplayManager {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure_query,
    }
}

impl NativeDisplayManager for Binder<BnNativeDisplayManager> {
    fn get_brightness(&self, display_id: i32) -> binder::Result<f32> { self.0.get_brightness(display_id) }
    fn set_brightness(&self, display_id: i32, value: f32) -> binder::Result<()> {
        self.0.set_brightness(display_id, value)
    }
    fn get_brightness_info(&self, display_id: i32) -> binder::Result<Option<BrightnessInfo>> {
        self.0.get_brightness_info(display_id)
    }
    fn get_display_ids(&self, include_disabled: bool) -> binder::Result<Vec<i32>> {
        self.0.get_display_ids(include_disabled)
    }
    fn register_callback_with_event_mask(&self, callback: Option<SpIBinder>, mask: i64) -> binder::Result<()> {
        self.0.register_callback_with_event_mask(callback, mask)
    }
    fn is_uid_present_on_display(&self, uid: i32, display_id: i32) -> binder::Result<bool> {
        self.0.is_uid_present_on_display(uid, display_id)
    }
    fn get_display_info(&self, display_id: i32) -> binder::Result<Option<DisplayInfo>> {
        self.0.get_display_info(display_id)
    }
    fn get_preferred_wide_gamut_color_space_id(&self) -> binder::Result<i32> {
        self.0.get_preferred_wide_gamut_color_space_id()
    }
    fn get_overlay_support(&self) -> binder::Result<Option<Arc<OverlayProperties>>> {
        self.0.get_overlay_support()
    }
}

fn check_status(reply: &BorrowedParcel<'_>) -> binder::Result<()> {
    proxy::read_exception(reply)
}

// Original unversioned IDisplayManager has no Java default implementation. Its generated
// proxy deliberately continues to read the actual reply after transact=false; it does not
// manufacture the versioned-AIDL "Method ... is unimplemented" RemoteException.
impl NativeDisplayManager for BpNativeDisplayManager {
    fn get_brightness(&self, display_id: i32) -> binder::Result<f32> {
        let reply = proxy::transact(&self.binder, GET_BRIGHTNESS, 0, true,
            |mut data| data.write(&display_id))?.parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())?;
        reply.read::<f32>().map_err(Status::from)
    }
    fn set_brightness(&self, display_id: i32, value: f32) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, SET_BRIGHTNESS, 0, true,
            |mut data| { data.write(&display_id)?; data.write(&value) })?
            .parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())
    }
    fn get_brightness_info(&self, display_id: i32) -> binder::Result<Option<BrightnessInfo>> {
        let reply = proxy::transact(&self.binder, GET_BRIGHTNESS_INFO, 0, true,
            |mut data| data.write(&display_id))?.parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())?;
        if proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        Ok(Some(BrightnessInfo::read_from_parcel(reply.borrowed_ref())?))
    }
    fn get_display_ids(&self, include_disabled: bool) -> binder::Result<Vec<i32>> {
        let reply = proxy::transact(&self.binder, GET_DISPLAY_IDS, 0, true,
            |mut data| data.write(&include_disabled))?.parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())?;
        proxy::create_int_array(reply.borrowed_ref()).ok_or_else(|| StatusCode::BAD_VALUE.into())
    }
    fn register_callback_with_event_mask(&self, callback: Option<SpIBinder>, mask: i64) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, REGISTER_CALLBACK_WITH_EVENT_MASK, 0, true,
            |mut data| { data.write(&callback)?; data.write(&mask) })?
            .parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())
    }
    fn is_uid_present_on_display(&self, uid: i32, display_id: i32) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, IS_UID_PRESENT, 0, true, |mut data| {
            data.write(&uid)?; data.write(&display_id)
        })?.parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())?;
        Ok(proxy::read_int(reply.borrowed_ref()) != 0)
    }
    fn get_display_info(&self, display_id: i32) -> binder::Result<Option<DisplayInfo>> {
        let reply = proxy::transact(&self.binder, GET_DISPLAY_INFO, 0, true, |mut data| data.write(&display_id))?.parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())?;
        if proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        Ok(Some(DisplayInfo::read_from_parcel(reply.borrowed_ref())?))
    }

    fn get_preferred_wide_gamut_color_space_id(&self) -> binder::Result<i32> {
        let reply = proxy::transact(&self.binder, GET_WIDE_COLOR_SPACE, 0, true, |_| Ok(()))?.parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())?;
        Ok(proxy::read_int(reply.borrowed_ref()))
    }

    fn get_overlay_support(&self) -> binder::Result<Option<Arc<OverlayProperties>>> {
        let reply = proxy::transact(&self.binder, GET_OVERLAY_SUPPORT, 0, true, |_| Ok(()))?.parcel.expect("paired synchronous display reply");
        check_status(reply.borrowed_ref())?;
        if proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        // Outer typed-object presence is distinct from the original inner native-object marker.
        Ok(OverlayProperties::read_from_parcel(reply.borrowed_ref()).map(Arc::new))
    }
}

fn no_trailing_data(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if data.get_data_position() == data.get_data_size() { Ok(()) } else { Err(StatusCode::BAD_VALUE) }
}

fn on_transact(
    service: &dyn NativeDisplayManager, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        // Keep request decode errors distinct from service errors and reply-write failures,
        // as in the selected Framework AIDL stubs; finally must see the real parcel sizes.
        enum Request { Info(i32), WideColorSpace, Overlay, UidPresent(i32, i32),
            Ids(bool), Register(Option<SpIBinder>, i64), Brightness(i32), GetBrightness(i32),
            SetBrightness(i32, f32) }
        let decoded = (|| {
            let request = match code {
                GET_DISPLAY_INFO => Request::Info(data.read()?),
                GET_WIDE_COLOR_SPACE => Request::WideColorSpace,
                GET_OVERLAY_SUPPORT => Request::Overlay,
                IS_UID_PRESENT => Request::UidPresent(data.read()?, data.read()?),
                GET_DISPLAY_IDS => Request::Ids(data.read()?),
                REGISTER_CALLBACK_WITH_EVENT_MASK => Request::Register(data.read()?, data.read()?),
                GET_BRIGHTNESS_INFO => Request::Brightness(data.read()?),
                GET_BRIGHTNESS => Request::GetBrightness(data.read()?),
                SET_BRIGHTNESS => Request::SetBrightness(data.read()?, data.read()?),
                _ => unreachable!("selected DisplayManager endpoint"),
            };
            no_trailing_data(data)?;
            Ok(request)
        })();
        let request = match decoded {
            Ok(request) => request,
            Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
        };
        match request {
        Request::GetBrightness(id) => match service.get_brightness(id) {
            Err(original) => dispatch.recover_service_failure(&original, reply),
            Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) },
        },
        Request::SetBrightness(id, value) => match service.set_brightness(id, value) {
            Err(original) => dispatch.recover_service_failure(&original, reply),
            Ok(()) => reply.write(&Status::ok()),
        },
        Request::Brightness(display_id) => {
            match service.get_brightness_info(display_id) {
                Err(error) => dispatch.recover_service_failure(&error, reply),
                Ok(info) => {
                    reply.write(&Status::ok())?;
                    reply.write(&i32::from(info.is_some()))?;
                    if let Some(info) = info { info.write_to_parcel(reply)?; }
                    Ok(())
                }
            }
        }
        Request::Ids(include_disabled) => {
            match service.get_display_ids(include_disabled) {
                Err(error) => dispatch.recover_service_failure(&error, reply),
                Ok(ids) => { reply.write(&Status::ok())?; reply.write(&ids) },
            }
        }
        Request::Register(callback, mask) => {
            match service.register_callback_with_event_mask(callback, mask) {
                Err(error) => dispatch.recover_service_failure(&error, reply),
                Ok(()) => reply.write(&Status::ok()),
            }
        }
        Request::UidPresent(uid, display_id) => {
            match service.is_uid_present_on_display(uid, display_id) {
                Err(error) => dispatch.recover_service_failure(&error, reply),
                Ok(present) => { reply.write(&Status::ok())?; reply.write(&present) },
            }
        }
        Request::Info(display_id) => {
            match service.get_display_info(display_id) {
                Err(error) => dispatch.recover_service_failure(&error, reply),
                Ok(info) => {
                    reply.write(&Status::ok())?;
                    reply.write(&i32::from(info.is_some()))?;
                    if let Some(info) = info {
                        info.write_to_parcel(reply)?;
                    }
                    Ok(())
                }
            }
        }
        Request::WideColorSpace => {
            match service.get_preferred_wide_gamut_color_space_id() {
                Err(error) => dispatch.recover_service_failure(&error, reply),
                Ok(id) => { reply.write(&Status::ok())?; reply.write(&id) }
            }
        }
        Request::Overlay => {
            match service.get_overlay_support() {
                Err(error) => dispatch.recover_service_failure(&error, reply),
                Ok(properties) => {
                    reply.write(&Status::ok())?;
                    reply.write(&i32::from(properties.is_some()))?;
                    if let Some(properties) = properties {
                        let status = properties.write_to_parcel(reply);
                        if status != 0 {
                            // Use the shared Binder status boundary, not a success/null fallback.
                            return Err(Status::from(status).transaction_error());
                        }
                    }
                    Ok(())
                }
            }
        }
        }
    })();
    dispatch.finish(data, reply);
    result
}
