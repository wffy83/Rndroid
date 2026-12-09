// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherApps/PackageInstaller SessionCallbackDelegate API adapters.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NativeContextLauncherApps;
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_context_sdk::{InstallerSessionCallbackLoan, InstallerSessionExecutorLoan, InstallerSessionEvent};
use native_handler_runtime::CallbackFailure;
use crate::native_package_installer_client::session_callback_delegate::{SessionCallback, SessionExecutor, SessionEvent};
use crate::native_pooled_lambda::PooledRunnable;
use std::{ffi::c_void, mem::MaybeUninit, sync::Arc};

struct Callback {
    loan: InstallerSessionCallbackLoan,
    code: SourceBinding,
    application: Option<SharedReference>,
}
fn root(object: &Reference, call: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void) -> Result<SharedReference, CallbackFailure> {
    let mut result = MaybeUninit::uninit();
    let failure = unsafe { call(object.as_ptr(), result.as_mut_ptr()) };
    if failure.is_null() { Ok(unsafe { SharedReference::from_owned(result.assume_init()) }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl SessionCallback for Callback {
    fn identity(&self) -> usize { self.loan.object.as_ptr() as usize }
    fn rooted(&self) -> Result<Arc<dyn SessionCallback>, CallbackFailure> {
        let application = self.application.clone().map(Ok).unwrap_or_else(||
            root(self.loan.object.as_reference(), self.loan.root))?;
        Ok(Arc::new(Self { loan: self.loan.clone(), code: self.code.clone(), application: Some(application) }))
    }
    fn invoke(&self, event: SessionEvent) -> Result<(), CallbackFailure> {
        let event = match event {
            SessionEvent::Created(id) => InstallerSessionEvent { kind: 1, session_id: id, value: false, progress: 0.0 },
            SessionEvent::BadgingChanged(id) => InstallerSessionEvent { kind: 2, session_id: id, value: false, progress: 0.0 },
            SessionEvent::ActiveChanged(id, active) => InstallerSessionEvent { kind: 3, session_id: id, value: active, progress: 0.0 },
            SessionEvent::ProgressChanged(id, progress) => InstallerSessionEvent { kind: 4, session_id: id, value: false, progress },
            SessionEvent::Finished(id, success) => InstallerSessionEvent { kind: 5, session_id: id, value: success, progress: 0.0 },
        };
        let failure = unsafe { (self.loan.event)(self.loan.object.as_ptr(), event) };
        if failure.is_null() { Ok(()) } else {
            let failure = unsafe { CallbackFailure::from_owned_handle(failure) };
            Err(failure)
        }
    }
}
struct Executor {
    loan: InstallerSessionExecutorLoan,
    code: SourceBinding,
    application: Option<SharedReference>,
}
impl SessionExecutor for Executor {
    fn rooted(&self) -> Result<Arc<dyn SessionExecutor>, CallbackFailure> {
        let application = self.application.clone().map(Ok).unwrap_or_else(||
            root(self.loan.object.as_reference(), self.loan.root))?;
        Ok(Arc::new(Self { loan: self.loan.clone(), code: self.code.clone(), application: Some(application) }))
    }
    fn execute(&self, runnable: Arc<PooledRunnable>)
        -> Result<(), CallbackFailure> {
        let source = self.application.as_ref().expect("published original Executor source");
        let original=runnable.runnable();
        let failure = unsafe { (self.loan.execute)(self.loan.object.as_ptr(), &original, source.as_reference()) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
impl NativeContextLauncherApps {
    pub(crate) fn register_original_installer_callback(&self, executor: Option<InstallerSessionExecutorLoan>,
        callback: Option<InstallerSessionCallbackLoan>, code: &SourceBinding) -> Result<(), CallbackFailure> {
        // Original executor check is BEFORE entering mDelegates. No callback
        // null check exists here; its null dereference belongs to Runnable.run.
        let executor = executor.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"Executor must not be null".to_utf16_vec())))?;
        let callback = callback.map(|loan| Arc::new(Callback { loan, code: code.clone(), application: None })
            as Arc<dyn SessionCallback>);
        let executor = Arc::new(Executor { loan: executor, code: code.clone(), application: None });
        self._fields.installer_delegates.register(callback, executor, |delegate| {
            // Original mContext.getPackageName is evaluated here, INSIDE the
            // monitor and Remote-only try, immediately before service IPC.
            let package = self._context.package_name().to_utf16_vec();
            let service = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.register_package_installer_callback_original(&package, delegate)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
                .map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
        })
    }
    pub(crate) fn unregister_original_installer_callback(&self, callback: Option<&InstallerSessionCallbackLoan>)
        -> Result<(), CallbackFailure> {
        self._fields.installer_delegates.unregister(callback.map(|value| value.object.as_ptr() as usize), |_| {
            // Do not skip the real cached mPm.getPackageInstaller() merely
            // because its independent mDelegates is currently empty.
            let fields = self._fields._package_manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let manager = super::super::NativeContextPackageManager {
                context: self._context.clone(), fields: fields.clone() };
            manager.package_installer().map_err(native_binder_failure_sdk::status_to_callback_failure)?
                .unregister_session_callback(callback.map(|value| value.object.as_ptr() as usize))
        })
    }
}
