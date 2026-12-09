// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! APP SurfaceTransactionApplier's actual cold constructor/ReleaseCheck.
//! This is not Framework SyncRtSurfaceTransactionApplier. scheduleApply is not
//! reached with Recents' null remote handles and is not implemented here.
use native_application_abi::SourceBinding;
use native_handler_runtime::{CallbackFailure, Handler};
use native_message_client::{handler_with_current_callback, HandlerCallback, Message};
use native_surface_control_sdk::SurfaceControl;
use native_view_client::{
    AttachAction, AttachListener, View, ViewResult, ViewWeak,
};
use std::{
    rc::{Rc, Weak as LocalWeak},
    sync::{Arc, Mutex, Weak},
};
struct State {
    initialized: bool,
    last_sequence: i32,
    can_release: bool,
}
pub struct SurfaceTransactionApplier {
    state: Mutex<State>,
    root: Mutex<Option<native_view_root_impl_client::ViewRootMember>>,
    barrier: Mutex<Option<SurfaceControl>>,
    handler: once_cell::sync::OnceCell<Handler>,
}
impl SurfaceTransactionApplier {
    pub fn new(
        target: &ViewResult, source: &SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let this = Arc::new(Self {
            state: Mutex::new(State {
                initialized: false,
                last_sequence: 0,
                can_release: false,
            }),
            root: Mutex::new(None),
            barrier: Mutex::new(None),
            handler: once_cell::sync::OnceCell::new(),
        });
        if target.view().is_attached_to_window()? {
            this.initialize(target.view())?;
        } else {
            let target = target.weak_binding()?;
            let body = Rc::new_cyclic(|same| DeferredAttach {
                same: same.clone(),
                applier: this.clone(),
                target: target.clone(),
            });
            let listener = AttachListener::new(body, Some(&target));
            target.rooted()?.view().add_attach_listener(Some(&listener))?;
        }
        // Only this inward self edge is weak. The constructor result/real
        // Recents field or deferred attach listener owns the SAME applier.
        // No Message/RT callback can exist before scheduleApply (not reached).
        let body = Arc::new(ApplyMessage(Arc::downgrade(&this)));
        let handler = handler_with_current_callback(body, source)?;
        this.handler
            .set(handler)
            .unwrap_or_else(|_| unreachable!("original final apply Handler"));
        this.set_can_release(true)?;
        Ok(this)
    }
    fn initialize(&self, view: &View) -> Result<(), CallbackFailure> {
        let result = view.view_root_impl()?;
        // mTargetViewRootImpl is assigned, including a real null, BEFORE the
        // next dereference calls getSurfaceControl on that exact Root.
        let member = result.as_ref().map(|root| root.member().clone());
        // The Root member is a weak binding; it never keeps the Root alive.
        let old = std::mem::replace(&mut *self.root.lock().unwrap(), member);
        drop(old);
        let root = result.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let barrier = root.surface_control()?;
        let old = std::mem::replace(&mut *self.barrier.lock().unwrap(), Some(barrier));
        drop(old);
        self.state.lock().unwrap().initialized = true;
        Ok(())
    }
    fn set_can_release(&self, can_release: bool) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap().can_release = can_release;
        // Original mAfterApplyCallback is null and no safe-release callback
        // registration is made by this constructor-only consumer.
        Ok(())
    }
}
struct DeferredAttach {
    same: LocalWeak<Self>,
    applier: Arc<SurfaceTransactionApplier>,
    target: ViewWeak,
}

impl AttachAction for DeferredAttach {
    fn attached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        if !self.applier.state.lock().unwrap().initialized {
            let target = self.target.rooted()?;
            let same = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let listener = AttachListener::new(same, None);
            target.view().remove_attach_listener(Some(&listener))?;
            self.applier.initialize(target.view())?;
        }
        Ok(())
    }

    fn detached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

struct ApplyMessage(Weak<SurfaceTransactionApplier>);
impl HandlerCallback for ApplyMessage {
    fn handle_message(&self, message: &Message) -> Result<bool, CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| {
            crate::boundary("surface apply Message escaped its original applier source")
        })?;
        let message = message.scalars();
        if message.what != 0 {
            return Ok(false);
        }
        let can_release = message.arg1 == owner.state.lock().unwrap().last_sequence;
        owner.set_can_release(can_release)?;
        Ok(true)
    }
}
