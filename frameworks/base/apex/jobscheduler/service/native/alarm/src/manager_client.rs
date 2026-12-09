// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context-cached AlarmManager client for direct-listener alarms.

#[cfg(not(native_framework_libcore))]
extern crate self as native_alarm_manager_client;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_pending_intent_client;
#[cfg(not(native_framework_libcore))]
extern crate native_power_manager_interface;

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(all(target_os = "android", native_services_image))]
use native_framework::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::AIBinder;
use binder::{SpIBinder, StatusCode};
use native_binder_death::proxy;
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::{CallbackFailure, Handler};
use native_context_abi;
use crate::native_pending_intent_client::{self, NativePendingIntent};
use crate::native_power_manager_interface::write_work_source;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
#[path = "local_interface.rs"]
mod local_interface;
pub use crate::native_power_manager_interface::WorkSource;

#[repr(C)]
struct NativeAlarmListener(c_void);
#[repr(C)]
/// Opaque callback completion token supplied by AlarmManager.
pub struct NativeAlarmCompletion(c_void);

/// Direct-listener fire callback used by the narrow C ownership boundary.
pub type AlarmFireCallback = unsafe extern "C" fn(*mut c_void, *mut NativeAlarmCompletion);
/// Destructor for the context transferred with a direct listener.
pub type AlarmContextDestroy = unsafe extern "C" fn(*mut c_void);

extern "C" {
    fn native_alarm_listener_create(
        context: *mut c_void,
        on_alarm: AlarmFireCallback,
        destroy: AlarmContextDestroy,
    ) -> *mut NativeAlarmListener;
    fn native_alarm_listener_release(listener: *mut NativeAlarmListener);
    fn native_alarm_listener_binder(listener: *mut NativeAlarmListener) -> *mut AIBinder;
    fn native_alarm_completion_complete(completion: *mut NativeAlarmCompletion) -> i32;
    fn native_alarm_completion_release(completion: *mut NativeAlarmCompletion);
}

struct ManagerInner {
    service: SpIBinder,
    local: Option<LocalInterface>,
    package_name: String,
    target_sdk: i32,
    main_thread_handler: Handler,
}

/// One AlarmManager instance retaining its constructor-selected `alarm` Binder.
#[derive(Clone)]
pub struct AlarmManager(Arc<ManagerInner>);

impl AlarmManager {
    /// Retains the service selected by SystemServiceRegistry and the original Context package.
    pub fn new(
        service: SpIBinder,
        package_name: String,
        target_sdk: i32,
        main_thread_handler: Handler,
    ) -> Self {
        let local = LocalInterface::query(&service, local_interface::DESCRIPTOR);
        Self(Arc::new(ManagerInner {
            service,
            local,
            package_name,
            target_sdk,
            main_thread_handler,
        }))
    }

    /// Original PendingIntent overload: no direct-listener wrapper, heuristic window and
    /// service-side nullable-operation validation. The Context's cached local interface is
    /// invoked directly, preserving caller identity and the source PendingIntent object.
    pub fn set_inexact_repeating(
        &self,
        alarm_type: i32,
        trigger: i64,
        interval: i64,
        operation: Option<&NativePendingIntent>,
    ) -> binder::Result<()> {
        self.set_pending_intent(alarm_type, trigger, -1, interval, 0, operation)
    }

    /// Built-in condition providers and SnoozeHelper's original
    /// `setExact(RTC_WAKEUP, trigger, operation)` on this same cached manager.
    pub fn set_exact_rtc_wakeup(&self, trigger: i64,
        operation: &NativePendingIntent) -> binder::Result<()> {
        self.set_pending_intent(0, trigger, 0, 0, 0, Some(operation))
    }

    /// SnoozeHelper's distinct `setExactAndAllowWhileIdle(RTC_WAKEUP,...)` call.
    pub fn set_exact_and_allow_while_idle_rtc_wakeup(&self, trigger: i64,
        operation: &NativePendingIntent) -> binder::Result<()> {
        self.set_exact_and_allow_while_idle(0, trigger, Some(operation))
    }

    /// Original explicit alarm type, zero window, and FLAG_ALLOW_WHILE_IDLE.
    pub fn set_exact_and_allow_while_idle(&self, alarm_type: i32, trigger: i64,
        operation: Option<&NativePendingIntent>) -> binder::Result<()> {
        self.set_pending_intent(alarm_type, trigger, 0, 0, 1 << 2, operation)
    }

    fn set_pending_intent(&self, alarm_type: i32, trigger: i64, window: i64,
        interval: i64, flags: i32,
        operation: Option<&NativePendingIntent>) -> binder::Result<()> {
        let trigger = trigger.max(0);
        if let Some(local) = &self.0.local {
            unsafe extern "C" fn receive(
                output: *mut c_void,
                status: native_context_abi::StatusRef,
            ) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result = None;
            let mut operation = operation.map(NativePendingIntent::local_lease);
            let operation = operation
                .as_mut()
                .map_or(std::ptr::null_mut(), |lease| lease);
            unsafe {
                (local.table::<local_interface::LocalAlarmManager>().set)(
                    local.context(),
                    self.0.package_name.as_ptr(),
                    self.0.package_name.len(),
                    alarm_type,
                    trigger,
                    window,
                    interval,
                    flags,
                    operation,
                    (&mut result as *mut Option<binder::Result<()>>).cast(),
                    receive,
                );
            }
            return result.expect("local IAlarmManager set reply");
        }
        let descriptor: Vec<u16> = local_interface::DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.0.service,
            &descriptor,
            1,
            0,
            true,
            |mut data| {
                data.write(&self.0.package_name)?;
                data.write(&alarm_type)?;
                data.write(&trigger)?;
                data.write(&window)?;
                data.write(&interval)?;
                data.write(&flags)?;
                data.write(&i32::from(operation.is_some()))?;
                if let Some(operation) = operation {
                    data.write(&operation.as_binder())?;
                }
                data.write(&Option::<SpIBinder>::None)?;
                data.write(&Option::<String>::None)?;
                write_work_source(&mut data, None)?;
                data.write(&0_i32)
            },
        )?
        .parcel
        .expect("synchronous Alarm set reply");
        proxy::read_exception(reply.borrowed_ref())
    }

    /// Original cancel(PendingIntent) null branch uses this manager's constructor-captured
    /// target SDK, before touching its local interface or Binder service.
    pub fn cancel_pending_intent_nullable(&self, operation: Option<&NativePendingIntent>)
        -> binder::Result<()> {
        let Some(operation) = operation else {
            let message = "cancel() called with a null PendingIntent";
            if self.0.target_sdk >= 24 {
                let original = native_throwable_sdk::null_pointer_message(Some(
                    &message.to_utf16_vec()));
                return Err(native_binder_death::failure::callback_failure_with_status(original,
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some(message))));
            }
            crate::native_log_output::error(crate::native_log_output::MAIN, "AlarmManager", message);
            return Ok(());
        };
        self.cancel_pending_intent(operation)
    }

    /// Original `cancel(PendingIntent)` keeps the exact operation Binder capability and
    /// invokes `IAlarmManager.remove(operation,null)`; no listener fallback is substituted.
    pub fn cancel_pending_intent(&self, operation: &NativePendingIntent) -> binder::Result<()> {
        if let Some(local) = &self.0.local {
            unsafe extern "C" fn receive(output: *mut c_void,
                status: native_context_abi::StatusRef) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result = None;
            let mut lease = operation.local_lease();
            unsafe {
                (local.table::<local_interface::LocalAlarmManager>().cancel_operation)(
                    local.context(), &mut lease,
                    (&mut result as *mut Option<binder::Result<()>>).cast(), receive);
            }
            return result.expect("local IAlarmManager cancel PendingIntent reply");
        }
        let descriptor: Vec<u16> = local_interface::DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&self.0.service, &descriptor, 4, 0, true,
            |mut data| {
                data.write(&1_i32)?;
                data.write(&operation.as_binder())?;
                data.write(&Option::<SpIBinder>::None)
            })?
            .parcel.expect("synchronous Alarm remove reply");
        proxy::read_exception(reply.borrowed_ref())
    }

    /// ScheduleConditionProvider's original `getNextAlarmClock(currentUser)` query on this
    /// Context-cached AlarmManager.  The same-process path calls the retained Alarm owner
    /// directly; the remote path consumes the complete AlarmClockInfo parcel, including its
    /// nullable showIntent, before exposing the sole trigger-time field this caller reads.
    pub fn next_alarm_clock_time(&self, user: i32) -> binder::Result<Option<i64>> {
        if let Some(local) = &self.0.local {
            unsafe extern "C" fn receive(output: *mut c_void,
                status: native_context_abi::StatusRef, present: bool, trigger: i64) {
                let result = status.copy_result().map(|()| present.then_some(trigger));
                *output.cast::<Option<binder::Result<Option<i64>>>>() = Some(result);
            }
            let mut result = None;
            unsafe {
                (local.table::<local_interface::LocalAlarmManager>().next_alarm_time)(
                    local.context(), user,
                    (&mut result as *mut Option<binder::Result<Option<i64>>>).cast(), receive);
            }
            return result.expect("local IAlarmManager nextAlarmClock reply");
        }
        let descriptor: Vec<u16> = local_interface::DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&self.0.service, &descriptor, 7, 0, true,
            |mut data| data.write(&user))?
            .parcel.expect("synchronous Alarm getNextAlarmClock reply");
        proxy::read_exception(reply.borrowed_ref())?;
        if reply.read::<i32>().map_err(binder::Status::from)? == 0 { return Ok(None); }
        let trigger = reply.read::<i64>().map_err(binder::Status::from)?;
        match reply.read::<Option<String>>().map_err(binder::Status::from)?.as_deref() {
            None => {}
            Some("android.app.PendingIntent") => {
                if let Some(target) = reply.read::<Option<SpIBinder>>()
                    .map_err(binder::Status::from)? {
                    let _show_intent = NativePendingIntent::from_parcel_binder(target)
                        .map_err(|_| binder::Status::from(StatusCode::BAD_TYPE))?;
                }
            }
            Some(_) => return Err(binder::Status::from(StatusCode::BAD_VALUE)),
        }
        Ok(Some(trigger))
    }

    /// Original setImpl Handler overload selects the supplied Handler or this instance's
    /// separately constructed main Handler; it never captures the calling thread's Looper.
    pub fn listener_handler(&self, target: Option<&Handler>) -> Handler {
        target.unwrap_or(&self.0.main_thread_handler).clone()
    }

    /// Direct-listener wire transport, including attribution. Keep private until the
    /// original shared ListenerWrapper/executor selection is paired with its consumers.
    #[allow(clippy::too_many_arguments)]
    fn set(
        &self,
        alarm_type: i32,
        trigger: i64,
        window: i64,
        interval: i64,
        listener_tag: Option<&str>,
        listener: &AlarmListener,
        work_source: Option<&WorkSource>,
    ) -> binder::Result<()> {
        let listener = listener.binder()?;
        self.set_wire(
            alarm_type,
            trigger,
            window,
            interval,
            listener_tag,
            listener,
            work_source,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn set_wire(
        &self,
        alarm_type: i32,
        trigger: i64,
        window: i64,
        interval: i64,
        listener_tag: Option<&str>,
        listener: SpIBinder,
        work_source: Option<&WorkSource>,
    ) -> binder::Result<()> {
        let descriptor: Vec<u16> = "android.app.IAlarmManager".to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.0.service,
            &descriptor,
            1,
            0,
            true,
            |mut data| {
                data.write(&self.0.package_name)?;
                data.write(&alarm_type)?;
                data.write(&trigger.max(0))?;
                data.write(&window)?;
                data.write(&interval)?;
                data.write(&0_i32)?; // flags
                data.write(&0_i32)?; // nullable PendingIntent
                data.write(&Some(listener))?;
                data.write(&listener_tag)?;
                write_work_source(&mut data, work_source)?;
                data.write(&0_i32) // nullable AlarmClockInfo
            },
        )?
        .parcel
        .expect("synchronous Alarm set reply");
        proxy::read_exception(reply.borrowed_ref())
    }

    /// Full Handler overload: shared wrapper selection precedes set, retains the executor
    /// even on a failed set, and preserves the original optional WorkSource.
    #[allow(clippy::too_many_arguments)]
    pub fn set_listener(
        &self,
        alarm_type: i32,
        trigger: i64,
        window: i64,
        interval: i64,
        tag: Option<&str>,
        listener: &OnAlarmListener,
        handler: Option<&Handler>,
        work_source: Option<&WorkSource>,
    ) -> binder::Result<()> {
        let handler = self.listener_handler(handler);
        let listener = listener.prepare(&self.0.service, handler)?;
        self.set_wire(
            alarm_type,
            trigger,
            window,
            interval,
            tag,
            listener,
            work_source,
        )
    }

    /// Original set(type, trigger, tag, listener, Handler), including legacyExactLength.
    pub fn set_listener_legacy(
        &self,
        alarm_type: i32,
        trigger: i64,
        tag: Option<&str>,
        listener: &OnAlarmListener,
        handler: Option<&Handler>,
    ) -> binder::Result<()> {
        let window = if self.0.target_sdk < 19 { 0 } else { -1 };
        self.set_listener(alarm_type, trigger, window, 0, tag, listener, handler, None)
    }

    /// Original cancel(OnAlarmListener) resolves the same shared weak wrapper mapping.
    pub fn cancel_listener(&self, listener: &OnAlarmListener) -> binder::Result<()> {
        let error = unsafe { native_alarm_listener_wrapper_cancel(listener.as_native_handle()) };
        if error.is_null() {
            Ok(())
        } else {
            Err(native_binder_death::failure::callback_failure_to_status(
                unsafe { CallbackFailure::from_owned_handle(error) },
            ))
        }
    }

    /// AlarmManager.set's legacyExactLength belongs to this constructor-selected manager.
    pub fn set_elapsed_realtime(
        &self,
        listener: &AlarmListener,
        trigger: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        let window = if self.0.target_sdk < 19 { 0 } else { -1 };
        self.set(3, trigger, window, 0, Some(listener_tag), listener, None)
    }

    /// Schedules one exact non-wakeup elapsed-realtime direct-listener alarm.
    pub fn set_exact_elapsed_realtime(
        &self,
        listener: &AlarmListener,
        trigger: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.set(3, trigger, 0, 0, Some(listener_tag), listener, None)
    }

    /// Schedules a non-wakeup wall-clock RTC direct-listener alarm within the supplied window.
    pub fn set_window_rtc(
        &self,
        listener: &AlarmListener,
        trigger: i64,
        window: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.set(1, trigger, window, 0, Some(listener_tag), listener, None)
    }

    /// Schedules AlarmQueue's non-wakeup elapsed-realtime direct-listener window.
    pub fn set_window_elapsed_realtime(
        &self,
        listener: &AlarmListener,
        trigger: i64,
        window: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.set(3, trigger, window, 0, Some(listener_tag), listener, None)
    }

    /// DeviceIdlenessTracker's elapsed-realtime wakeup direct-listener window.
    /// The caller retains the same AlarmListener identity for cancellation.
    pub fn set_window_elapsed_realtime_wakeup(
        &self,
        listener: &AlarmListener,
        trigger: i64,
        window: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.set(2, trigger, window, 0, Some(listener_tag), listener, None)
    }

    /// Cancels the alarm registered for this direct listener identity.
    pub fn cancel(&self, listener: &AlarmListener) -> binder::Result<()> {
        let listener = listener.binder()?;
        let descriptor: Vec<u16> = "android.app.IAlarmManager".to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.0.service,
            &descriptor,
            4,
            0,
            true,
            |mut data| {
                data.write(&0_i32)?; // nullable PendingIntent
                data.write(&Some(listener))
            },
        )?
        .parcel
        .expect("synchronous Alarm remove reply");
        proxy::read_exception(reply.borrowed_ref())
    }
}

pub use native_alarm_listener_sdk::OnAlarmListener;
extern "C" {
    fn native_alarm_listener_wrapper_cancel(listener: *const c_void) -> *mut c_void;
}

/// Direct alarm listener whose callback context remains owned by its Binder lifetime.
struct ListenerInner(NonNull<NativeAlarmListener>);
unsafe impl Send for ListenerInner {}
unsafe impl Sync for ListenerInner {}
impl Drop for ListenerInner {
    fn drop(&mut self) {
        unsafe { native_alarm_listener_release(self.0.as_ptr()) };
    }
}

/// Cloneable lease on one direct-listener Binder identity.
#[derive(Clone)]
pub struct AlarmListener(Arc<ListenerInner>);
impl AlarmListener {
    fn binder(&self) -> binder::Result<SpIBinder> {
        // The bridge returns one owned BinderNDK reference to the same platform listener.
        unsafe {
            binder::unstable_api::new_spibinder(native_alarm_listener_binder(self.0 .0.as_ptr()))
        }
        .ok_or_else(|| StatusCode::NO_MEMORY.into())
    }
    /// # Safety
    /// `context` must match `on_alarm` and `destroy`; ownership transfers on success only.
    pub unsafe fn create(
        context: *mut c_void,
        on_alarm: AlarmFireCallback,
        destroy: AlarmContextDestroy,
    ) -> Option<Self> {
        NonNull::new(native_alarm_listener_create(context, on_alarm, destroy))
            .map(|listener| Self(Arc::new(ListenerInner(listener))))
    }
}

/// In-flight IAlarmCompleteListener receipt; drop acknowledges completion exactly once.
pub struct AlarmCompletion(NonNull<NativeAlarmCompletion>);
unsafe impl Send for AlarmCompletion {}
impl AlarmCompletion {
    /// # Safety
    /// `raw` must be the non-null token delivered to the matching alarm callback, once.
    pub unsafe fn from_raw(raw: *mut NativeAlarmCompletion) -> Option<Self> {
        NonNull::new(raw).map(Self)
    }
}
impl Drop for AlarmCompletion {
    fn drop(&mut self) {
        unsafe {
            let _ = native_alarm_completion_complete(self.0.as_ptr());
            native_alarm_completion_release(self.0.as_ptr());
        }
    }
}
