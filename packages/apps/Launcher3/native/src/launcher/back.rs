// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseActivity.registerBackDispatcher before BaseDragging setup.
//! This one APP callback stays inward; Frame roots the SAME paired Activity
//! for every actual invocation/diagnostic and release RETURN.
use super::Launcher;
use crate::{abstract_floating_view::{self, TYPE_ALL}, launcher_state::LauncherState};
use native_application_abi::Reference;
use native_activity_client::{ActivitySource,BackInvokedCallback};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
struct Callback{source:ActivitySource,address:usize,identity:native_handler_runtime::ObjectToken,
    identity_hash:i32,class_name:&'static str}
// API: M:android.window.OnBackInvokedDispatcher#registerOnBackInvokedCallback(int,android.window.OnBackInvokedCallback)
unsafe extern "C" fn retain(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<Callback>()) };}
// API: M:android.window.OnBackInvokedDispatcher#registerOnBackInvokedCallback(int,android.window.OnBackInvokedCallback)
unsafe extern "C" fn release(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<Callback>()) });}
// API: M:android.window.OnBackInvokedCallback#onBackInvoked()
unsafe extern "C" fn invoke(data:*const c_void)->*mut c_void{
    crate::ffi::invoke(||{let fields=unsafe { &*data.cast::<Callback>() };let _source=fields.source.rooted()?;
        if !native_handler_runtime::Looper::is_current_main_thread(){
            return Err(crate::boundary("Launcher onBackInvoked outside original MAIN"));}
        unsafe { (*(fields.address as *const Launcher)).on_back_pressed() }
    })
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn describe(data:*const c_void,output:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void{
    crate::ffi::invoke(||{let callback=unsafe { &*data.cast::<Callback>() };
        let text=native_object_sdk::default_to_string(callback.class_name,callback.identity_hash)?;
        let failure=unsafe { receive(output,text.as_ptr(),text.len()) };
        if failure.is_null(){Ok(())}else{Err(unsafe { CallbackFailure::from_owned_handle(failure) })}
    })
}
impl Launcher{
    pub(crate) fn on_key_down(&self, code: i32, event: native_key_event_client::BorrowedKeyEvent<'_>)
        -> Result<bool, CallbackFailure> {
        if code == 111 { // KEYCODE_ESCAPE
            self.close_open_floating_views(true, TYPE_ALL)?;
            return Err(crate::boundary("QuickstepLauncher closeSystemWindowsAsync after Escape"));
        }
        self.base.on_key_down(event)
    }

    pub(crate) fn on_key_up(&self, code: i32, event: native_key_event_client::BorrowedKeyEvent<'_>)
        -> Result<bool, CallbackFailure> {
        if code != 82 { return self.base.on_key_up(event); } // KEYCODE_MENU
        if !self.drag_controller()?.is_dragging()
            && !self.workspace()?.acquire_on_owner()?.fields().is_switching_state()
            && self.is_in_state(LauncherState::Normal)? {
            self.close_open_floating_views(true, TYPE_ALL)?;
            return Err(crate::boundary("QuickstepLauncher closeSystemWindowsAsync and default options on Menu"));
        }
        Ok(true)
    }
    pub(crate) unsafe fn register_back_dispatcher(&self)->Result<(),CallbackFailure>{
        if !crate::utilities::Utilities::get()?.atleast_t{return Ok(());}
        let dispatcher=self.base.on_back_invoked_dispatcher()?;
        let source=self.activity_source()?;
        let address=std::rc::Rc::as_ptr(&self.same_instance()?)as usize;
        let callback=Arc::new_cyclic(|same|Callback{source,address,
            identity:native_handler_runtime::ObjectToken::new(),
            identity_hash:(same.as_ptr() as usize as u32&0x7fff_ffff)as i32,
            class_name:std::any::type_name::<Callback>()});
        let identity=callback.identity.as_raw();
        let callback=BackInvokedCallback{instance: unsafe {
            native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(callback).cast(), retain, release,
            ))
        },
            identity,invoke,describe};
        unsafe { dispatcher.register(0,Some(&callback)) }
    }
    pub(crate) unsafe fn on_back_pressed(&self) -> Result<(), CallbackFailure> {
        if self.finish_auto_cancel_action_mode()? { return Ok(()); }
        let drag = self.drag_controller()?;
        if drag.is_dragging() { return drag.cancel_drag(); }
        if let Some(top) = self.top_open_floating_view(TYPE_ALL)? {
            if abstract_floating_view::floating_can_handle_back(&top)? {
                return abstract_floating_view::close_floating_view(&top, true);
            }
        }
        let manager = self.state_manager()?;
        let state = manager.state();
        if state == LauncherState::Normal { return Ok(()); }
        if state == LauncherState::Overview && unsafe { self.with_overview_panel(|recents, view|
            recents.return_to_running_task(view)) }? {
            return Ok(());
        }
        unsafe { manager.go_to_state(manager.last_stable_state()) }
    }
}
