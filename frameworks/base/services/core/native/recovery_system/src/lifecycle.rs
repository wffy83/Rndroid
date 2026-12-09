// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecoverySystemService.Lifecycle construction, publication and phase500.
//! Resume-on-reboot requests/metrics and uncrypt Binder methods are not implemented here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, StatusCode};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_lock_settings_internal::{LockSettingsInternal, RebootEscrowListener};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::sync::{Arc, Mutex, Once};

struct RecoverySystemService {
    // Original Injector/Context retains the construction Context without an eager lookup.
    #[allow(dead_code)]
    context: NativeApplicationContext,
    // Injector constructs this original PreferencesManager synchronously before its Context
    // getter returns. The shared Context cache/async load remains in the Framework owner.
    #[allow(dead_code)] // Later ROR metrics read/write the same retained preferences.
    preferences: native_framework::NativeSharedPreferences,
}
impl RebootEscrowListener for RecoverySystemService {
    fn on_prepared_for_reboot(&self, ready: bool) -> Result<(), CallbackFailure> {
        if !ready { return Ok(()); }
        // No implemented prepare request can cause a positive readiness callback in this
        // startup projection. Do not fake the preference writes/IntentSender notifications.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "RecoverySystemService positive resume-on-reboot callback is not implemented")))
    }
}
struct Published {
    owner: Arc<RecoverySystemService>,
    _binder: SpIBinder,
}
/// Same original SystemService lifecycle; its service is created inside onStart, not Main.
pub struct RecoverySystemLifecycle {
    context: NativeApplicationContext,
    service: Mutex<Option<Published>>,
}
impl RecoverySystemLifecycle {
    /// Lifecycle(Context) stores only its original superclass Context.
    pub fn new(context: NativeApplicationContext) -> Self {
        Self { context, service: Mutex::new(None) }
    }
    fn start(&self) -> Result<(), CallbackFailure> {
        let data = native_framework::native_environment_root::data_platform_path().map_err(|error|
            match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(original) => CallbackFailure::new(original),
            })?;
        let file = data.join("system_ce").join("0").join("recovery_system")
            .join("RecoverySystemMetricsPrefs.xml");
        let preferences = self.context.get_shared_preferences_file(&file, 0)?;
        let owner = Arc::new(RecoverySystemService { context: self.context.clone(), preferences });
        let binder = Binder::new(RecoveryBinder(owner.clone())).as_binder();
        // Assignment precedes publication, and survives a publication exception, as Java.
        let old = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(Published { owner, _binder: binder.clone() });
        drop(old);
        native_framework::native_framework_service_manager::add_service_original(
            &"recovery".to_utf16_vec(), &binder)
    }
    fn system_services_ready(&self) -> Result<(), CallbackFailure> {
        let owner = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|service| service.owner.clone())
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let Some(lock_settings) = LockSettingsInternal::get() else {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "RecoverySystemService", "Failed to get lock settings service, skipping set RebootEscrowListener");
            return Ok(());
        };
        lock_settings.set_reboot_escrow_listener(owner);
        Ok(())
    }
}
impl SystemService for RecoverySystemLifecycle {
    fn name(&self) -> &'static str { "com.android.server.recoverysystem.RecoverySystemService$Lifecycle" }
    fn on_start(&self) -> Result<(), String> { self.start().map_err(|error| error.to_string()) }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|error| format!("{error:?}"))
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase == 500 { self.system_services_ready().map_err(SystemServicePhaseFailure::Original) }
        else { Ok(()) }
    }
}
// This Binder is the original published service identity, not an alternate recovery authority.
// Its unselected uncrypt/BCB/ROR Binder method bodies remain explicitly unsupported; the old
// UserDataPreparer's RecoverySystem capability is unchanged and is not substituted for them.
struct RecoveryBinder(#[allow(dead_code)] Arc<RecoverySystemService>);
impl Remotable for RecoveryBinder {
    fn get_descriptor() -> &'static str { "android.os.IRecoverySystem" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("Recovery Binder class initialized") }
    }
    fn on_transact(&self, _: TransactionCode, _: &BorrowedParcel<'_>,
        _: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> { Err(StatusCode::UNKNOWN_TRANSACTION) }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
