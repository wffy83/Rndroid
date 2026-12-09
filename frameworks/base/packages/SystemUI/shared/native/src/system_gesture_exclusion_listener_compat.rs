// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/system/SystemGestureExclusionListenerCompat.java
// Copyright (C) 2019 The Android Open Source Project

//! Original SystemGestureExclusionListenerCompat, still in the static SystemUI
//! shared library. Framework owns its logical Stub, Binder, Region and WMS state.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{SharedReference, SourceBinding};
use native_graphics_region_sdk::Region;
use native_handler_runtime::CallbackFailure;
use native_system_gesture_exclusion_listener_sdk::{CallFailure, GestureExclusionCallbacks, Listener};
use native_view_client::OwnerBackedge;
use std::sync::{Arc, Weak, atomic::{AtomicBool, AtomicI32, Ordering}};
type Result<T>=std::result::Result<T,CallbackFailure>;
/// Original shared listener's finite override and actual enclosing-owner capture.
pub trait OnExclusionChanged:Send+Sync{
    /// Original one-region override; null remains distinct from an empty Region.
    fn on_exclusion_changed(&self,region:Option<&Region>)->Result<()>;
}
/// Original compatibility listener, with its same logical Stub and registration state.
pub struct SystemGestureExclusionListenerCompat{
    display_id:AtomicI32,registered:AtomicBool,listener:once_cell::sync::OnceCell<Listener>,
    callback:Arc<dyn OnExclusionChanged>,
    source:OwnerBackedge,
}
struct Body{owner:Weak<SystemGestureExclusionListenerCompat>}
impl SystemGestureExclusionListenerCompat{
    /// Initializes the anonymous Stub before assigning the original display ID.
    /// The callback owns its own data; its declaring owner keeps this object.
    pub fn new(display_id: i32, callback: Arc<dyn OnExclusionChanged>, image: &SourceBinding) -> Result<Arc<Self>> {
        let owner=Arc::new_cyclic(|same|Self{display_id:AtomicI32::new(0),registered:AtomicBool::new(false),
            listener:once_cell::sync::OnceCell::new(),callback,source:OwnerBackedge::new(same)});
        // Original anonymous Stub field initializer ALWAYS runs before ctor's
        // mDisplayId assignment, even when THREE_BUTTON never registers it.
        let listener = Listener::new(Body { owner: Arc::downgrade(&owner) }, image)?;
        owner.listener.set(listener).unwrap_or_else(|_|unreachable!("original final listener"));
        owner.display_id.store(display_id,Ordering::Relaxed);Ok(owner)
    }
    /// Registers this same Stub once; only successful registration sets the flag.
    pub fn register(&self)->Result<()>{
        self.register_original()
    }
    fn register_original(&self)->Result<()>{
        if !self.registered.load(Ordering::Relaxed){
            match self.listener.get().expect("completed Stub initializer").register(self.display_id.load(Ordering::Relaxed)){
                Ok(())=>self.registered.store(true,Ordering::Relaxed),
                Err(failure)=>self.catch_remote(failure,"Failed to register window manager callbacks")?,
            }
        }Ok(())
    }
    /// Unregisters this same Stub; a caught remote failure preserves the old flag.
    pub fn unregister(&self)->Result<()>{
        self.unregister_original()
    }
    fn unregister_original(&self)->Result<()>{
        if self.registered.load(Ordering::Relaxed){
            match self.listener.get().expect("completed Stub initializer").unregister(self.display_id.load(Ordering::Relaxed)){
                Ok(())=>self.registered.store(false,Ordering::Relaxed),
                Err(failure)=>self.catch_remote(failure,"Failed to unregister window manager callbacks")?,
            }
        }Ok(())
    }
    fn catch_remote(&self,failure:CallFailure,message:&str)->Result<()>{
        if !failure.remote_exception{return Err(failure.original);}
        let readout=native_throwable_sdk::borrowed_readout(&failure.original).ok_or_else(||failure.original.clone())?;
        unsafe{native_log_output::write_exception_utf16(native_log_output::MAIN,6,
            &"SGEListenerCompat".to_utf16_vec(),&message.to_utf16_vec(),readout)}
            .map(|_|())
    }
}
impl GestureExclusionCallbacks for Body {
    fn rooted_source(&self) -> Result<SharedReference> {
        self.owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.source.rooted_shared()
    }

    fn on_changed(&self, display: i32, region: Option<&Region>, unrestricted: Option<&Region>) -> Result<()> {
        let owner = self.owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display == owner.display_id.load(Ordering::Relaxed) {
            // The inherited overload passes the same Region when unrestricted is absent.
            let _unrestricted = unrestricted.or(region);
            owner.callback.on_exclusion_changed(region)?;
        }
        Ok(())
    }
}
