// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original IWindowSession add/remove endpoints. The Session remains WMS-owned;
//! this Framework interface has no window map, session factory, or cleanup queue.

#[cfg(not(native_framework_libcore))]
extern crate self as native_window_session_client;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_client_window_frames;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_insets_source_control;
#[cfg(not(native_framework_libcore))]
extern crate native_insets_state;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_on_back_invoked_callback_info;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_surface_control_client;
#[cfg(not(native_framework_libcore))]
extern crate native_window_manager_layout_params;

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy,
    FLAG_ONEWAY, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_on_back_invoked_callback_info::OnBackInvokedCallbackInfo;
use std::sync::Arc;
use std::sync::Mutex;
mod callback;
pub use callback::{IWindowSessionCallback, WindowSessionCallback};
mod callback_declared;
pub use callback_declared::DeclaredCallback;
mod window;
pub use window::{IWindow, WindowClient, WindowResizeRequest, WallpaperOffsetsRequest, WallpaperCommandRequest};
pub use window::original_local_window_object_to_string;
mod add;
pub use add::{AddWindowRequest, AddWindowOutputs, AddWindowOutputsWithoutInput};
mod relayout;
pub use relayout::{RelayoutWindowRequest, RelayoutWindowOutputs};
mod window_reports;
pub use window_reports::{KeepClearRectList, KeepClearRect};
mod wallpaper;
mod insets;
pub use insets::SetInsetsRequest;

const DESCRIPTOR: &str = "android.view.IWindowSession";
const REMOVE: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const OUT_OF_MEMORY: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const PERFORM_HAPTIC_FEEDBACK: TransactionCode = FIRST_CALL_TRANSACTION + 9;
const PERFORM_HAPTIC_FEEDBACK_ASYNC: TransactionCode = FIRST_CALL_TRANSACTION + 10;
const POKE_DRAW_LOCK: TransactionCode = FIRST_CALL_TRANSACTION + 26;
// Original API-34 AIDL method 32; omitted methods keep their original transaction slots.
const UPDATE_REQUESTED_VISIBLE_TYPES: TransactionCode = FIRST_CALL_TRANSACTION + 31;
const SET_ON_BACK_INVOKED_CALLBACK_INFO: TransactionCode = FIRST_CALL_TRANSACTION + 38;
const CANCEL_DRAW: TransactionCode = FIRST_CALL_TRANSACTION + 40;

/// Original same-session AIDL interface. Unpaired methods remain unknown transactions,
/// not successful substitutes for actual Session.addWindow or relayout.
pub trait IWindowSession: Interface {
    /// Original synchronous Session gesture-feedback call.
    fn perform_haptic_feedback(&self, effect: i32, always: bool) -> binder::Result<bool>;
    /// Same Session feedback body, local direct and remote one-way.
    fn perform_haptic_feedback_async(&self, effect: i32, always: bool) -> binder::Result<()>;
    /// Original synchronous tx23; local calls preserve the same Bundle and Session.
    fn send_wallpaper_command(&self, window: Option<SpIBinder>, request: WallpaperCommandRequest)
        -> binder::Result<Option<native_bundle_object_client::Bundle>>;
    /// Original oneway tx19; local calls preserve the same Session identity.
    fn set_wallpaper_zoom_out(&self, window: Option<SpIBinder>, zoom: f32) -> binder::Result<()>;
    /// Original oneway tx18; a local interface remains a synchronous direct call.
    fn set_wallpaper_position(&self, window: Option<SpIBinder>, x: f32, y: f32,
        x_step: f32, y_step: f32) -> binder::Result<()>;
    /// Original oneway tx8. Local invocation retains the same Region object.
    fn set_insets(&self, request: &SetInsetsRequest) -> binder::Result<()>;
    /// Original tx20, same nullable window token and calling identity.
    fn set_should_zoom_out_wallpaper(&self, window: Option<SpIBinder>, zoom: bool) -> binder::Result<()>;
    /// Original tx21 completion on the same Session; local call is synchronous.
    fn wallpaper_offsets_complete(&self, window: Option<SpIBinder>) -> binder::Result<()>;
    /// Original tx24, retaining the same nullable Bundle on a local invocation.
    fn wallpaper_command_complete(&self, window: Option<SpIBinder>, result: Option<native_bundle_object_client::Bundle>) -> binder::Result<()>;
    /// Original synchronous outOfMemory request for the same nullable window.
    fn out_of_memory(&self, window: Option<SpIBinder>) -> binder::Result<bool>;
    /// Original synchronous cancelDraw request for the same nullable window.
    fn cancel_draw(&self, window: Option<SpIBinder>) -> binder::Result<bool>;
    /// Original oneway tx9, preserving local same Transaction/native owner.
    fn finish_drawing(&self, window: Option<SpIBinder>,
        transaction: Option<Arc<Mutex<crate::native_surface_control_client::Transaction>>>, seq: i32) -> binder::Result<()>;
    /// Original oneway tx33; only remote Binder copies nullable List/Rect objects.
    fn report_system_gesture_exclusion_changed(&self, window: Option<SpIBinder>,
        rects: Option<KeepClearRectList>) -> binder::Result<()>;
    /// Original oneway tx34, preserving nullable List/Rect values and local aliases.
    fn report_keep_clear_areas_changed(&self, window: Option<SpIBinder>,
        restricted: Option<KeepClearRectList>, unrestricted: Option<KeepClearRectList>) -> binder::Result<()>;
    /// Same Session derives the user from its own captured uid, not Binder's current uid.
    fn add_to_display(&self, request: &AddWindowRequest, output: &mut AddWindowOutputs<'_>)
        -> binder::Result<i32>;
    /// Same WMS receives the explicitly supplied original userId.
    fn add_to_display_as_user(&self, request: &AddWindowRequest, user_id: i32,
        output: &mut AddWindowOutputs<'_>) -> binder::Result<i32>;
    /// Same Session supplies its original dummy controls and default visible types.
    fn add_to_display_without_input_channel(&self, request: &AddWindowRequest,
        output: &mut AddWindowOutputsWithoutInput<'_>) -> binder::Result<i32>;
    /// Original tx5, preserving local OUT mutations even when the body throws.
    fn relayout(&self, request: &RelayoutWindowRequest, output: &mut RelayoutWindowOutputs<'_>)
        -> binder::Result<i32>;
    /// Original tx6, same IN arguments, local direct and remote oneway, no OUTs.
    fn relayout_async(&self, request: &RelayoutWindowRequest) -> binder::Result<()>;
    /// The original nullable IWindow Binder, with the current calling identity unchanged.
    fn remove(&self, window: Option<SpIBinder>) -> binder::Result<()>;
    /// Original synchronous tx27, accepting the original nullable IBinder token.
    fn poke_draw_lock(&self, window: Option<SpIBinder>) -> binder::Result<()>;
    /// Same Session's original Insets policy notification, locally synchronous and
    /// remotely oneway. The caller supplies the exact IWindow and raw type mask.
    fn update_requested_visible_types(&self, window: Option<SpIBinder>, types: i32)
        -> binder::Result<()>;
    /// Original tx39: same nullable window/callback-info, local direct and remote oneway.
    fn set_on_back_invoked_callback_info(&self, window: Option<SpIBinder>,
        callback_info: Option<Arc<OnBackInvokedCallbackInfo>>) -> binder::Result<()>;
    /// Original Session.onTransact RuntimeException catch, before Binder's outer
    /// exception encoding. It is not called by a direct local-interface remove.
    fn on_transact_exception(&self, error: &binder::Status) -> binder::Result<()>;
}
declare_binder_interface! {
    IWindowSession[DESCRIPTOR] {
        native: BnWindowSession(on_transact), proxy: BpWindowSession {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IWindowSession for Binder<BnWindowSession> {
    fn perform_haptic_feedback(&self, effect: i32, always: bool) -> binder::Result<bool> {
        self.0.perform_haptic_feedback(effect, always)
    }
    fn perform_haptic_feedback_async(&self, effect: i32, always: bool) -> binder::Result<()> {
        self.0.perform_haptic_feedback_async(effect, always)
    }
    fn send_wallpaper_command(&self, window: Option<SpIBinder>, request: WallpaperCommandRequest)
        -> binder::Result<Option<native_bundle_object_client::Bundle>> { self.0.send_wallpaper_command(window, request) }
    fn set_wallpaper_zoom_out(&self, window: Option<SpIBinder>, zoom: f32) -> binder::Result<()> {
        self.0.set_wallpaper_zoom_out(window, zoom)
    }
    fn set_wallpaper_position(&self, window: Option<SpIBinder>, x: f32, y: f32,
        x_step: f32, y_step: f32) -> binder::Result<()> {
        self.0.set_wallpaper_position(window, x, y, x_step, y_step)
    }
    fn set_insets(&self, request: &SetInsetsRequest) -> binder::Result<()> {
        self.0.set_insets(request)
    }
    fn set_should_zoom_out_wallpaper(&self, window: Option<SpIBinder>, zoom: bool) -> binder::Result<()> {
        self.0.set_should_zoom_out_wallpaper(window, zoom)
    }
    fn wallpaper_offsets_complete(&self, window: Option<SpIBinder>) -> binder::Result<()> { self.0.wallpaper_offsets_complete(window) }
    fn wallpaper_command_complete(&self, window: Option<SpIBinder>, result: Option<native_bundle_object_client::Bundle>) -> binder::Result<()> {
        self.0.wallpaper_command_complete(window, result)
    }
    fn report_system_gesture_exclusion_changed(&self, window: Option<SpIBinder>,
        rects: Option<KeepClearRectList>) -> binder::Result<()> {
        self.0.report_system_gesture_exclusion_changed(window, rects)
    }
    fn out_of_memory(&self, window: Option<SpIBinder>) -> binder::Result<bool> { self.0.out_of_memory(window) }
    fn cancel_draw(&self, window: Option<SpIBinder>) -> binder::Result<bool> { self.0.cancel_draw(window) }
    fn finish_drawing(&self, window: Option<SpIBinder>,
        transaction: Option<Arc<Mutex<crate::native_surface_control_client::Transaction>>>, seq: i32) -> binder::Result<()> {
        self.0.finish_drawing(window, transaction, seq)
    }
    fn report_keep_clear_areas_changed(&self, window: Option<SpIBinder>,
        restricted: Option<KeepClearRectList>, unrestricted: Option<KeepClearRectList>) -> binder::Result<()> {
        self.0.report_keep_clear_areas_changed(window, restricted, unrestricted)
    }
    fn add_to_display(&self, request: &AddWindowRequest, output: &mut AddWindowOutputs<'_>)
        -> binder::Result<i32> { self.0.add_to_display(request, output) }
    fn add_to_display_as_user(&self, request: &AddWindowRequest, user_id: i32,
        output: &mut AddWindowOutputs<'_>) -> binder::Result<i32> {
        self.0.add_to_display_as_user(request, user_id, output)
    }
    fn add_to_display_without_input_channel(&self, request: &AddWindowRequest,
        output: &mut AddWindowOutputsWithoutInput<'_>) -> binder::Result<i32> {
        self.0.add_to_display_without_input_channel(request, output)
    }
    fn remove(&self, window: Option<SpIBinder>) -> binder::Result<()> {
        self.0.remove(window)
    }
    fn poke_draw_lock(&self, window: Option<SpIBinder>) -> binder::Result<()> {
        self.0.poke_draw_lock(window)
    }
    fn relayout(&self, request: &RelayoutWindowRequest, output: &mut RelayoutWindowOutputs<'_>)
        -> binder::Result<i32> { self.0.relayout(request, output) }
    fn relayout_async(&self, request: &RelayoutWindowRequest) -> binder::Result<()> {
        self.0.relayout_async(request)
    }
    fn update_requested_visible_types(&self, window: Option<SpIBinder>, types: i32)
        -> binder::Result<()> { self.0.update_requested_visible_types(window, types) }
    fn set_on_back_invoked_callback_info(&self, window: Option<SpIBinder>,
        callback_info: Option<Arc<OnBackInvokedCallbackInfo>>) -> binder::Result<()> {
        self.0.set_on_back_invoked_callback_info(window, callback_info)
    }
    fn on_transact_exception(&self, error: &binder::Status) -> binder::Result<()> {
        self.0.on_transact_exception(error)
    }
}
impl IWindowSession for BpWindowSession {
    fn perform_haptic_feedback(&self, effect: i32, always: bool) -> binder::Result<bool> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(), PERFORM_HAPTIC_FEEDBACK, 0, true, |mut data| {
                native_binder_death::proxy::write_int(&mut data, effect)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(always))
            })?.parcel.expect("synchronous Session.performHapticFeedback reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
    }
    fn perform_haptic_feedback_async(&self, effect: i32, always: bool) -> binder::Result<()> {
        native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(), PERFORM_HAPTIC_FEEDBACK_ASYNC,
            FLAG_ONEWAY, false, |mut data| {
                native_binder_death::proxy::write_int(&mut data, effect)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(always))
            })?;
        Ok(())
    }
    fn send_wallpaper_command(&self, window: Option<SpIBinder>, request: WallpaperCommandRequest)
        -> binder::Result<Option<native_bundle_object_client::Bundle>> { wallpaper::remote_command(&self.binder, window.as_ref(), &request) }
    fn set_wallpaper_zoom_out(&self, window: Option<SpIBinder>, zoom: f32) -> binder::Result<()> {
        wallpaper::remote_zoom(&self.binder, window.as_ref(), zoom)
    }
    fn set_wallpaper_position(&self, window: Option<SpIBinder>, x: f32, y: f32,
        x_step: f32, y_step: f32) -> binder::Result<()> {
        wallpaper::remote_position(&self.binder, window.as_ref(), x, y, x_step, y_step)
    }
    fn set_insets(&self, request: &SetInsetsRequest) -> binder::Result<()> {
        insets::remote(&self.binder, request)
    }
    fn set_should_zoom_out_wallpaper(&self, window: Option<SpIBinder>, zoom: bool) -> binder::Result<()> {
        wallpaper::remote(&self.binder, wallpaper::SET_SHOULD_ZOOM, window.as_ref(), zoom, None)
    }
    fn wallpaper_offsets_complete(&self, window: Option<SpIBinder>) -> binder::Result<()> {
        wallpaper::remote(&self.binder, wallpaper::OFFSETS_COMPLETE, window.as_ref(), false, None)
    }
    fn wallpaper_command_complete(&self, window: Option<SpIBinder>, result: Option<native_bundle_object_client::Bundle>) -> binder::Result<()> {
        wallpaper::remote(&self.binder, wallpaper::COMMAND_COMPLETE, window.as_ref(), false, result.as_ref())
    }
    fn report_system_gesture_exclusion_changed(&self, window: Option<SpIBinder>,
        rects: Option<KeepClearRectList>) -> binder::Result<()> {
        window_reports::remote_system_gesture_exclusion(&self.binder, window.as_ref(), rects.as_ref())
    }
    fn out_of_memory(&self, window: Option<SpIBinder>) -> binder::Result<bool> {
        remote_window_boolean(&self.binder, OUT_OF_MEMORY, window.as_ref())
    }
    fn cancel_draw(&self, window: Option<SpIBinder>) -> binder::Result<bool> {
        remote_window_boolean(&self.binder, CANCEL_DRAW, window.as_ref())
    }
    fn finish_drawing(&self, window: Option<SpIBinder>,
        transaction: Option<Arc<Mutex<crate::native_surface_control_client::Transaction>>>, seq: i32) -> binder::Result<()> {
        window_reports::remote_finish_drawing(&self.binder, window.as_ref(), transaction.as_ref(), seq)
    }
    fn report_keep_clear_areas_changed(&self, window: Option<SpIBinder>,
        restricted: Option<KeepClearRectList>, unrestricted: Option<KeepClearRectList>) -> binder::Result<()> {
        window_reports::remote_keep_clear(&self.binder, window.as_ref(), restricted.as_ref(), unrestricted.as_ref())
    }
    fn relayout(&self, request: &RelayoutWindowRequest, output: &mut RelayoutWindowOutputs<'_>)
        -> binder::Result<i32> { relayout::remote_relayout(&self.binder, request, output) }
    fn relayout_async(&self, request: &RelayoutWindowRequest) -> binder::Result<()> {
        relayout::remote_relayout_async(&self.binder, request)
    }
    fn add_to_display(&self, request: &AddWindowRequest, output: &mut AddWindowOutputs<'_>)
        -> binder::Result<i32> { add::remote_add(&self.binder, request, None, output) }
    fn add_to_display_as_user(&self, request: &AddWindowRequest, user_id: i32,
        output: &mut AddWindowOutputs<'_>) -> binder::Result<i32> {
        add::remote_add(&self.binder, request, Some(user_id), output)
    }
    fn add_to_display_without_input_channel(&self, request: &AddWindowRequest,
        output: &mut AddWindowOutputsWithoutInput<'_>) -> binder::Result<i32> {
        add::remote_without_input(&self.binder, request, output)
    }
    fn remove(&self, window: Option<SpIBinder>) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor(
            &self.binder, &DESCRIPTOR.to_utf16_vec(), REMOVE, 0, true,
            |mut request| request.write(&window))?.parcel.expect("synchronous Session.remove reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
    }
    fn poke_draw_lock(&self, window: Option<SpIBinder>) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            POKE_DRAW_LOCK, 0, true, |mut request|
                native_binder_death::proxy::write_strong_binder(&mut request, window.as_ref()))?
            .parcel.expect("synchronous Session.pokeDrawLock reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
    }
    fn update_requested_visible_types(&self, window: Option<SpIBinder>, types: i32)
        -> binder::Result<()> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            UPDATE_REQUESTED_VISIBLE_TYPES, FLAG_ONEWAY, false, |mut request| {
                native_binder_death::proxy::write_strong_binder(&mut request, window.as_ref())?;
                native_binder_death::proxy::write_int(&mut request, types)
            })?;
        // The unversioned original oneway Proxy neither reads an exception reply
        // nor turns the native driver's handled result into a new Android error.
        drop(result);
        Ok(())
    }
    fn on_transact_exception(&self, _: &binder::Status) -> binder::Result<()> {
        // This is a server-class override, never a remote IWindowSession transaction.
        Err(StatusCode::INVALID_OPERATION.into())
    }
    fn set_on_back_invoked_callback_info(&self, window: Option<SpIBinder>,
        callback_info: Option<Arc<OnBackInvokedCallbackInfo>>) -> binder::Result<()> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            SET_ON_BACK_INVOKED_CALLBACK_INFO, FLAG_ONEWAY, false, |mut request| {
                native_binder_death::proxy::write_strong_binder(&mut request, window.as_ref())?;
                native_binder_death::proxy::write_int(&mut request,
                    i32::from(callback_info.is_some()))?;
                if let Some(info) = &callback_info {
                    info.write_to_parcel(&mut request)
                        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                }
                Ok(())
            })?;
        drop(result);
        Ok(())
    }
}

/// Same cached session interface obtained by the original openSession producer.
/// This class never constructs a Session or queries another service on cleanup.
#[derive(Clone)]
pub struct WindowSession(Strong<dyn IWindowSession>);
impl WindowSession {
    /// Same Session and owned Status for the ViewRoot RemoteException catch.
    pub fn perform_haptic_feedback_async(&self, effect: i32, always: bool) -> binder::Result<()> {
        self.0.perform_haptic_feedback_async(effect, always)
    }
    /// Original wallpaper zoom request on this same session, preserving its Binder Status.
    pub fn set_wallpaper_zoom_out_status(&self, window: Option<&SpIBinder>, zoom: f32) -> binder::Result<()> {
        self.0.set_wallpaper_zoom_out(window.cloned(), zoom)
    }
    /// Original setInsets Status, for ViewRoot's RemoteException-only catch.
    pub fn set_insets_status(&self, window: Option<&SpIBinder>, mode: i32,
        content: Option<crate::native_rect::Rect>, visible: Option<crate::native_rect::Rect>,
        region: Option<Arc<Mutex<crate::native_graphics_region_client::Region>>>) -> binder::Result<()> {
        self.0.set_insets(&SetInsetsRequest { window: window.cloned(),
            touchable_insets: mode, content_insets: content, visible_insets: visible,
            touchable_region: region })
    }
    /// Original oneway tx20, with local direct-call Throwable behavior unchanged.
    pub fn set_should_zoom_out_wallpaper_status(&self, window: Option<&SpIBinder>, zoom: bool) -> binder::Result<()> {
        self.0.set_should_zoom_out_wallpaper(window.cloned(), zoom)
    }
    /// Original wallpaper position/step request, preserving the same nullable window and Status.
    pub fn set_wallpaper_position_status(&self, window: Option<&SpIBinder>, x: f32, y: f32,
        x_step: f32, y_step: f32) -> binder::Result<()> {
        self.0.set_wallpaper_position(window.cloned(), x, y, x_step, y_step)
    }
    /// Original offsets completion, preserving Status for Remote-only catches.
    pub fn wallpaper_offsets_complete_status(&self, window: Option<&SpIBinder>) -> binder::Result<()> {
        self.0.wallpaper_offsets_complete(window.cloned())
    }
    /// Original command completion, with same local Bundle identity.
    pub fn send_wallpaper_command_status(&self, window: Option<&SpIBinder>, request: WallpaperCommandRequest)
        -> binder::Result<Option<native_bundle_object_client::Bundle>> {
        self.0.send_wallpaper_command(window.cloned(), request)
    }
    /// Original command completion, preserving the same local Bundle.
    pub fn wallpaper_command_complete_status(&self, window: Option<&SpIBinder>, result: Option<native_bundle_object_client::Bundle>) -> binder::Result<()> {
        self.0.wallpaper_command_complete(window.cloned(), result)
    }
    /// Same original Window Session, preserving its local nullable List/Rect aliases.
    pub fn report_system_gesture_exclusion_changed_status(&self, window: Option<&SpIBinder>,
        rects: Option<KeepClearRectList>) -> binder::Result<()> {
        self.0.report_system_gesture_exclusion_changed(window.cloned(), rects)
    }
    /// Calls the original synchronous outOfMemory transaction and preserves its Binder Status.
    pub fn out_of_memory_status(&self, window: Option<&SpIBinder>) -> binder::Result<bool> {
        self.0.out_of_memory(window.cloned())
    }
    /// Calls the original synchronous cancelDraw transaction and preserves its Binder Status.
    pub fn cancel_draw_status(&self, window: Option<&SpIBinder>) -> binder::Result<bool> {
        self.0.cancel_draw(window.cloned())
    }
    /// Same original tx9 Status for Root's RemoteException-only death catch.
    pub fn finish_drawing_status(&self, window: Option<&SpIBinder>,
        transaction: Option<Arc<Mutex<crate::native_surface_control_client::Transaction>>>, seq: i32) -> binder::Result<()> {
        self.0.finish_drawing(window.cloned(), transaction, seq)
    }
    /// Same original tx34 Status for Root's rethrowFromSystemServer branch.
    pub fn report_keep_clear_areas_changed_status(&self, window: Option<&SpIBinder>,
        restricted: Option<KeepClearRectList>, unrestricted: Option<KeepClearRectList>) -> binder::Result<()> {
        self.0.report_keep_clear_areas_changed(window.cloned(), restricted, unrestricted)
    }
    /// Original Stub.asInterface: use the actual local Session directly when present;
    /// a remote Binder creates only its proxy, without an eager descriptor IPC.
    pub fn from_binder(binder: SpIBinder) -> binder::Result<Self> {
        if !binder.is_remote() {
            if let Ok(local) = binder.clone().into_interface::<dyn IWindowSession>() {
                return Ok(Self(local));
            }
        }
        let proxy = BpWindowSession::from_binder(binder)?;
        Ok(Self(Strong::new(Box::new(proxy))))
    }

    /// Borrows this exact original session Binder for identity-bearing consumers.
    pub fn as_binder(&self) -> SpIBinder { self.0.as_binder() }

    /// Original local or remote add, preserving the actual Status and mutable outputs.
    pub fn add_to_display_status(&self, request: &AddWindowRequest,
        output: &mut AddWindowOutputs<'_>) -> binder::Result<i32> {
        self.0.add_to_display(request, output)
    }
    /// Root's original addToDisplayAsUser, before its checked/runtime-only catch.
    pub fn add_to_display_as_user_status(&self, request: &AddWindowRequest, user_id: i32,
        output: &mut AddWindowOutputs<'_>) -> binder::Result<i32> {
        self.0.add_to_display_as_user(request, user_id, output)
    }
    /// Original no-input-channel Session entry; no client-side dummy policy state.
    pub fn add_to_display_without_input_channel_status(&self, request: &AddWindowRequest,
        output: &mut AddWindowOutputsWithoutInput<'_>) -> binder::Result<i32> {
        self.0.add_to_display_without_input_channel(request, output)
    }
    /// Original synchronous relayout. Its local Status/Throwable carrier and
    /// OUT prefixes remain available to Root's exact Remote/Runtime catch.
    pub fn relayout_status(&self, request: &RelayoutWindowRequest,
        output: &mut RelayoutWindowOutputs<'_>) -> binder::Result<i32> {
        self.0.relayout(request, output)
    }
    /// Same original relayoutAsync call. There is no synthetic exception reply
    /// or flattened OUT success on the remotely oneway path.
    pub fn relayout_async_status(&self, request: &RelayoutWindowRequest) -> binder::Result<()> {
        self.0.relayout_async(request)
    }

    /// Preserve Status and its original local Throwable for ViewRoot's
    /// RemoteException-only catch. A RuntimeException reply is not ignored.
    pub fn remove_status(&self, window: Option<&SpIBinder>) -> binder::Result<()> {
        self.0.remove(window.cloned())
    }
    /// Keep the same Status/Throwable for Root's original RemoteException-only
    /// catch. Local unchecked failure remains synchronous and is not ignored.
    pub fn poke_draw_lock_status(&self, window: Option<&SpIBinder>) -> binder::Result<()> {
        self.0.poke_draw_lock(window.cloned())
    }

    /// Same call for typed Framework consumers not handling RemoteException themselves.
    pub fn remove(&self, window: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        self.remove_status(window).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    /// ViewRootInsetsControllerHost catches only the original RemoteException.
    /// Keep the Status/Throwable available to that owner; a local unchecked failure
    /// remains synchronous instead of acquiring Binder ingress catch behavior.
    pub fn update_requested_visible_types_status(&self, window: Option<&SpIBinder>, types: i32)
        -> binder::Result<()> {
        self.0.update_requested_visible_types(window.cloned(), types)
    }
    /// Original Window dispatcher handles only RemoteException. Keep the original
    /// local/remote Status carrier, same callback-info allocation and Binder identity.
    pub fn set_on_back_invoked_callback_info_status(&self, window: Option<&SpIBinder>,
        callback_info: Option<Arc<OnBackInvokedCallbackInfo>>) -> binder::Result<()> {
        self.0.set_on_back_invoked_callback_info(window.cloned(), callback_info)
    }
}

fn remote_window_boolean(binder: &SpIBinder, code: TransactionCode, window: Option<&SpIBinder>)
    -> binder::Result<bool> {
    let reply = native_binder_death::proxy::transact_with_descriptor_typed(binder,
        &DESCRIPTOR.to_utf16_vec(), code, 0, true, |mut request|
            native_binder_death::proxy::write_strong_binder(&mut request, window))?
        .parcel.expect("synchronous original IWindowSession Boolean reply");
    crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())?;
    Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let method_name = match code {
        insets::SET_INSETS => "setInsets",
        wallpaper::SET_SHOULD_ZOOM => "setShouldZoomOutWallpaper",
        wallpaper::SET_POSITION => "setWallpaperPosition",
        wallpaper::SET_ZOOM => "setWallpaperZoomOut",
        wallpaper::OFFSETS_COMPLETE => "wallpaperOffsetsComplete",
        wallpaper::COMMAND_COMPLETE => "wallpaperCommandComplete",
        wallpaper::COMMAND => "sendWallpaperCommand",
        window_reports::FINISH_DRAWING => "finishDrawing",
        window_reports::REPORT_SYSTEM_GESTURE_EXCLUSION => "reportSystemGestureExclusionChanged",
        window_reports::REPORT_KEEP_CLEAR => "reportKeepClearAreasChanged",
        add::ADD => "addToDisplay",
        add::ADD_AS_USER => "addToDisplayAsUser",
        add::ADD_WITHOUT_INPUT => "addToDisplayWithoutInputChannel",
        relayout::RELAYOUT => "relayout",
        relayout::RELAYOUT_ASYNC => "relayoutAsync",
        REMOVE => "remove",
        OUT_OF_MEMORY => "outOfMemory",
        PERFORM_HAPTIC_FEEDBACK => "performHapticFeedback",
        PERFORM_HAPTIC_FEEDBACK_ASYNC => "performHapticFeedbackAsync",
        CANCEL_DRAW => "cancelDraw",
        POKE_DRAW_LOCK => "pokeDrawLock",
        UPDATE_REQUESTED_VISIBLE_TYPES => "updateRequestedVisibleTypes",
        SET_ON_BACK_INVOKED_CALLBACK_INFO => "setOnBackInvokedCallbackInfo",
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.wm.Session",
        method_name,
        transaction_code: code as i32,
        trace_name: Some(match code {
            insets::SET_INSETS => "AIDL::java::IWindowSession::setInsets::server",
            wallpaper::SET_SHOULD_ZOOM => "AIDL::java::IWindowSession::setShouldZoomOutWallpaper::server",
            wallpaper::SET_POSITION => "AIDL::java::IWindowSession::setWallpaperPosition::server",
            wallpaper::SET_ZOOM => "AIDL::java::IWindowSession::setWallpaperZoomOut::server",
            wallpaper::OFFSETS_COMPLETE => "AIDL::java::IWindowSession::wallpaperOffsetsComplete::server",
            wallpaper::COMMAND_COMPLETE => "AIDL::java::IWindowSession::wallpaperCommandComplete::server",
            wallpaper::COMMAND => "AIDL::java::IWindowSession::sendWallpaperCommand::server",
            window_reports::FINISH_DRAWING => "AIDL::java::IWindowSession::finishDrawing::server",
            window_reports::REPORT_SYSTEM_GESTURE_EXCLUSION => "AIDL::java::IWindowSession::reportSystemGestureExclusionChanged::server",
            PERFORM_HAPTIC_FEEDBACK => "AIDL::java::IWindowSession::performHapticFeedback::server",
            PERFORM_HAPTIC_FEEDBACK_ASYNC => "AIDL::java::IWindowSession::performHapticFeedbackAsync::server",
            window_reports::REPORT_KEEP_CLEAR => "AIDL::java::IWindowSession::reportKeepClearAreasChanged::server",
            add::ADD => "AIDL::java::IWindowSession::addToDisplay::server",
            add::ADD_AS_USER => "AIDL::java::IWindowSession::addToDisplayAsUser::server",
            add::ADD_WITHOUT_INPUT => "AIDL::java::IWindowSession::addToDisplayWithoutInputChannel::server",
            relayout::RELAYOUT => "AIDL::java::IWindowSession::relayout::server",
            relayout::RELAYOUT_ASYNC => "AIDL::java::IWindowSession::relayoutAsync::server",
            UPDATE_REQUESTED_VISIBLE_TYPES => "AIDL::java::IWindowSession::updateRequestedVisibleTypes::server",
            SET_ON_BACK_INVOKED_CALLBACK_INFO => "AIDL::java::IWindowSession::setOnBackInvokedCallbackInfo::server",
            POKE_DRAW_LOCK => "AIDL::java::IWindowSession::pokeDrawLock::server",
            OUT_OF_MEMORY => "AIDL::java::IWindowSession::outOfMemory::server",
            CANCEL_DRAW => "AIDL::java::IWindowSession::cancelDraw::server",
            _ => "AIDL::java::IWindowSession::remove::server",
        }),
    })
}
fn on_transact(session: &dyn IWindowSession, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        if code == wallpaper::COMMAND { return wallpaper::dispatch_command(session, data, reply); }
        if code == insets::SET_INSETS { return insets::dispatch(session, data); }
        if matches!(code, wallpaper::SET_POSITION | wallpaper::SET_ZOOM | wallpaper::SET_SHOULD_ZOOM | wallpaper::OFFSETS_COMPLETE | wallpaper::COMMAND_COMPLETE) {
            return wallpaper::dispatch(session, code, data);
        }
        if code == window_reports::FINISH_DRAWING { return window_reports::dispatch_finish_drawing(session, data); }
        if code == window_reports::REPORT_SYSTEM_GESTURE_EXCLUSION { return window_reports::dispatch_system_gesture_exclusion(session, data); }
        if code == window_reports::REPORT_KEEP_CLEAR { return window_reports::dispatch_keep_clear(session, data); }
        if matches!(code, add::ADD | add::ADD_AS_USER | add::ADD_WITHOUT_INPUT) {
            return add::dispatch(session, code, data, reply);
        }
        if code == relayout::RELAYOUT { return relayout::dispatch(session, data, reply); }
        if code == relayout::RELAYOUT_ASYNC { return relayout::dispatch_async(session, data); }
        if matches!(code, PERFORM_HAPTIC_FEEDBACK | PERFORM_HAPTIC_FEEDBACK_ASYNC) {
            let effect = native_binder_death::proxy::read_int(data);
            let always = native_binder_death::proxy::read_int(data) != 0;
            crate::native_parcel_owner::enforce_no_data_avail(data)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            if code == PERFORM_HAPTIC_FEEDBACK_ASYNC {
                return session.perform_haptic_feedback_async(effect, always);
            }
            let result = session.perform_haptic_feedback(effect, always)?;
            native_binder_death::proxy::write_int(reply, 0)?;
            return native_binder_death::proxy::write_int(reply, i32::from(result));
        }
        let window = native_binder_death::proxy::read_strong_binder(data);
        if code == UPDATE_REQUESTED_VISIBLE_TYPES {
            let types = native_binder_death::proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            return session.update_requested_visible_types(window, types);
        }
        if code == SET_ON_BACK_INVOKED_CALLBACK_INFO {
            // Parcel.readTypedObject tests any nonzero marker, not just integer one.
            let callback_info = if native_binder_death::proxy::read_int(data) == 0 { None }
            else { Some(Arc::new(OnBackInvokedCallbackInfo::read_from_parcel(data)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?)) };
            crate::native_parcel_owner::enforce_no_data_avail(data)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            return session.set_on_back_invoked_callback_info(window, callback_info);
        }
        // Java Stub reads its nullable IWindow first, then enforceNoDataAvail.
        crate::native_parcel_owner::enforce_no_data_avail(data)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        if code == OUT_OF_MEMORY || code == CANCEL_DRAW {
            let value = if code == OUT_OF_MEMORY { session.out_of_memory(window)? }
                else { session.cancel_draw(window)? };
            native_binder_death::proxy::write_int(reply, 0)?;
            return native_binder_death::proxy::write_int(reply, i32::from(value));
        }
        if code == POKE_DRAW_LOCK { session.poke_draw_lock(window)?; }
        else { session.remove(window)?; }
        native_binder_death::proxy::write_int(reply, 0)
    })();
    if let Err(error) = result {
            // Session's override catches the same known RuntimeException thrown by
            // argument reading, enforceNoDataAvail, service body or reply writing.
            // The owner uses positive readout facts and may itself fail during WTF.
            let error = session.on_transact_exception(&error).err().unwrap_or(error);
            return recover_failure(&mut dispatch, error, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
}

fn recover_failure(dispatch: &mut Transaction, error: binder::Status,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let failure = native_binder_failure_sdk::status_to_callback_failure(error);
    // The actual ingress mode, not whether a Throwable readout is available,
    // selects Binder.execTransact's one-way boundary. Keep an opaque failure's
    // original owned carrier too; do not strip it into copied Status fields.
    let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
    let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
    match dispatch.report_original_oneway_exception(&original, checked_remote) {
        Some(true) => { dispatch.finish(data, reply); return Ok(()); },
        Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
        None => {},
    }
    recover_sync_failure(dispatch, failure, data, reply)
}
#[cfg(target_os = "android")]
fn recover_sync_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
    let completed = unsafe {
        crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
            dispatch.platform_session(), failure, reply)
    };
    let completed = match completed {
        Ok(completed) => Ok(completed),
        Err(failure) => unsafe {
            crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(
                dispatch.platform_session(), failure)
        },
    };
    match completed {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        // Actual local consumers invoke IWindowSession.remove directly. An unavailable
        // Binder transaction mode never becomes successful cleanup.
        Err(_failure) => Err(StatusCode::INVALID_OPERATION),
    }
}

#[cfg(not(target_os = "android"))]
fn recover_sync_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    dispatch.recover_service_failure(
        &native_binder_failure_sdk::callback_failure_to_status(failure), reply)?;
    dispatch.finish(data, reply);
    Ok(())
}
// Same Binder.onTransact header hook, before the original Session subclass dispatch.
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
