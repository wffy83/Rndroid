// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android process construction boundary for the existing platform libbinder owner.
//!
//! The no-Zygote product configures the selected process profile first, installs libbinder's
//! process-global transaction callbacks, and starts the unique pool before preparing its main
//! Looper. This module enforces that order through a narrow C ABI; it does not implement another
//! Binder runtime or pool.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::io;
use std::marker::PhantomData;
use std::rc::Rc;
#[cfg(native_framework_libcore)]
pub use crate::native_framework_binder::{
    BinderCallingIdentity, calling_uid, clear_calling_identity, restore_calling_identity,
};
#[cfg(not(native_framework_libcore))]
pub use native_framework_binder_client::{
    BinderCallingIdentity, calling_uid, clear_calling_identity, restore_calling_identity,
};
#[cfg(native_framework_libcore)]
use crate::native_binder_work_source::{self as work_source, thread_local_work_source::ThreadLocalWorkSource};
#[cfg(not(native_framework_libcore))]
mod work_source_abi;
#[cfg(not(native_framework_libcore))]
use work_source_abi::WorkSourceScope;

/// Android 14 SystemServer's Binder driver thread maximum.
pub const SYSTEM_SERVER_MAX_BINDER_THREADS: u32 = 31;
/// `IPCThreadState::kUnsetWorkSource`, used when no UID is attributed to the current work.
pub const UNSET_WORK_SOURCE_UID: i32 = -1;

extern "C" {
    #[cfg(not(native_framework_libcore))]
    fn native_binder_work_source_enter(uid: i32, scope: *mut WorkSourceScope);
    #[cfg(not(native_framework_libcore))]
    fn native_binder_work_source_leave(scope: *const WorkSourceScope);
    #[cfg(not(native_framework_libcore))]
    fn native_binder_transaction_enter(serving_stack_pointer: usize) -> bool;
    #[cfg(not(native_framework_libcore))]
    fn native_binder_transaction_leave(serving_stack_pointer: usize) -> bool;
    #[cfg(not(native_framework_libcore))]
    fn native_binder_thread_work_source_uid() -> i32;
    #[cfg(not(native_framework_libcore))]
    fn native_binder_work_source_propagation_enabled() -> bool;
    fn native_binder_process_configure_system_server(max_threads: u32) -> i32;
    fn native_binder_process_configure_application() -> i32;
    fn native_binder_process_begin_transaction_callback_registration() -> i32;
    fn native_binder_process_complete_transaction_callback_registration() -> i32;
    fn native_binder_process_fail_transaction_callback_registration();
    fn native_binder_process_start_thread_pool() -> i32;
    fn native_binder_process_stop_process() -> i32;
    fn native_binder_process_ensure_system_server_ready() -> i32;
    fn native_binder_process_ensure_application_ready() -> i32;
    fn native_binder_process_background_scheduling_disabled() -> bool;
    fn native_binder_process_thread_pool_started() -> bool;
    fn native_binder_process_max_total_thread_count() -> u32;
    #[cfg(target_os = "android")]
    fn native_binder_process_get_thread_strict_mode_policy() -> i32;
    #[cfg(target_os = "android")]
    fn native_binder_process_set_thread_strict_mode_policy(policy: i32);
    #[cfg(target_os = "android")]
    fn native_binder_process_set_calling_work_source_uid(uid: i32) -> i64;
    #[cfg(target_os = "android")]
    fn native_binder_process_restore_calling_work_source(token: i64);
    fn native_binder_process_flush_pending_commands();
    fn native_binder_process_block_until_thread_available();
    fn native_binder_process_serving_stack_pointer() -> usize;
    fn native_binder_process_get_calling_pid() -> i32;
    fn native_binder_process_is_directly_handling_transaction() -> bool;
}

fn binder_status(status: i32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.saturating_abs()))
    }
}

/// Main-thread registration interval for libbinder's process-global transaction callbacks.
///
/// The actual callbacks remain owned by StrictMode/libbinder. Dropping this value without
/// completing registration permanently fails Binder setup, because a partially initialized
/// process cannot safely start a pool and accept transactions.
#[must_use = "transaction callback registration must complete before starting Binder"]
pub struct BinderTransactionCallbackRegistration {
    completed: bool,
    _main_thread: PhantomData<Rc<()>>,
}

impl BinderTransactionCallbackRegistration {
    /// Commits successful registration of the one static callback table.
    pub fn complete(mut self) -> io::Result<()> {
        let result = binder_status(unsafe {
            native_binder_process_complete_transaction_callback_registration()
        });
        if result.is_ok() {
            self.completed = true;
        }
        result
    }
}

impl Drop for BinderTransactionCallbackRegistration {
    fn drop(&mut self) {
        if !self.completed {
            unsafe { native_binder_process_fail_transaction_callback_registration() };
        }
    }
}

/// Scoped attribution in the original process-shared `ThreadLocalWorkSource` TLS.
///
/// Handler dispatch uses this to carry the UID captured by the producer thread across the queue,
/// The Framework remote-proxy listener separately propagates non-UID_NONE values at transact;
/// this scope itself does not modify `IPCThreadState` or NDK/HAL transaction attribution.
pub struct BinderCallingWorkSource {
    #[cfg(native_framework_libcore)]
    token: i64,
    #[cfg(not(native_framework_libcore))]
    scope: WorkSourceScope,
    _thread_affinity: PhantomData<Rc<()>>,
}

impl BinderCallingWorkSource {
    /// Sets the UID attributed to subsequent work and retains the exact restoration token.
    pub fn set(uid: i32) -> Self {
        #[cfg(native_framework_libcore)]
        return Self { token: ThreadLocalWorkSource::set_uid(uid), _thread_affinity: PhantomData };
        #[cfg(not(native_framework_libcore))]
        {
            let mut scope = WorkSourceScope::default();
            // Paired stack storage is live and restored on this same thread.
            unsafe { native_binder_work_source_enter(uid, &mut scope) };
            Self { scope, _thread_affinity: PhantomData }
        }
    }
}

impl Drop for BinderCallingWorkSource {
    fn drop(&mut self) {
        #[cfg(native_framework_libcore)]
        ThreadLocalWorkSource::restore(self.token);
        #[cfg(not(native_framework_libcore))]
        unsafe { native_binder_work_source_leave(&self.scope) };
    }
}

/// Original ThreadLocalWorkSource.setUid: publishes this execution thread's UID until
/// another explicit setter or thread exit. Unlike a Binder transaction scope, it does
/// not restore the old value before that thread's uncaught-exception boundary.
pub fn set_thread_work_source_uid(uid: i32) -> i32 {
    #[cfg(native_framework_libcore)]
    return ThreadLocalWorkSource::set_uid(uid) as i32;
    #[cfg(not(native_framework_libcore))]
    {
        let mut scope = WorkSourceScope::default();
        unsafe { native_binder_work_source_enter(uid, &mut scope) };
        scope.previous_thread_uid
    }
}

/// Scoped equivalent of Java Binder's `execTransact` transaction-entry context.
///
/// The original UID/PID are captured before owner code can clear Binder identity. For a real
/// inbound transaction its UID remains the thread-local work source for the complete call, so
/// Handler posts and nested outgoing Binder calls retain AOSP attribution. The libbinder serving
/// stack marker distinguishes a new nested transaction from a Rust local-interface call; local
/// calls do not pass through `execTransact` and therefore retain the current thread-local value.
pub struct BinderTransactionContext {
    calling_uid: u32,
    calling_pid: i32,
    _entry: Option<BinderTransactionEntry>,
}

struct BinderTransactionEntry {
    serving_stack_pointer: usize,
    work_source: Option<BinderCallingWorkSource>,
}

impl Drop for BinderTransactionEntry {
    fn drop(&mut self) {
        drop(self.work_source.take());
        #[cfg(native_framework_libcore)]
        let restored = work_source::transaction_leave(self.serving_stack_pointer);
        #[cfg(not(native_framework_libcore))]
        let restored = unsafe { native_binder_transaction_leave(self.serving_stack_pointer) };
        assert!(restored, "Binder transaction serving-stack scope mismatch");
    }
}

/// Original Binder.getCallingPid without entering a new transaction/work-source scope.
pub fn calling_pid() -> i32 {
    unsafe { native_binder_process_get_calling_pid() }
}

/// Original Binder.isDirectlyHandlingTransaction, including nested HwBinder precedence.
/// This only observes the mature process thread state; it does not enter a new scope.
pub fn is_directly_handling_transaction() -> bool {
    unsafe { native_binder_process_is_directly_handling_transaction() }
}

impl BinderTransactionContext {
    /// Captures the current Binder caller and enters its transaction work-source scope.
    pub fn capture() -> Self {
        let calling_uid = calling_uid();
        let calling_pid = unsafe { native_binder_process_get_calling_pid() };
        let serving_stack_pointer = unsafe { native_binder_process_serving_stack_pointer() };
        Self::from_captured(calling_uid, calling_pid, serving_stack_pointer)
    }

    fn from_captured(calling_uid: u32, calling_pid: i32, serving_stack_pointer: usize) -> Self {
        #[cfg(native_framework_libcore)]
        let is_new_transaction_entry = work_source::transaction_enter(serving_stack_pointer);
        #[cfg(not(native_framework_libcore))]
        let is_new_transaction_entry = unsafe { native_binder_transaction_enter(serving_stack_pointer) };
        let entry = is_new_transaction_entry.then(|| {
            BinderTransactionEntry {
                serving_stack_pointer,
                // Android UIDs occupy the non-negative Java int range. The cast matches Binder's
                // native jint boundary and preserves the exact bit pattern if that invariant
                // breaks.
                work_source: Some(BinderCallingWorkSource::set(calling_uid as i32)),
            }
        });
        Self {
            calling_uid,
            calling_pid,
            _entry: entry,
        }
    }

    /// Binder calling UID captured at transaction entry.
    pub fn calling_uid(&self) -> u32 {
        self.calling_uid
    }

    /// Binder calling PID captured at transaction entry (`0` for a one-way call).
    pub fn calling_pid(&self) -> i32 {
        self.calling_pid
    }
}

/// Original Binder.getThreadStrictModePolicy, reading the same IPCThreadState
/// word that mature Parcel.writeInterfaceToken propagates, not BlockGuard TLS.
#[cfg(target_os = "android")]
pub fn thread_strict_mode_policy() -> i32 {
    unsafe { native_binder_process_get_thread_strict_mode_policy() }
}

/// Original Binder.setThreadStrictModePolicy; no policy state or validation is added.
#[cfg(target_os = "android")]
pub fn set_thread_strict_mode_policy(policy: i32) {
    unsafe { native_binder_process_set_thread_strict_mode_policy(policy) }
}

/// Clears the original IPCThreadState work-source UID AND propagation bit;
/// returns its original restoration token. Separate from ThreadLocalWorkSource.
#[cfg(target_os = "android")]
pub fn clear_native_calling_work_source() -> i64 {
    unsafe { native_binder_process_set_calling_work_source_uid(UNSET_WORK_SOURCE_UID) }
}

/// Restores both original native work-source fields from the same thread's token.
#[cfg(target_os = "android")]
pub fn restore_native_calling_work_source(token: i64) {
    unsafe { native_binder_process_restore_calling_work_source(token) }
}

/// Flushes pending outgoing Binder commands before an AsyncTask worker becomes idle.
pub fn flush_pending_commands() {
    unsafe { native_binder_process_flush_pending_commands() }
}

/// Original Binder.blockUntilThreadAvailable, using the existing libbinder pool.
/// Watchdog calls this on its monitor thread; it neither starts nor substitutes a pool.
pub fn block_until_thread_available() {
    unsafe { native_binder_process_block_until_thread_available() }
}

/// Returns system_server's current ThreadLocalWorkSource UID.
pub fn calling_work_source_uid() -> i32 {
    #[cfg(native_framework_libcore)]
    return ThreadLocalWorkSource::get_uid();
    #[cfg(not(native_framework_libcore))]
    unsafe { native_binder_thread_work_source_uid() }
}

/// Process-global operations delegated to platform libbinder's `ProcessState`/`IPCThreadState`.
pub struct BinderProcess;

impl BinderProcess {
    /// Configures API-34 SystemServer before callbacks, Binder threads, or an IPC thread state.
    ///
    /// Framework BinderProxy owns outgoing warning policy separately. Incoming calls always
    /// run at foreground priority, and the driver
    /// maximum is raised to 31 before the unique pool starts.
    pub fn configure_system_server() -> io::Result<()> {
        binder_status(unsafe {
            native_binder_process_configure_system_server(SYSTEM_SERVER_MAX_BINDER_THREADS)
        })
    }

    /// Configures one specialized Native application process with libbinder's AOSP defaults.
    pub fn configure_application() -> io::Result<()> {
        binder_status(unsafe { native_binder_process_configure_application() })
    }

    /// Opens the only legal interval for installing libbinder transaction callbacks.
    ///
    /// The caller must invoke the original callback owner synchronously on this thread and call
    /// [`BinderTransactionCallbackRegistration::complete`] only after that owner succeeds.
    pub fn begin_transaction_callback_registration(
    ) -> io::Result<BinderTransactionCallbackRegistration> {
        binder_status(unsafe { native_binder_process_begin_transaction_callback_registration() })?;
        Ok(BinderTransactionCallbackRegistration {
            completed: false,
            _main_thread: PhantomData,
        })
    }

    /// Matches `AppRuntime.onZygoteInit/onStarted` after process callback registration.
    ///
    /// Repeated, unconfigured, callback-incomplete, or externally pre-started attempts fail
    /// closed instead of silently adopting an unknown Binder pool.
    pub fn start_for_app_process() -> io::Result<()> {
        binder_status(unsafe { native_binder_process_start_thread_pool() })
    }

    /// Matches `AppRuntime.onStarted/onExit` when the application main path returns.
    ///
    /// `IPCThreadState::stopProcess` flushes pending commands and closes the shared driver fd;
    /// libbinder remains the authority for pool exit and peer death delivery.
    pub fn stop_for_app_process() -> io::Result<()> {
        binder_status(unsafe { native_binder_process_stop_process() })
    }

    /// Requires the complete SystemServer callback/pool/scheduler topology.
    pub fn ensure_system_server_ready() -> io::Result<()> {
        binder_status(unsafe { native_binder_process_ensure_system_server_ready() })
    }

    /// Requires the complete Native application callback/pool topology.
    pub fn ensure_application_ready() -> io::Result<()> {
        binder_status(unsafe { native_binder_process_ensure_application_ready() })
    }

    /// Mirrors installation/removal of Binder's process-global work-source transact listener.
    ///
    /// BinderCallsStatsService owns the AOSP construction-time decision and must call this at the
    /// same system-services-ready boundary; Binder pool startup alone does not enable it.
    #[cfg(native_framework_libcore)]
    pub fn set_work_source_propagation_enabled(enabled: bool) -> io::Result<()> {
        binder_status(work_source::set_propagation(enabled))
    }

    /// Returns whether outgoing Binder calls propagate ThreadLocalWorkSource in this process.
    pub fn work_source_propagation_enabled() -> bool {
        #[cfg(native_framework_libcore)]
        return work_source::propagation_enabled();
        #[cfg(not(native_framework_libcore))]
        unsafe { native_binder_work_source_propagation_enabled() }
    }

    /// Returns whether libbinder's process pool has been started.
    pub fn thread_pool_started() -> bool {
        unsafe { native_binder_process_thread_pool_started() }
    }

    /// Returns whether incoming Binder work is protected from background scheduling.
    pub fn background_scheduling_disabled() -> bool {
        unsafe { native_binder_process_background_scheduling_disabled() }
    }

    /// Returns libbinder's maximum joined thread count for topology verification.
    pub fn max_total_thread_count() -> u32 {
        unsafe { native_binder_process_max_total_thread_count() }
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;

    #[test]
    fn framework_parcel_strings_match_aosp_coretests() {
        use binder::binder_impl::Parcel;
        use native_binder_death::proxy::{read_string8_utf16, read_string16,
            write_string8_utf16, write_string16};
        // frameworks/base/core/tests/coretests/src/android/os/ParcelTest.java::testStrings.
        // Keep the original sequence: mixed encodings in one Parcel also checks cursor advance.
        let values: Vec<Option<Vec<u16>>> = [None, Some(""), Some("abc\0def"),
            Some("com.example.typical_package_name"), Some("從不喜歡孤單一個 - 蘇永康／吳雨霏"),
            Some("example")].into_iter().map(|s| s.map(|s| s.to_utf16_vec())).collect();
        let mut parcel = Parcel::new();
        for value in &values {
            write_string8_utf16(&mut parcel.borrowed(), value.as_deref()).unwrap();
            write_string16(&mut parcel.borrowed(), value.as_deref()).unwrap();
        }
        unsafe { parcel.set_data_position(0).unwrap(); }
        for value in values {
            assert_eq!(read_string8_utf16(&parcel.borrowed()), value);
            assert_eq!(read_string16(&parcel.borrowed()), value);
        }
    }

    #[test]
    fn system_server_setup_uses_one_ordered_platform_pool() {
        BinderProcess::configure_system_server().unwrap();
        let callbacks = BinderProcess::begin_transaction_callback_registration().unwrap();
        callbacks.complete().unwrap();
        BinderProcess::start_for_app_process().unwrap();
        BinderProcess::ensure_system_server_ready().unwrap();
        assert!(BinderProcess::thread_pool_started());
        assert!(BinderProcess::background_scheduling_disabled());
        assert_eq!(
            BinderProcess::max_total_thread_count(),
            SYSTEM_SERVER_MAX_BINDER_THREADS
        );
    }

    #[test]
    fn calling_identity_and_work_source_scopes_restore_thread_state() {
        let identity = clear_calling_identity();
        restore_calling_identity(identity);

        assert_eq!(calling_work_source_uid(), UNSET_WORK_SOURCE_UID);
        {
            let _work_source = BinderCallingWorkSource::set(10_123);
            assert_eq!(calling_work_source_uid(), 10_123);
            {
                let _cleared = BinderCallingWorkSource::set(UNSET_WORK_SOURCE_UID);
                assert_eq!(calling_work_source_uid(), UNSET_WORK_SOURCE_UID);
            }
            assert_eq!(calling_work_source_uid(), 10_123);
        }
        assert_eq!(calling_work_source_uid(), UNSET_WORK_SOURCE_UID);
        // Original Native AIDL error ingress must retain a real exception, not an NDK
        // description string. In particular SSE.toString adds code; getMessage does not.
        use native_binder_death::proxy::project_native_aidl_status;
        use native_throwable_print_abi::LocalExceptionReadout;
        let status = project_native_aidl_status(binder::Status::new_service_specific_error_str(
            23, Some("denied")));
        assert_eq!(status.service_specific_error(), 23);
        assert_eq!(status.exception_message(), "denied");
        let original = status.local_exception().unwrap();
        let (object, _, _, release) = original.clone().into_raw_parts();
        unsafe {
            let operations = &*original.readout().cast::<LocalExceptionReadout>();
            let view = operations.leaf_view.unwrap()(object);
            assert_eq!((*view.description).message().unwrap(), "denied".to_utf16_vec());
            let text = native_throwable_text_abi::native_throwable_message_described(
                object, operations.describe.unwrap());
            assert_eq!(text.code, 0);
            assert_eq!(String::from_utf16(std::slice::from_raw_parts(text.units, text.length)).unwrap(),
                "android.os.ServiceSpecificException: denied (code 23)");
            native_throwable_text_abi::native_throwable_text_release(text);
            let status = project_native_aidl_status(status);
            let retained = status.local_exception().unwrap();
            let (same_object, _, _, release_same) = retained.clone().into_raw_parts();
            assert_eq!(operations.leaf_view.unwrap()(object).shared_root,
                (*retained.readout().cast::<LocalExceptionReadout>()).leaf_view.unwrap()(same_object).shared_root);
            release_same(same_object);
            release(object);
        }
    }

    #[test]
    fn local_direct_call_does_not_replace_thread_local_work_source() {
        use binder::Interface;
        use native_framework_binder_client::{attach_interface, LocalInterface};
        use std::{ffi::c_void, sync::{Arc, atomic::{AtomicUsize, Ordering}}};

        let _outer = BinderCallingWorkSource::set(7_002);
        let local = BinderTransactionContext::capture();
        assert_eq!(local.calling_uid(), calling_uid());
        assert_eq!(local.calling_pid(), calling_pid());
        assert_eq!(calling_work_source_uid(), 7_002);

        // Exercise the actual shared owner through its C ABI, not a second test-only registry.
        // The trivial Binder's canonical descriptor is empty. The integer return checks direct
        // result delivery only; this is not StatsManager permission/remote-wire verification.
        #[repr(C)]
        struct Table { call: unsafe extern "C" fn(*mut c_void) -> i32 }
        struct Context {
            drops: Arc<AtomicUsize>,
            reentries: Arc<AtomicUsize>,
            binder: binder::WpIBinder,
            result: i32,
        }
        unsafe extern "C" fn call(context: *mut c_void) -> i32 {
            assert_eq!(calling_work_source_uid(), 7_002);
            (*context.cast::<Context>()).result
        }
        unsafe extern "C" fn release(context: *mut c_void) {
            let context = Box::from_raw(context.cast::<Context>());
            // Replacement/releasing a cached old interface may reenter queryLocalInterface.
            // A runtime holding its attachment mutex across release would deadlock here.
            if let Some(binder) = context.binder.promote() {
                assert!(LocalInterface::query(&binder, "").is_some());
                context.reentries.fetch_add(1, Ordering::SeqCst);
            }
            context.drops.fetch_add(1, Ordering::SeqCst);
        }
        static TABLE: Table = Table { call };
        let drops = Arc::new(AtomicUsize::new(0));
        let reentries = Arc::new(AtomicUsize::new(0));
        let mut binder = binder::binder_impl::Binder::new(()).as_binder();
        assert!(LocalInterface::query(&binder, "").is_none());
        // A value writer can fail before BinderProxy.transact. Reuse this real Binder fixture
        // to check that the shared typed entry keeps the producer's exception, rather than
        // returning an UNKNOWN_TRANSACTION reply from this otherwise empty Binder.
        let failure = native_binder_death::proxy::project_native_aidl_status(
            binder::Status::new_service_specific_error_str(23, Some("value write failed")));
        let error = match native_binder_death::proxy::transact_with_descriptor_typed(
            &binder, &[], 1, 0, true, |mut parcel| {
                parcel.write(&17_i32)?;
                Err(failure)
            }) {
                Err(error) => error,
                Ok(_) => panic!("writer must fail before transact"),
            };
        assert_eq!(error.service_specific_error(), 23);
        assert_eq!(error.exception_message(), "value write failed");
        assert!(error.local_exception().is_some());
        {
            let mut attach = |result| {
                let context = Box::new(Context { drops: drops.clone(), reentries: reentries.clone(),
                    binder: binder.downgrade(), result });
                assert!(unsafe { attach_interface(&binder, "", Box::into_raw(context).cast(),
                    (&TABLE as *const Table).cast(), release) });
            };
            attach(-1);
            attach(-2); // Previous unleased attachment is released outside the runtime lock.
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(reentries.load(Ordering::SeqCst), 1);
        assert!(LocalInterface::query(&binder, "other").is_none());
        let first = LocalInterface::query(&binder, "").unwrap();
        assert_eq!(unsafe { (first.table::<Table>().call)(first.context()) }, -2);
        let context = Box::new(Context { drops: drops.clone(), reentries: reentries.clone(),
            binder: binder.downgrade(), result: -3 });
        assert!(unsafe { attach_interface(&binder, "", Box::into_raw(context).cast(),
            (&TABLE as *const Table).cast(), release) });
        let last = LocalInterface::query(&binder, "").unwrap();
        drop(binder); // Both interface leases retain the original Binder, not just a weak owner.
        assert_eq!(unsafe { (first.table::<Table>().call)(first.context()) }, -2);
        assert_eq!(unsafe { (last.table::<Table>().call)(last.context()) }, -3);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        drop(first);
        assert_eq!(drops.load(Ordering::SeqCst), 2);
        drop(last);
        assert_eq!(drops.load(Ordering::SeqCst), 3);
        assert_eq!(calling_work_source_uid(), 7_002);
    }
}
