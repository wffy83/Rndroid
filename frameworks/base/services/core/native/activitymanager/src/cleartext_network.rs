// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IActivityManager local calls into the same AMS authority and caller identity.
use super::NativeActivityManagerServiceInner;
use binder::SpIBinder;
use native_framework::native_activity_manager_framework_client::local_abi::{ActivityManagerLocal, DESCRIPTOR};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeApplicationThread::INativeApplicationThread;
use native_framework::native_context_abi::StatusRef;
use std::{ffi::c_void, sync::Arc};

unsafe extern "C" fn release(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<NativeActivityManagerServiceInner>()));
}

unsafe extern "C" fn notify(
    context: *mut c_void, uid: i32, packet: *const u8, length: usize,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef), output: *mut c_void,
) {
    let inner = &*context.cast::<NativeActivityManagerServiceInner>();
    let packet = if length == 0 { Vec::new() } else {
        std::slice::from_raw_parts(packet, length).to_vec()
    };
    let result = (inner.cleartext_network_ingress)(uid, packet, Arc::new(|thread, packet| {
        thread.clone().into_interface::<dyn INativeApplicationThread>()
            .map_err(binder::Status::from)?.r#notifyCleartextNetwork(packet)
    })).map_err(native_framework::native_binder_death::failure::callback_failure_to_status);
    complete(output, match &result {
        Ok(()) => StatusRef::OK,
        Err(error) => StatusRef::borrow(error),
    });
}

unsafe extern "C" fn memory_trim_level(
    context: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, StatusRef, i32), output: *mut c_void,
) {
    let inner = &*context.cast::<NativeActivityManagerServiceInner>();
    let uid = native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid();
    let result = super::query_memory_trim_level(inner.memory_trim_query.as_ref(), uid);
    match result {
        Ok(value) => complete(output, StatusRef::OK, value),
        Err(error) => complete(output, StatusRef::borrow(&error), 0),
    }
}

static OPERATIONS: ActivityManagerLocal = ActivityManagerLocal {
    notify_cleartext_network: notify,
    get_memory_trim_level: memory_trim_level,
    handle_incoming_user: super::incoming_user::local,
    set_render_thread: super::render_thread::local,
    set_has_top_ui: super::render_thread::local_set_has_top_ui,
    unlock_user,
};

unsafe fn unlock_user(context: *mut c_void, user: i32,
    listener: &native_framework::native_progress_reporter::ProgressListener) -> binder::Result<bool> {
    let inner = &*context.cast::<NativeActivityManagerServiceInner>();
    inner.user_controller.unlock_user(user, listener)
}

pub(super) fn attach(binder: &SpIBinder, inner: Arc<NativeActivityManagerServiceInner>) -> bool {
    // The interface holds the service state but never its own public Binder. A queried local
    // reference retains the actual Binder through the shared Framework local-interface owner.
    unsafe { native_framework::native_framework_binder_client::attach_interface(
        binder, DESCRIPTOR, Arc::into_raw(inner).cast_mut().cast(),
        (&OPERATIONS as *const ActivityManagerLocal).cast(), release) }
}
