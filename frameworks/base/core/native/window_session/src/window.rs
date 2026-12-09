// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.view.IWindow on the original client Binder. The receiver remains
//! ViewRootImpl.W or WallpaperService.Engine's own BaseIWindow; this interface
//! owns no ViewRoot/Engine, Handler or visibility state.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION,
    FLAG_ONEWAY, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use crate::native_insets_source_control::ControlList;
use crate::native_insets_state::InsetsState;
use crate::native_ime_tracker_token::Token;
use std::sync::{Arc, Mutex};

const DESCRIPTOR: &str = "android.view.IWindow";
const RESIZED: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const INSETS_CONTROL_CHANGED: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const SHOW_INSETS: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const HIDE_INSETS: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const MOVED: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const DISPATCH_APP_VISIBILITY: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const DISPATCH_GET_NEW_SURFACE: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const CLOSE_SYSTEM_DIALOGS: TransactionCode = FIRST_CALL_TRANSACTION + 8;
const WALLPAPER_OFFSETS: TransactionCode = FIRST_CALL_TRANSACTION + 9;
const WALLPAPER_COMMAND: TransactionCode = FIRST_CALL_TRANSACTION + 10;
const UPDATE_POINTER_ICON: TransactionCode = FIRST_CALL_TRANSACTION + 12;
const DISPATCH_WINDOW_SHOWN: TransactionCode = FIRST_CALL_TRANSACTION + 13;

/// Original primitive arguments of IWindow.dispatchWallpaperOffsets.
pub struct WallpaperOffsetsRequest {
    /// Original x offset.
    pub x: f32,
    /// Original y offset.
    pub y: f32,
    /// Original x step.
    pub x_step: f32,
    /// Original y step.
    pub y_step: f32,
    /// Original zoom, without canonicalization during Parcel transport.
    pub zoom: f32,
    /// Original completion flag.
    pub sync: bool,
}
/// Original arguments of IWindow.dispatchWallpaperCommand, not an Engine's
/// queued WallpaperCommand object. Local extras keep the same Bundle.
pub struct WallpaperCommandRequest {
    /// Original nullable action.
    pub action: Option<Vec<u16>>,
    /// Original x coordinate.
    pub x: i32,
    /// Original y coordinate.
    pub y: i32,
    /// Original z coordinate.
    pub z: i32,
    /// Original nullable Bundle.
    pub extras: Option<native_bundle_object_client::Bundle>,
    /// Original completion flag.
    pub sync: bool,
}

/// The original IWindow.resized IN argument group, without copying its mutable
/// objects or changing AIDL order. Local calls transfer these same leases.
pub struct WindowResizeRequest {
    /// Original nullable ClientWindowFrames argument.
    pub frames: Option<Arc<Mutex<crate::native_client_window_frames::ClientWindowFrames>>>,
    /// Original reportDraw argument; W selects H5 instead of H4.
    pub report_draw: bool,
    /// Same nullable MergedConfiguration allocation.
    pub merged: Option<Arc<crate::native_configuration::MergedConfiguration>>,
    /// Same nullable InsetsState allocation.
    pub state: Option<Arc<Mutex<InsetsState>>>,
    /// Original forceRelayout argument.
    pub force_layout: bool,
    /// Original alwaysConsumeSystemBars argument.
    pub always_consume_system_bars: bool,
    /// Original destination displayId.
    pub display_id: i32,
    /// Original syncSeqId, not a recomputed sequence.
    pub sync_seq_id: i32,
    /// Original dragResizing argument.
    pub drag_resizing: bool,
}

/// Original same-object interface. Other AIDL methods are not admitted until
/// their argument types and actual ViewRoot receivers have been paired.
pub trait IWindow: Interface {
    /// Actual receiver Class name for the shared Binder catch/log boundary.
    /// This constructor fact is not a new lookup or an IWindow transaction.
    fn binder_class_name(&self) -> &'static str;
    /// Original inherited Object.toString on this actual IWindow allocation.
    /// The admitted W/BaseIWindow/Proxy classes do not override hashCode or
    /// toString. A local Binder forwards to its receiver, not its handle box.
    fn object_to_string_utf16(&self, original_binder: Option<&SpIBinder>)
        -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        if let Some(binder) = original_binder {
            // The real local Binder wrapper supplies its own base allocation.
            // W/BaseIWindow are also that IBinder, unlike an IInterface Proxy.
            return Ok(unsafe { native_binder_death::local_binder_default_object_to_string_utf16(
                binder, self.binder_class_name()) });
        }
        let class = self.binder_class_name();
        let mut hash = self as *const Self as *const () as usize as u32;
        let mut digits = [0_u16; 8];
        let mut begin = digits.len();
        loop {
            begin -= 1;
            let digit = (hash & 15) as u16;
            digits[begin] = if digit < 10 { u16::from(b'0') + digit }
                else { u16::from(b'a') + digit - 10 };
            hash >>= 4;
            if hash == 0 { break; }
        }
        let length = class.encode_utf16().count().checked_add(1 + digits.len() - begin)
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut text = Vec::new();
        text.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        text.extend(class.encode_utf16());
        text.push(u16::from(b'@'));
        text.extend_from_slice(&digits[begin..]);
        Ok(text)
    }
    /// Original oneway entrance-animation callback to non-Activity windows.
    fn dispatch_window_shown(&self) -> binder::Result<()>;
    /// Original oneway cursor update. BaseIWindow has an empty implementation.
    fn update_pointer_icon(&self, _x: f32, _y: f32) -> binder::Result<()> { Ok(()) }
    /// Original oneway tx10; local direct calls remain on the caller's thread.
    fn dispatch_wallpaper_offsets(&self, request: WallpaperOffsetsRequest) -> binder::Result<()>;
    /// Original oneway tx11, retaining the same local extras object.
    fn dispatch_wallpaper_command(&self, request: WallpaperCommandRequest) -> binder::Result<()>;
    /// Original nullable AIDL IN objects; local calls retain these same objects.
    fn resized(&self, request: WindowResizeRequest) -> binder::Result<()>;
    /// W translates coordinates on the calling thread before posting the same H23.
    fn moved(&self, new_x: i32, new_y: i32) -> binder::Result<()>;
    /// Direct calls retain the same mutable State and fixed-length Java array.
    /// The array is not the different Session OUT Array Parcelable wrapper.
    fn insets_control_changed(&self, state: Option<Arc<Mutex<InsetsState>>>,
        controls: Option<Arc<ControlList>>) -> binder::Result<()>;
    /// Policy requests retain the same nullable tracker token through W and H.
    fn show_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()>;
    /// Original hideInsets has the same token/oneway shape, not a boolean reply.
    fn hide_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()>;
    /// W forwards to the same nullable weak ViewRoot, without acquiring WMS state.
    fn dispatch_app_visibility(&self, visible: bool) -> binder::Result<()>;
    /// W queues the original MSG_DISPATCH_GET_NEW_SURFACE on that same Root H.
    fn dispatch_get_new_surface(&self) -> binder::Result<()>;
    /// Original oneway close request with its nullable String reason.
    fn close_system_dialogs(&self, reason: Option<Vec<u16>>) -> binder::Result<()>;
}
declare_binder_interface! {
    IWindow[DESCRIPTOR] {
        native: BnWindow(on_transact), proxy: BpWindow {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IWindow for Binder<BnWindow> {
    fn binder_class_name(&self) -> &'static str { self.0.binder_class_name() }
    fn object_to_string_utf16(&self, _original_binder: Option<&SpIBinder>)
        -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        self.0.object_to_string_utf16(Some(&self.as_binder()))
    }
    fn dispatch_window_shown(&self) -> binder::Result<()> { self.0.dispatch_window_shown() }
    fn update_pointer_icon(&self, x: f32, y: f32) -> binder::Result<()> { self.0.update_pointer_icon(x, y) }
    fn close_system_dialogs(&self, reason: Option<Vec<u16>>) -> binder::Result<()> {
        self.0.close_system_dialogs(reason)
    }
    fn dispatch_wallpaper_offsets(&self, request: WallpaperOffsetsRequest) -> binder::Result<()> {
        self.0.dispatch_wallpaper_offsets(request)
    }
    fn dispatch_wallpaper_command(&self, request: WallpaperCommandRequest) -> binder::Result<()> {
        self.0.dispatch_wallpaper_command(request)
    }
    fn resized(&self, request: WindowResizeRequest) -> binder::Result<()> {
        self.0.resized(request)
    }
    fn moved(&self, new_x: i32, new_y: i32) -> binder::Result<()> { self.0.moved(new_x, new_y) }
    fn insets_control_changed(&self, state: Option<Arc<Mutex<InsetsState>>>,
        controls: Option<Arc<ControlList>>) -> binder::Result<()> {
        self.0.insets_control_changed(state, controls)
    }
    fn show_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.0.show_insets(types, from_ime, token) }
    fn hide_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.0.hide_insets(types, from_ime, token) }
    fn dispatch_app_visibility(&self, visible: bool) -> binder::Result<()> {
        self.0.dispatch_app_visibility(visible)
    }
    fn dispatch_get_new_surface(&self) -> binder::Result<()> { self.0.dispatch_get_new_surface() }
}
/// Same native local W/BaseIWindow allocation only. This is not Stub.asInterface:
/// a descriptor-only match must not manufacture a Proxy for Object.toString.
pub fn original_local_window_object_to_string(binder:&SpIBinder)
    ->Option<Result<Vec<u16>,native_handler_runtime::CallbackFailure>>{
    let local:Binder<BnWindow>=binder.clone().try_into().ok()?;
    Some(local.object_to_string_utf16(Some(binder)))
}
impl IWindow for BpWindow {
    fn update_pointer_icon(&self, x: f32, y: f32) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), UPDATE_POINTER_ICON, FLAG_ONEWAY, false, |mut data| {
                native_binder_death::proxy::write_float(&mut data, x)?;
                native_binder_death::proxy::write_float(&mut data, y)
            })?;
        drop(reply);
        Ok(())
    }
    fn close_system_dialogs(&self, reason: Option<Vec<u16>>) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(), CLOSE_SYSTEM_DIALOGS, FLAG_ONEWAY, false,
            |mut data| native_binder_death::proxy::write_string16(&mut data, reason.as_deref()))?;
        drop(reply);
        Ok(())
    }
    fn binder_class_name(&self) -> &'static str { "android.view.IWindow$Stub$Proxy" }
    fn dispatch_window_shown(&self) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), DISPATCH_WINDOW_SHOWN,
            FLAG_ONEWAY, false, |_| Ok(()))?;
        drop(reply);
        Ok(())
    }
    fn dispatch_wallpaper_offsets(&self, request: WallpaperOffsetsRequest) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), WALLPAPER_OFFSETS, FLAG_ONEWAY, false, |mut data| {
                use native_binder_death::proxy::{write_float, write_int};
                write_float(&mut data, request.x)?; write_float(&mut data, request.y)?;
                write_float(&mut data, request.x_step)?; write_float(&mut data, request.y_step)?;
                write_float(&mut data, request.zoom)?; write_int(&mut data, i32::from(request.sync))
            })?;
        drop(reply); Ok(())
    }
    fn dispatch_wallpaper_command(&self, request: WallpaperCommandRequest) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), WALLPAPER_COMMAND, FLAG_ONEWAY, false, |mut data| {
                use native_binder_death::proxy::{write_string16, write_int};
                write_string16(&mut data, request.action.as_deref())?;
                write_int(&mut data, request.x)?; write_int(&mut data, request.y)?; write_int(&mut data, request.z)?;
                super::wallpaper::write_bundle(&mut data, request.extras.as_ref())?;
                write_int(&mut data, i32::from(request.sync))
            })?;
        drop(reply); Ok(())
    }
    fn resized(&self, request: WindowResizeRequest) -> binder::Result<()> {
        let WindowResizeRequest { frames, report_draw, merged, state, force_layout,
            always_consume_system_bars, display_id, sync_seq_id, drag_resizing } = request;
        use native_binder_death::proxy::write_int;
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(), RESIZED,
            FLAG_ONEWAY, false, |mut request| {
                write_int(&mut request, i32::from(frames.is_some()))?;
                if let Some(frames) = &frames {
                    frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .write_to_parcel(&mut request)?;
                }
                write_int(&mut request, i32::from(report_draw))?;
                write_int(&mut request, i32::from(merged.is_some()))?;
                if let Some(merged) = &merged {
                    merged.write_to_parcel(&mut request, 0)
                        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                }
                write_int(&mut request, i32::from(state.is_some()))?;
                if let Some(state) = &state {
                    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .write_to_parcel(&mut request, 0)
                        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                }
                write_int(&mut request, i32::from(force_layout))?;
                write_int(&mut request, i32::from(always_consume_system_bars))?;
                write_int(&mut request, display_id)?;
                write_int(&mut request, sync_seq_id)?;
                write_int(&mut request, i32::from(drag_resizing))
            })?;
        drop(reply);
        Ok(())
    }
    fn moved(&self, new_x: i32, new_y: i32) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(), MOVED,
            FLAG_ONEWAY, false, |mut request| {
                native_binder_death::proxy::write_int(&mut request, new_x)?;
                native_binder_death::proxy::write_int(&mut request, new_y)
            })?;
        drop(reply);
        Ok(())
    }
    fn insets_control_changed(&self, state: Option<Arc<Mutex<InsetsState>>>,
        controls: Option<Arc<ControlList>>) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            INSETS_CONTROL_CHANGED, FLAG_ONEWAY, false, |mut request| {
                native_binder_death::proxy::write_int(&mut request, i32::from(state.is_some()))?;
                if let Some(state) = &state {
                    // Only the State's original field serialization is under its
                    // short fields borrow. Never hold it over W or an APP callback.
                    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .write_to_parcel(&mut request, 0)
                        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                }
                ControlList::write_to_parcel(controls.as_deref(), &mut request)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)
            })?;
        drop(reply);
        Ok(())
    }
    fn show_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.send_insets(SHOW_INSETS, types, from_ime, token.as_deref()) }
    fn hide_insets(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.send_insets(HIDE_INSETS, types, from_ime, token.as_deref()) }
    fn dispatch_get_new_surface(&self) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            DISPATCH_GET_NEW_SURFACE, FLAG_ONEWAY, false, |_| Ok(()))?;
        drop(reply);
        Ok(())
    }
    fn dispatch_app_visibility(&self, visible: bool) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            DISPATCH_APP_VISIBILITY, FLAG_ONEWAY, false, |mut request| {
                native_binder_death::proxy::write_int(&mut request, i32::from(visible))
            })?;
        // Original unversioned Java oneway proxy does not inspect handled or read a reply.
        drop(reply);
        Ok(())
    }
}
impl BpWindow {
    fn send_insets(&self, code: TransactionCode, types: i32, from_ime: bool,
        token: Option<&Token>) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            code, FLAG_ONEWAY, false, |mut request| {
                native_binder_death::proxy::write_int(&mut request, types)?;
                native_binder_death::proxy::write_int(&mut request, i32::from(from_ime))?;
                crate::native_ime_tracker_token::write_typed(&mut request, token)
            })?;
        drop(reply);
        Ok(())
    }
}

/// The actual IWindow lease. Local-interface calls keep their original caller,
/// exception and synchronous W dispatch; remote calls use the original oneway IPC.
#[derive(Clone)]
pub struct WindowClient(Arc<Strong<dyn IWindow>>);
impl WindowClient {
    /// Original dispatch, preserving Status for WMS's RemoteException-only catch.
    pub fn dispatch_wallpaper_offsets_status(&self, request: WallpaperOffsetsRequest) -> binder::Result<()> {
        self.0.dispatch_wallpaper_offsets(request)
    }
    /// Same local/remote window identity and original nullable command arguments.
    pub fn dispatch_wallpaper_command_status(&self, request: WallpaperCommandRequest) -> binder::Result<()> {
        self.0.dispatch_wallpaper_command(request)
    }
    /// Same original native peer reissued from an allocating Window object's
    /// weak holder. The retained interface is not decoded through another
    /// Binder, and no extra IWindow identity is allocated here.
    pub fn from_interface(interface: Strong<dyn IWindow>) -> Self { Self(Arc::new(interface)) }
    /// Original weak Java/native-peer cache; external WMS references, not
    /// the resident Window class, retain the outward peer and enclosing root.
    pub fn downgrade(&self) -> binder::Weak<dyn IWindow> { Strong::downgrade(&self.0) }
    /// Publishes the actual W allocation, not a proxy for another Binder identity.
    pub fn new_binder(receiver: impl IWindow + 'static) -> Self {
        Self::from_interface(BnWindow::new_binder(receiver, binder::BinderFeatures::default()))
    }
    /// Original Stub.asInterface, with no eager descriptor transaction.
    pub fn from_binder(binder: SpIBinder) -> binder::Result<Self> {
        if !binder.is_remote() {
            if let Ok(local) = binder.clone().into_interface::<dyn IWindow>() {
                return Ok(Self::from_interface(local));
            }
        }
        Ok(Self::from_interface(Strong::new(Box::new(BpWindow::from_binder(binder)?))))
    }
    /// Same incoming IWindow object, read only at its original logging consumer.
    /// Clones share its actual allocation; no proxy is reissued for this read.
    pub fn object_to_string_utf16(&self)
        -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        self.0.object_to_string_utf16(None)
    }
    /// The original Binder key used by WMS's window map and InputMonitor.
    pub fn as_binder(&self) -> SpIBinder { self.0.as_binder() }
    /// Original local direct call or remote oneway reportResized endpoint.
    pub fn resized_status(&self, request: WindowResizeRequest) -> binder::Result<()> {
        self.0.resized(request)
    }
    /// Preserve the same RemoteException boundary as WindowState.handleWindowMovedIfNeeded.
    pub fn moved_status(&self, new_x: i32, new_y: i32) -> binder::Result<()> {
        self.0.moved(new_x, new_y)
    }
    /// Same local State/list identities; remote calls serialize original typed values.
    pub fn insets_control_changed_status(&self, state: Option<Arc<Mutex<InsetsState>>>,
        controls: Option<Arc<ControlList>>) -> binder::Result<()> {
        self.0.insets_control_changed(state, controls)
    }
    /// Original checked RemoteException boundary, with nullable tracking token.
    pub fn show_insets_status(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.0.show_insets(types, from_ime, token) }
    /// Original checked RemoteException boundary, with nullable tracking token.
    pub fn hide_insets_status(&self, types: i32, from_ime: bool, token: Option<Arc<Token>>)
        -> binder::Result<()> { self.0.hide_insets(types, from_ime, token) }
    /// Preserve Status for WindowState's checked-RemoteException-only catch.
    pub fn dispatch_app_visibility_status(&self, visible: bool) -> binder::Result<()> {
        self.0.dispatch_app_visibility(visible)
    }
    /// Same checked-RemoteException boundary for original surface recovery.
    pub fn dispatch_get_new_surface_status(&self) -> binder::Result<()> {
        self.0.dispatch_get_new_surface()
    }
    /// Retains the original local direct/oneway remote distinction.
    pub fn dispatch_window_shown_status(&self) -> binder::Result<()> { self.0.dispatch_window_shown() }
    /// Posts the original coordinates to this window's own ViewRoot.
    pub fn update_pointer_icon(&self, x: f32, y: f32) -> binder::Result<()> { self.0.update_pointer_icon(x, y) }
    /// The original same-object local call and checked oneway remote failure.
    pub fn close_system_dialogs(&self, reason: Option<Vec<u16>>) -> binder::Result<()> {
        self.0.close_system_dialogs(reason)
    }
}

fn endpoint(window: &dyn IWindow, code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        DISPATCH_WINDOW_SHOWN => ("dispatchWindowShown", "AIDL::java::IWindow::dispatchWindowShown::server"),
        UPDATE_POINTER_ICON => ("updatePointerIcon", "AIDL::java::IWindow::updatePointerIcon::server"),
        CLOSE_SYSTEM_DIALOGS => ("closeSystemDialogs", "AIDL::java::IWindow::closeSystemDialogs::server"),
        WALLPAPER_OFFSETS => ("dispatchWallpaperOffsets", "AIDL::java::IWindow::dispatchWallpaperOffsets::server"),
        WALLPAPER_COMMAND => ("dispatchWallpaperCommand", "AIDL::java::IWindow::dispatchWallpaperCommand::server"),
        RESIZED => ("resized", "AIDL::java::IWindow::resized::server"),
        MOVED => ("moved", "AIDL::java::IWindow::moved::server"),
        INSETS_CONTROL_CHANGED => ("insetsControlChanged",
            "AIDL::java::IWindow::insetsControlChanged::server"),
        SHOW_INSETS => ("showInsets", "AIDL::java::IWindow::showInsets::server"),
        HIDE_INSETS => ("hideInsets", "AIDL::java::IWindow::hideInsets::server"),
        DISPATCH_APP_VISIBILITY => ("dispatchAppVisibility",
            "AIDL::java::IWindow::dispatchAppVisibility::server"),
        DISPATCH_GET_NEW_SURFACE => ("dispatchGetNewSurface",
            "AIDL::java::IWindow::dispatchGetNewSurface::server"),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: window.binder_class_name(),
        method_name, transaction_code: code as i32, trace_name: Some(trace_name),
    })
}
fn on_transact(window: &dyn IWindow, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(window, code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        let enforce = || crate::native_parcel_owner::enforce_no_data_avail(data)
            .map_err(native_binder_failure_sdk::callback_failure_to_status);
        match code {
            DISPATCH_WINDOW_SHOWN => { enforce()?; window.dispatch_window_shown() }
            UPDATE_POINTER_ICON => {
                let x = native_binder_death::proxy::read_float(data);
                let y = native_binder_death::proxy::read_float(data);
                enforce()?;
                window.update_pointer_icon(x, y)
            }
            CLOSE_SYSTEM_DIALOGS => {
                let reason = native_binder_death::proxy::read_string16(data);
                enforce()?;
                window.close_system_dialogs(reason)
            }
            WALLPAPER_OFFSETS => {
                use native_binder_death::proxy::{read_float, read_int};
                let request = WallpaperOffsetsRequest { x: read_float(data), y: read_float(data),
                    x_step: read_float(data), y_step: read_float(data), zoom: read_float(data), sync: read_int(data) != 0 };
                enforce()?; window.dispatch_wallpaper_offsets(request)
            }
            WALLPAPER_COMMAND => {
                use native_binder_death::proxy::{read_string16, read_int};
                let action = read_string16(data); let x = read_int(data); let y = read_int(data); let z = read_int(data);
                let extras = super::wallpaper::read_bundle(data)?;
                let sync = read_int(data) != 0;
                enforce()?; window.dispatch_wallpaper_command(WallpaperCommandRequest { action, x, y, z, extras, sync })
            }
            RESIZED => {
                use native_binder_death::proxy::read_int;
                let frames = if read_int(data) == 0 { None } else {
                    let mut frames = crate::native_client_window_frames::ClientWindowFrames::default();
                    frames.read_from_parcel(data);
                    Some(Arc::new(Mutex::new(frames)))
                };
                let report_draw = read_int(data) != 0;
                let merged = if read_int(data) == 0 { None } else {
                    let merged = crate::native_configuration::MergedConfiguration::empty();
                    merged.read_from_parcel(data)
                        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                    Some(Arc::new(merged))
                };
                let state = if read_int(data) == 0 { None } else {
                    let mut state = InsetsState::new();
                    state.read_from_parcel(data)
                        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                    Some(Arc::new(Mutex::new(state)))
                };
                let force_layout = read_int(data) != 0;
                let always_consume_system_bars = read_int(data) != 0;
                let display_id = read_int(data);
                let sync_seq_id = read_int(data);
                let drag_resizing = read_int(data) != 0;
                enforce()?;
                window.resized(WindowResizeRequest { frames, report_draw, merged, state,
                    force_layout, always_consume_system_bars, display_id, sync_seq_id,
                    drag_resizing })
            }
            MOVED => {
                let x = native_binder_death::proxy::read_int(data);
                let y = native_binder_death::proxy::read_int(data);
                enforce()?;
                window.moved(x, y)
            }
            INSETS_CONTROL_CHANGED => {
                let state = if native_binder_death::proxy::read_int(data) == 0 { None }
                    else {
                        let mut state = InsetsState::new();
                        state.read_from_parcel(data)
                            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                        Some(Arc::new(Mutex::new(state)))
                    };
                let controls = ControlList::read_from_parcel(data)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                enforce()?;
                window.insets_control_changed(state, controls)
            }
            SHOW_INSETS | HIDE_INSETS => {
                let types = native_binder_death::proxy::read_int(data);
                let from_ime = native_binder_death::proxy::read_int(data) != 0;
                let token = crate::native_ime_tracker_token::read_typed(data)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                enforce()?;
                if code == SHOW_INSETS { window.show_insets(types, from_ime, token) }
                else { window.hide_insets(types, from_ime, token) }
            }
            DISPATCH_APP_VISIBILITY => {
                let visible = native_binder_death::proxy::read_int(data) != 0;
                enforce()?;
                window.dispatch_app_visibility(visible)
            }
            _ => { enforce()?; window.dispatch_get_new_surface() }
        }
    })();
    if let Err(error) = result {
        return super::recover_failure(&mut dispatch, error, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, context: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    if context.is_null() { return std::ptr::null_mut(); }
    // The object-context header hook borrows this exact class's NDK userdata, just
    // like Binder<BnWindow>::on_transact. ABBinder owns it throughout the call.
    let window = unsafe { &*context.cast::<BnWindow>() };
    endpoint(window.0.as_ref(), code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks_with_object_context(class, before_header);
}
