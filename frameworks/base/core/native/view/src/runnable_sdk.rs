// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View.post -> attached Root H or detached HandlerActionQueue.
#[cfg(native_framework_libcore)]
use crate::native_choreographer;

use crate::native_view::{runnable_abi as abi,QueuedActionRoot,QueuedViewAction};
use native_application_abi::{Reference, SharedReference, SourceLease};
use native_handler_runtime::{CallbackFailure,CallbackToken};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void,sync::{Arc,Weak}};
struct LocalAction{instance:Reference,run:unsafe extern "C" fn(*const c_void)->*mut c_void}
#[derive(Clone)]
enum Execution {
    Local {
        local: OwnerLocalValue<LocalAction>,
        enclosing: Option<Weak<crate::native_view::View>>,
    },
    Shared {
        instance: SharedReference,
        run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    },
}
impl Execution {
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let failure = match self {
            Self::Local { local, .. } => local.with(|local| {
                (local.run)(local.instance.as_ptr())
            }).map_err(CallbackFailure::new)?,
            Self::Shared { instance, run } => run(instance.as_reference().as_ptr()),
        };
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
}
pub(super) struct Action{token:CallbackToken,class_name:Option<Vec<u16>>,
    execution:Execution,animation:native_choreographer::RunnableCallback}
impl Action{
    pub(super) unsafe fn new(input:&abi::Runnable<'_>)->Result<Arc<Self>,CallbackFailure>{
        Self::check_identity(&input.instance, input.callback_token)?;
        let enclosing=input.enclosing.as_ref().map(|weak|crate::native_view::object_owner::weak_view(weak.object.as_reference())).transpose()?;
        let execution = Self::local_execution(&input.instance, input.run, enclosing)?;
        Ok(Self::with_execution(&input.instance, input.callback_token, input.class_name,
            input.class_name_length, execution))
    }

    unsafe fn local_execution(instance: &Reference, run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
        enclosing: Option<Weak<crate::native_view::View>>) -> Result<Execution, CallbackFailure> {
        let local = OwnerLocalValue::bind(LocalAction {
            instance: instance.clone(), run,
        }, None).map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Execution::Local { local, enclosing })
    }

    fn check_identity(instance: &Reference, token: u64) -> Result<(), CallbackFailure> {
        if instance.as_ptr().is_null() || token == 0 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                "NativeBoundary: View.post Runnable has no original instance/identity")));
        }
        Ok(())
    }

    unsafe fn with_execution(instance: &Reference, token: u64, class_name: *const u16,
        class_name_length: usize, execution: Execution) -> Arc<Self> {
        let animation_execution = execution.clone();
        let animation = crate::native_choreographer::RunnableCallback::with_original_object(
            instance.as_ptr(), move || unsafe { animation_execution.run() });
        Arc::new(Self {
            token: CallbackToken::from_raw(token),
            class_name: if class_name_length == 0 { None } else {
                Some(std::slice::from_raw_parts(class_name, class_name_length).to_vec())
            },
            execution,
            animation,
        })
    }
    unsafe fn from_runtime(input:&crate::native_handler_post_sdk_owner::runnable_abi::Runnable,
        view:&crate::native_view::ViewReference)->Result<Arc<Self>,CallbackFailure>{
        Self::check_identity(&input.instance, input.callback_token)?;
        let execution = if input.owner_local {
            crate::native_view::object_owner::check_ui_owner(view.view())?;
            Self::local_execution(&input.instance, input.run, Some(Arc::downgrade(view.view())))?
        } else {
            // The shared descriptor's issuing owner retains the complete callback and code.
            Execution::Shared {
                instance: SharedReference::from_owned(input.instance.clone()), run: input.run,
            }
        };
        Ok(Self::with_execution(&input.instance, input.callback_token, input.class_name,
            input.class_name_length, execution))
    }
}
impl QueuedViewAction for Action{
    fn snapshot_root(&self)->Result<Option<QueuedActionRoot>,CallbackFailure>{
        let Execution::Local { local, enclosing: Some(enclosing) } = &self.execution else {
            return Ok(None);
        };
        let enclosing=enclosing.upgrade().ok_or_else(||CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
        let root=enclosing.reference()?;
        let source = unsafe { SourceLease::from_reference(root.as_reference()) };
        let fence = local.release_fence(source).map_err(CallbackFailure::new)?;
        Ok(Some(QueuedActionRoot::new(Arc::new(fence), None)))
    }

    fn callback_token(&self)->CallbackToken{self.token}
    fn callback_class_name(&self)->Option<Vec<u16>>{self.class_name.clone()}

    fn choreographer_callback(&self)->Option<&crate::native_choreographer::RunnableCallback>{Some(&self.animation)}

    unsafe fn run(&self)->Result<(),CallbackFailure>{
        self.execution.run()
    }
}
/// # Safety
/// Same actual View owner and canonical Runnable descriptor through removal and
/// deferred release RETURN; no new callback allocation or scheduling identity.
// API: M:android.view.View#removeCallbacks(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_remove_callbacks(input:*const Reference,
    runnable:*const crate::native_handler_post_sdk_owner::runnable_abi::Runnable,accepted:*mut bool)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(input)?;
        let action=Action::from_runtime(&*runnable,&view)?;
        accepted.write(view.remove_queued_action(action.as_ref())?);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Actual View/Runnable owner with complete independently supplied enclosing
/// source. The detached queue retains inward fields, never this outward root.
// API: M:android.view.View#postOnAnimation(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_post_on_animation(input:*const Reference,
    runnable:*const crate::native_handler_post_sdk_owner::runnable_abi::Runnable,source:*const Reference)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(input)?;
        let action=Action::from_runtime(&*runnable,&view)?;
        view.with_read(|read| view.view().post_animation_action(action,0,&*source,read))?;Ok::<_,CallbackFailure>(())})();
    result.err().map(|error|error)
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same actual View and nullable Runnable on the original hierarchy owner.
// API: M:android.view.View#post(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_post(input:*const Reference,runnable:*const abi::Runnable<'_>,
    accepted:*mut bool)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(input)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let runnable=runnable.as_ref().map(|input|Action::new(input)).transpose()?
            .map(|action|action as Arc<dyn QueuedViewAction>);
        accepted.write(view.post_nullable_queued_action(runnable,0)?);
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original View.postDelayed, using its actual attached Handler or detached run queue.
/// # Safety
/// The original View and Runnable stay live through acceptance. A local descriptor
/// comes from the hierarchy thread. A shared descriptor owns its callback and code.
// API: M:android.view.View#postDelayed(Runnable,long)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_post_delayed(input:*const Reference,
    runnable:*const crate::native_handler_post_sdk_owner::runnable_abi::Runnable,delay:i64,out:*mut bool)->*mut c_void{
    let result=(||{
        let runnable = runnable.as_ref();
        let view = if runnable.is_some_and(|runnable| !runnable.owner_local) {
            let reference = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            crate::native_view::ViewReference::from_borrowed_reference(reference)
                .ok_or_else(|| crate::native_view::construction::unpaired("View.post shared receiver is not an owned View"))?
        } else {
            crate::native_view::sdk::receiver(input)?
        };
        let action=runnable.map(|runnable|Action::from_runtime(runnable,&view)).transpose()?
            .map(|action|action as Arc<dyn QueuedViewAction>);
        out.write(view.post_nullable_queued_action(action,delay)?);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
