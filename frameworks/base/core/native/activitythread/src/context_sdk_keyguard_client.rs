// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque same cached Context KeyguardManager field. No keyguard operation is
//! selected by the RecentTasksList cold constructor; null remains null.
use native_application_abi::SharedReference;
use super::{Context,Error,Reference,ReferenceResult,c_void,receive_reference};
/// Same original Context-cached KeyguardManager retained as an opaque API object.
#[derive(Clone)]
pub struct KeyguardManager(SharedReference);
impl KeyguardManager {
    /// Reads the original trust state for this task user on the Context's display.
    pub fn is_device_locked(&self, user: i32) -> Result<bool, native_handler_runtime::CallbackFailure> {
        use native_handler_runtime::CallbackFailure;
        extern "C" {
            fn native_context_sdk_keyguard_is_device_locked(manager: *const Reference, user: i32,
                output: *mut bool) -> *mut c_void;
        }
        let mut locked = false;
        let failure = unsafe { native_context_sdk_keyguard_is_device_locked(self.0.as_reference(), user, &mut locked) };
        if failure.is_null() { Ok(locked) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
impl Context{
    /// Fetches the same cached KeyguardManager, preserving an actual null result.
    pub fn keyguard_manager(&self)->Result<Option<KeyguardManager>,Error>{
        extern "C"{fn native_context_sdk_keyguard_manager(context:*const c_void,receive:ReferenceResult,out:*mut c_void);}
        let mut result:Option<Result<Option<Reference>,Error>>=None;
        unsafe{native_context_sdk_keyguard_manager(self.base.object.as_ptr(),receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>,Error>>).cast());}
        Ok(result.expect("original synchronous Context KeyguardManager result")?.map(|owner| {
            // The original Context cache returns its synchronized manager Arc.
            KeyguardManager(unsafe { SharedReference::from_owned(owner) })
        }))
    }
}
