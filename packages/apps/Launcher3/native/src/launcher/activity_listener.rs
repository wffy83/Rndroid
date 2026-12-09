// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual Launcher's pre-Root IDP/DisplayController listener facets.
//! Only the resident constructor Source crosses MODEL-side field preparation.
//! The APP pointer is dereferenced solely by the original MAIN callback, after
//! rooting that exact Activity; no Rc/Weak counter is ever transported/touched.
use super::Launcher;
use crate::{invariant_device_profile::OnIdpChangeListener,
    util::display_controller::{DisplayInfoChangeListener, Info}};
use native_activity_client::ActivitySource;
use native_handler_runtime::CallbackFailure;
use std::{rc::Rc, sync::Arc};

pub struct ActivityListener {
    original: usize,
    source: ActivitySource,
}
impl ActivityListener {
    /// Same factory-returned Quickstep object and its Activity() result. The
    /// caller invokes this from that object's onCreate, after factory pairing
    /// but BEFORE setupViews, at the original addChangeListener call site.
    pub fn new(activity: &Rc<Launcher>) -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { original: Rc::as_ptr(activity) as usize,
            source: activity.activity_source()? }))
    }
    fn with_activity(&self, call: impl FnOnce(&Launcher) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _source = self.source.rooted()?;
        let result = if native_handler_runtime::Looper::is_current_main_thread() {
            // This exact Activity source accepts the actual Launcher at use.
            // Passive listener data alone does not imply an enclosing UI root.
            unsafe { call(&*(self.original as *const Launcher)) }
        } else {
            Err(CallbackFailure::new(NotOriginalOwner))
        };
        result
    }
}
impl OnIdpChangeListener for ActivityListener {
    fn original_identity(&self)->Option<u64>{Some(self.source.allocation_identity() as u64)}
    fn on_idp_changed(&self, model_properties_changed: bool) -> Result<(), CallbackFailure> {
        self.with_activity(|activity| activity.on_idp_changed(model_properties_changed))
    }
}
impl DisplayInfoChangeListener for ActivityListener {
    fn original_identity(&self)->Option<u64>{Some(self.source.allocation_identity() as u64)}
    fn on_display_info_changed(&self, context: &native_context_sdk::Context, info: Arc<Info>, flags: i32)
        -> Result<(), CallbackFailure> {
        self.with_activity(|activity| activity.on_display_info_changed(context, info, flags))
    }
}
#[derive(Debug)]
struct NotOriginalOwner;
impl std::fmt::Display for NotOriginalOwner {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Launcher Activity listener invoked outside its original MAIN owner")
    }
}
impl std::error::Error for NotOriginalOwner {}
