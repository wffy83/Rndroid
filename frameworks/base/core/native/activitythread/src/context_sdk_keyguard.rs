// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original same-Context cached KeyguardManager selection for RecentTasksList.
use super::{c_void,NativeApplicationContext,ReferenceResult,reference_result,Error,CallbackFailure};
/// # Safety
/// Synchronous actual Context/nullable result; no manager state is reconstructed.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_keyguard_manager(context:*const c_void,receive:ReferenceResult,out:*mut c_void){
    let result=(*context.cast::<NativeApplicationContext>()).keyguard_manager().map_err(|error|match error{
        native_keyguard_manager_client::Error::Original(cause)=>Error::Original(cause),
        native_keyguard_manager_client::Error::Binder(status)=>Error::Framework(status),
        other=>Error::Original(CallbackFailure::new(other)),
    });
    reference_result(result,receive,out)
}

/// # Safety
/// The input is the original returned Context-cached KeyguardManager and the output is exclusive.
#[cfg(target_os = "android")]
// API: M:android.app.KeyguardManager#isDeviceLocked(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_keyguard_is_device_locked(
    manager: *const native_application_abi::Reference, user: i32, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let manager = manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = &*manager.as_ptr().cast::<super::super::NativeContextKeyguardManager>();
        output.write(manager.is_device_locked(user)?);
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
