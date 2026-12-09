// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original WindowOrganizer Singleton and TaskFragmentOrganizer's Binder calls.
//! Local interfaces retain the same ATMS constructor owners; no organizer authority lives here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_binder_failure_sdk::{self as failure_sdk, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, Once};

/// Same TaskFragmentOrganizer subclass/executor retained by its Framework Binder Stub.
/// Only the original transaction callback crosses this owner boundary, not organizer state.
pub trait TaskFragmentOrganizerCallback: Send + Sync {
    /// Original one-way onTransactionReady. A selected constructor produces no transaction;
    /// unpaired nonempty input must not be acknowledged as successfully applied.
    fn on_transaction_ready(&self, input: &BorrowedParcel<'_>) -> Result<(), StatusCode>;
}
struct OrganizerStub(Arc<dyn TaskFragmentOrganizerCallback>);
impl Interface for OrganizerStub {}
impl Remotable for OrganizerStub {
    fn get_descriptor() -> &'static str { "android.window.ITaskFragmentOrganizer" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("TaskFragmentOrganizer Framework Stub") }
    }
    fn on_transact(&self, code: TransactionCode, input: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
        self.0.on_transaction_ready(input)
    }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // TaskFragmentOrganizer's anonymous Stub does not override Binder.dump.
        // Delegate the same mature Interface default, as generated Binder Stubs do.
        Interface::dump(self, file, args)
    }
}

/// Original Framework TaskFragmentOrganizer constructor/Binder identity. The implementation
/// is shared in Framework; OEM subclasses retain their own callback/Executor independently.
pub struct TaskFragmentOrganizer { interface: SpIBinder }
impl TaskFragmentOrganizer {
    /// Constructs the original unregistered Stub without querying WindowOrganizer/ATMS.
    pub fn new(callback: Arc<dyn TaskFragmentOrganizerCallback>) -> Self {
        Self { interface: Binder::new(OrganizerStub(callback)).as_binder() }
    }
    /// The same original inner Binder, not a replacement token per call.
    pub fn interface(&self) -> &SpIBinder { &self.interface }
    /// Original registerOrganizer with this exact Stub identity.
    pub fn register(&self) -> Result<(), CallbackFailure> { register_organizer(&self.interface) }
    /// Original unregisterOrganizer with this same identity.
    pub fn unregister(&self) -> Result<(), CallbackFailure> { unregister_organizer(&self.interface) }
}

/// The actual local WindowOrganizerController, called without Binder serialization.
pub trait LocalWindowOrganizerController: Send + Sync {
    /// Ordinary transaction with the same Binder caller and global window lock.
    fn apply_transaction(
        &self, transaction: Option<Arc<crate::native_window_container_transaction::WindowContainerTransaction>>,
    ) -> Result<(), CallbackFailure>;
    /// Original nullable callback synchronization with the same WCT object.
    fn apply_sync_transaction(&self,
        transaction: Option<Arc<crate::native_window_container_transaction::WindowContainerTransaction>>,
        callback: Option<&SpIBinder>) -> Result<i32, CallbackFailure>;
    /// Original registration, permission/caller process/identity/global lock remain in ATMS.
    fn register_transition_player(&self, player: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original same TransitionController reporter, without a permission check.
    fn transition_metrics_reporter(&self) -> Result<Option<SpIBinder>, CallbackFailure>;
    /// Original task permission followed by same mature libgui token.
    fn apply_token(&self) -> Result<Option<SpIBinder>, CallbackFailure>;
    /// Original same WindowOrganizerController's DisplayAreaOrganizer getter.
    fn display_area_controller(&self) -> Result<Option<crate::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerControllerReference>, CallbackFailure>;
    /// Original getter of this same WindowOrganizerController's TaskOrganizer owner.
    fn task_controller(&self)
        -> Result<Option<crate::native_activity_task_manager_framework::task_organizer::TaskOrganizerControllerReference>, CallbackFailure>;
    /// Original getter has neither a permission check nor a new controller allocation.
    fn task_fragment_controller(&self)
        -> Result<Option<TaskFragmentOrganizerControllerReference>, CallbackFailure>;
}

/// The actual local TaskFragmentOrganizerController's selected registration methods.
pub trait LocalTaskFragmentOrganizerController: Send + Sync {
    /// Captures caller pid/uid and registers under ATMS's original global monitor.
    fn register_organizer(&self, organizer: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original clearCallingIdentity/finally and same-organizer removal.
    fn unregister_organizer(&self, organizer: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
}

/// Stub.asInterface retains the original Binder together with its true local projection.
#[derive(Clone)]
pub struct WindowOrganizerControllerReference {
    binder: SpIBinder,
    local: Option<Arc<dyn LocalWindowOrganizerController>>,
}
impl WindowOrganizerControllerReference {
    /// Applies an ordinary transaction on the original controller without registering a sync callback.
    pub(in crate::native_activity_task_manager_framework) fn apply_transaction(
        &self, transaction: Arc<crate::native_window_container_transaction::WindowContainerTransaction>,
    ) -> Result<(), CallbackFailure> {
        let result = if let Some(local) = &self.local {
            local.apply_transaction(Some(transaction)).map_err(local_failure)
        } else {
            transact(&self.binder, "android.window.IWindowOrganizerController", 0, |parcel| {
                native_binder_death::failure::write_int(parcel, 1)?;
                transaction.write_to_parcel(parcel)
            }).map(|_| ())
        };
        result.map_err(rethrow_remote)
    }

    /// Original applySyncTransaction; local arguments keep their same object identity.
    pub(in crate::native_activity_task_manager_framework) fn apply_sync_transaction(&self,
        transaction: Option<Arc<crate::native_window_container_transaction::WindowContainerTransaction>>,
        callback: Option<&SpIBinder>) -> Result<i32, CallbackFailure> {
        let result = if let Some(local) = &self.local {
            local.apply_sync_transaction(transaction, callback).map_err(local_failure)
        } else {
            transact(&self.binder, "android.window.IWindowOrganizerController", 1, |parcel| {
                native_binder_death::failure::write_int(parcel, i32::from(transaction.is_some()))?;
                if let Some(transaction) = &transaction { transaction.write_to_parcel(parcel)?; }
                native_binder_death::failure::write_strong_binder(parcel, callback)
            }).map(|reply| native_binder_death::proxy::read_int(reply.borrowed_ref()))
        };
        result.map_err(rethrow_remote)
    }
    // These operations are issued by Shell, outside system_server, on the returned
    // IWindowOrganizerController binder. WMCore owns transition token resolution.
    pub(in crate::native_activity_task_manager_framework) fn start_new_transition(&self, transition_type: i32,
        transaction: Option<&crate::native_window_container_transaction::WindowContainerTransaction>,
    ) -> Result<Option<SpIBinder>, CallbackFailure> {
        let reply = transact(&self.binder, "android.window.IWindowOrganizerController", 2, |parcel| {
            failure_sdk::write_int(parcel, transition_type)?;
            write_transition_wct(parcel, transaction)
        }).map_err(rethrow_remote)?;
        reply.borrowed_ref().read::<Option<SpIBinder>>()
            .map_err(|status| failure_sdk::status_to_callback_failure(status.into()))
    }

    pub(in crate::native_activity_task_manager_framework) fn start_transition(&self, token: Option<&SpIBinder>,
        transaction: Option<&crate::native_window_container_transaction::WindowContainerTransaction>,
    ) -> Result<(), CallbackFailure> {
        transact(&self.binder, "android.window.IWindowOrganizerController", 3, |parcel| {
            failure_sdk::write_strong_binder(parcel, token)?;
            write_transition_wct(parcel, transaction)
        }).map(|_| ()).map_err(rethrow_remote)
    }

    pub(in crate::native_activity_task_manager_framework) fn finish_transition(&self, token: Option<&SpIBinder>,
        transaction: Option<&crate::native_window_container_transaction::WindowContainerTransaction>,
        callback: Option<&SpIBinder>,
    ) -> Result<i32, CallbackFailure> {
        let reply = transact(&self.binder, "android.window.IWindowOrganizerController", 5, |parcel| {
            failure_sdk::write_strong_binder(parcel, token)?;
            write_transition_wct(parcel, transaction)?;
            failure_sdk::write_strong_binder(parcel, callback)
        }).map_err(rethrow_remote)?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()))
    }

    pub(in crate::native_activity_task_manager_framework) fn register_player_for_sdk(&self, player:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        self.register_transition_player(player).map_err(rethrow_remote)
    }
    fn register_transition_player(&self, player: Option<&SpIBinder>) -> Result<(), BinderTransactionFailure> {
        if let Some(local) = &self.local { return local.register_transition_player(player).map_err(local_failure); }
        transact(&self.binder, "android.window.IWindowOrganizerController", 9, |parcel|
            native_binder_death::failure::write_strong_binder(parcel, player)).map(|_| ())
    }
    fn transition_metrics_reporter(&self) -> Result<Option<SpIBinder>, BinderTransactionFailure> {
        if let Some(local) = &self.local { return local.transition_metrics_reporter().map_err(local_failure); }
        let reply = transact(&self.binder, "android.window.IWindowOrganizerController", 10, |_| Ok(()))?;
        Ok(super::activity_client::read_strong_binder_value(reply.borrowed_ref()))
    }
    fn apply_token(&self) -> Result<Option<SpIBinder>, BinderTransactionFailure> {
        if let Some(local) = &self.local { return local.apply_token().map_err(local_failure); }
        let reply = transact(&self.binder, "android.window.IWindowOrganizerController", 11, |_| Ok(()))?;
        Ok(super::activity_client::read_strong_binder_value(reply.borrowed_ref()))
    }
    fn display_area_controller(&self) -> Result<Option<crate::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerControllerReference>, BinderTransactionFailure> {
        if let Some(local) = &self.local { return local.display_area_controller().map_err(local_failure); }
        let reply = transact(&self.binder, "android.window.IWindowOrganizerController", 7, |_| Ok(()))?;
        Ok(super::activity_client::read_strong_binder_value(reply.borrowed_ref())
            .map(crate::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerControllerReference::remote))
    }
    /// Constructed by the allocating ATMS owner, not by a caller interpreting its layout.
    pub fn local(binder: SpIBinder, owner: Arc<dyn LocalWindowOrganizerController>) -> Self {
        Self { binder, local: Some(owner) }
    }
    fn remote(binder: SpIBinder) -> Self { Self { binder, local: None } }
    fn task_controller(&self)
        -> Result<Option<crate::native_activity_task_manager_framework::task_organizer::TaskOrganizerControllerReference>, BinderTransactionFailure> {
        if let Some(local) = &self.local { return local.task_controller().map_err(local_failure); }
        let reply = transact(&self.binder, "android.window.IWindowOrganizerController", 6, |_| Ok(()))?;
        Ok(super::activity_client::read_strong_binder_value(reply.borrowed_ref())
            .map(crate::native_activity_task_manager_framework::task_organizer::TaskOrganizerControllerReference::remote))
    }
    fn task_fragment_controller(&self)
        -> Result<Option<TaskFragmentOrganizerControllerReference>, BinderTransactionFailure> {
        if let Some(local) = &self.local {
            return local.task_fragment_controller().map_err(local_failure);
        }
        let reply = transact(&self.binder, "android.window.IWindowOrganizerController", 8, |_| Ok(()))?;
        Ok(super::activity_client::read_strong_binder_value(reply.borrowed_ref())
            .map(TaskFragmentOrganizerControllerReference::remote))
    }
}

/// Strong identity of the controller returned by the original WindowOrganizer getter.
#[derive(Clone)]
pub struct TaskFragmentOrganizerControllerReference {
    binder: SpIBinder,
    local: Option<Arc<dyn LocalTaskFragmentOrganizerController>>,
}
impl TaskFragmentOrganizerControllerReference {
    /// Constructed by the actual TaskFragmentOrganizerController owner.
    pub fn local(binder: SpIBinder, owner: Arc<dyn LocalTaskFragmentOrganizerController>) -> Self {
        Self { binder, local: Some(owner) }
    }
    fn remote(binder: SpIBinder) -> Self { Self { binder, local: None } }
    fn invoke(&self, organizer: Option<&SpIBinder>, unregister: bool) -> Result<(), CallbackFailure> {
        let result = if let Some(local) = &self.local {
            if unregister { local.unregister_organizer(organizer) }
            else { local.register_organizer(organizer) }.map_err(local_failure)
        } else {
            transact(&self.binder, "android.window.ITaskFragmentOrganizerController",
                u32::from(unregister), |parcel| {
                    native_binder_death::failure::write_strong_binder(parcel, organizer)
                }).map(|_| ())
        };
        result.map_err(rethrow_remote)
    }
}

static WINDOW_CONTROLLER: Mutex<Option<WindowOrganizerControllerReference>> = Mutex::new(None);
static WINDOW_CONTROLLER_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);

/// Original WindowOrganizer.shareTransactionQueue; null reply returns false,
/// and only a real nonnull reply changes the shared libgui default token.
pub fn share_transaction_queue() -> Result<bool, CallbackFailure> {
    let controller = window_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let token = controller.apply_token().map_err(rethrow_remote)?;
    let Some(token) = token else { return Ok(false); };
    crate::native_surface_control_client::Transaction::set_default_apply_token(Some(&token));
    Ok(true)
}

static TRANSITION_METRICS: Mutex<Option<Arc<TransitionMetrics>>> = Mutex::new(None);
static TRANSITION_METRICS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
/// Same original TransitionMetrics singleton, including nullable constructor reporter.
pub struct TransitionMetrics { _reporter: Option<SpIBinder> }
/// Original TransitionMetrics.getInstance eagerly preloads only this actual object.
pub fn transition_metrics_instance() -> Result<Arc<TransitionMetrics>, CallbackFailure> {
    let _monitor = TRANSITION_METRICS_MONITOR.enter();
    if let Some(instance) = TRANSITION_METRICS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
        return Ok(instance);
    }
    let controller = window_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let reporter = controller.transition_metrics_reporter().map_err(rethrow_remote)?;
    let instance = Arc::new(TransitionMetrics { _reporter: reporter });
    *TRANSITION_METRICS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(instance.clone());
    Ok(instance)
}

pub(in crate::native_activity_task_manager_framework) fn window_controller() -> Result<Option<WindowOrganizerControllerReference>, CallbackFailure> {
    // Original Singleton.get is synchronized, and a null create result is not cached.
    let _monitor = WINDOW_CONTROLLER_MONITOR.enter();
    if let Some(controller) = WINDOW_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Ok(Some(controller));
    }
    let service = super::ActivityTaskManager::get_service().map_err(CallbackFailure::new)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let controller = match service.get_window_organizer_controller() {
        Ok(value) => value,
        Err(error) if error.remote_exception => None, // Singleton.create's RemoteException catch.
        Err(error) => return Err(error.failure),
    };
    if let Some(controller) = controller.as_ref() {
        *WINDOW_CONTROLLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(controller.clone());
    }
    Ok(controller)
}

/// Original TaskOrganizer.getController: only the getter's RemoteException returns null.
/// A null WindowOrganizer Singleton dereference or another exception still escapes.
pub(in crate::native_activity_task_manager_framework) fn task_controller()
    -> Result<Option<crate::native_activity_task_manager_framework::task_organizer::TaskOrganizerControllerReference>, CallbackFailure> {
    let controller = window_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match controller.task_controller() {
        Ok(value) => Ok(value),
        Err(error) if error.remote_exception => Ok(None),
        Err(error) => Err(error.failure),
    }
}

fn task_fragment_controller() -> Result<Option<TaskFragmentOrganizerControllerReference>, CallbackFailure> {
    let controller = window_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match controller.task_fragment_controller() {
        Ok(value) => Ok(value),
        Err(error) if error.remote_exception => Ok(None), // TaskFragmentOrganizer.getController.
        Err(error) => Err(error.failure),
    }
}

pub(in crate::native_activity_task_manager_framework) fn display_area_controller() -> Result<Option<crate::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerControllerReference>, CallbackFailure> {
    let controller = window_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match controller.display_area_controller() {
        Ok(value) => Ok(value), Err(error) if error.remote_exception => Ok(None), Err(error) => Err(error.failure),
    }
}

/// TaskFragmentOrganizer.registerOrganizer; only the original RemoteException is rethrown.
pub fn register_organizer(organizer: &SpIBinder) -> Result<(), CallbackFailure> {
    task_fragment_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .invoke(Some(organizer), false)
}

/// TaskFragmentOrganizer.unregisterOrganizer, preserving the same strong callback identity.
pub fn unregister_organizer(organizer: &SpIBinder) -> Result<(), CallbackFailure> {
    task_fragment_controller()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .invoke(Some(organizer), true)
}

pub(super) fn get_remote_window_controller(binder: &SpIBinder)
    -> Result<Option<WindowOrganizerControllerReference>, BinderTransactionFailure> {
    let reply = transact(binder, "android.app.IActivityTaskManager", 65, |_| Ok(()))?;
    Ok(super::activity_client::read_strong_binder_value(reply.borrowed_ref())
        .map(WindowOrganizerControllerReference::remote))
}

fn local_failure(failure: CallbackFailure) -> BinderTransactionFailure {
    let remote_exception = native_binder_death::is_remote_callback_failure(&failure);
    BinderTransactionFailure { failure, remote_exception }
}
fn rethrow_remote(error: BinderTransactionFailure) -> CallbackFailure {
    if error.remote_exception {
        failure_sdk::rethrow_callback_failure_from_system_server(error.failure)
    } else { error.failure }
}
fn write_transition_wct(parcel: &mut BorrowedParcel<'_>,
    transaction: Option<&crate::native_window_container_transaction::WindowContainerTransaction>,
) -> Result<(), CallbackFailure> {
    crate::native_parcel_owner::typed::write_typed_object(
        parcel, transaction, 0, &|value, parcel, _| value.write_to_parcel(parcel),
    )
}

pub(in crate::native_activity_task_manager_framework) fn transact(binder: &SpIBinder, descriptor: &str, ordinal: u32,
    write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
    -> Result<binder::binder_impl::Parcel, BinderTransactionFailure> {
    let descriptor: Vec<u16> = descriptor.to_utf16_vec();
    let reply = failure_sdk::transact_with_descriptor(binder, &descriptor,
        FIRST_CALL_TRANSACTION + ordinal, 0, true, |mut parcel| write(&mut parcel))?;
    let parcel = reply.parcel.ok_or_else(|| local_failure(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, "Binder SDK returned no original synchronous reply"))))?;
    crate::native_parcel_owner::read_original_sync_exception(parcel.borrowed_ref()).map_err(|status: Status| {
        let remote_exception = native_binder_death::is_remote_aidl_exception_status(&status);
        BinderTransactionFailure { failure: failure_sdk::status_to_callback_failure(status), remote_exception }
    })?;
    Ok(parcel)
}
