// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/alarm/Alarm.java
// Copyright (C) 2020 The Android Open Source Project

//! API-34 IAlarmManager Binder transaction body on the original Alarm owner.
#![allow(missing_docs, clippy::too_many_arguments)]

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_power_manager_interface;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_alarm::local_interface::{LocalAlarmManager, NextAlarmResult, SetResult, DESCRIPTOR as LOCAL_DESCRIPTOR};
use crate::native_alarm::{
    AlarmClockInfo, AlarmError, CallerIdentity, NativeAlarmBinderService,
    NativeAlarmManagerService, SetAlarmRequest,
};
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{
    declare_binder_interface, BinderFeatures, ExceptionCode, Interface, SpIBinder, Status,
    StatusCode,
};
use native_framework::native_binder_death::proxy;
use native_binder_process::BinderTransactionContext;
use native_framework::native_context_abi::StatusRef;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_pending_intent_client::NativePendingIntent;
use native_power_manager_interface::{read_work_source, write_work_source, WorkSource};
use std::ffi::c_void;
use std::sync::Arc;

const SET: TransactionCode = FIRST_CALL_TRANSACTION;
const SET_TIME: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const SET_TIME_ZONE: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const REMOVE: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const REMOVE_ALL: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const GET_NEXT_WAKE_FROM_IDLE_TIME: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const GET_NEXT_ALARM_CLOCK: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const CAN_SCHEDULE_EXACT_ALARMS: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const HAS_SCHEDULE_EXACT_ALARM: TransactionCode = FIRST_CALL_TRANSACTION + 8;
const GET_CONFIG_VERSION: TransactionCode = FIRST_CALL_TRANSACTION + 9;
const DESCRIPTOR: &str = "android.app.IAlarmManager";

pub struct AlarmSetWire {
    calling_package: Option<String>,
    alarm_type: i32,
    trigger: i64,
    window: i64,
    interval: i64,
    flags: i32,
    operation: Option<SpIBinder>,
    listener: Option<SpIBinder>,
    listener_tag: Option<String>,
    work_source: Option<WorkSource>,
    alarm_clock: Option<AlarmClockInfo>,
}

pub trait AlarmManagerBinder: Interface {
    fn set(&self, request: AlarmSetWire) -> binder::Result<()>;
    fn set_time(&self, millis: i64) -> binder::Result<bool>;
    fn set_time_zone(&self, zone: Option<String>) -> binder::Result<()>;
    fn remove(
        &self,
        operation: Option<SpIBinder>,
        listener: Option<SpIBinder>,
    ) -> binder::Result<()>;
    fn remove_all(&self, package: Option<String>) -> binder::Result<()>;
    fn get_next_wake_from_idle_time(&self) -> binder::Result<i64>;
    fn get_next_alarm_clock(&self, user: i32) -> binder::Result<Option<AlarmClockInfo>>;
    fn can_schedule_exact_alarms(&self, package: Option<String>) -> binder::Result<bool>;
    fn has_schedule_exact_alarm(&self, package: Option<String>, user: i32) -> binder::Result<bool>;
    fn get_config_version(&self) -> binder::Result<i32>;
}

declare_binder_interface! {
    AlarmManagerBinder["android.app.IAlarmManager"] {
        native: BnAlarmManagerBinder(on_transact),
        proxy: BpAlarmManagerBinder {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

pub(crate) fn new_binder(owner: Arc<NativeAlarmManagerService>) -> SpIBinder {
    let binder = BnAlarmManagerBinder::new_binder(
        NativeAlarmBinderService::new(owner.clone()),
        BinderFeatures::default(),
    )
    .as_binder();
    unsafe extern "C" fn release(context: *mut c_void) {
        drop(Arc::from_raw(context.cast::<NativeAlarmManagerService>()));
    }
    unsafe extern "C" fn set(
        context: *mut c_void,
        package: *const u8,
        length: usize,
        alarm_type: i32,
        trigger: i64,
        window: i64,
        interval: i64,
        flags: i32,
        operation: *mut native_framework::native_pending_intent_client::NativePendingIntentLocalLease,
        output: *mut c_void,
        complete: SetResult,
    ) {
        let package =
            String::from_utf8_unchecked(std::slice::from_raw_parts(package, length).to_vec());
        let operation = if operation.is_null() {
            None
        } else {
            Some(NativePendingIntent::from_local_lease(std::ptr::read(
                operation,
            )))
        };
        let transaction = BinderTransactionContext::capture();
        let request = SetAlarmRequest {
            alarm_type,
            trigger_at_time_millis: trigger,
            window_length_millis: window,
            interval_millis: interval,
            flags,
            operation,
            direct_listener: None,
            listener_tag: None,
            work_source: None,
            alarm_clock: None,
        };
        let status = match (*context.cast::<NativeAlarmManagerService>())
            .set(caller(&transaction, package), request)
        {
            Ok(()) => Status::ok(),
            Err(error) => alarm_status(error),
        };
        complete(output, StatusRef::borrow(&status));
    }
    unsafe extern "C" fn next_alarm_time(context: *mut c_void, user: i32,
        output: *mut c_void, complete: NextAlarmResult) {
        let transaction = BinderTransactionContext::capture();
        let result = (*context.cast::<NativeAlarmManagerService>())
            .next_alarm_clock_for_caller(caller(&transaction, String::new()), user);
        match result {
            Ok(alarm) => {
                let status = Status::ok();
                complete(output, StatusRef::borrow(&status), alarm.is_some(),
                    alarm.as_ref().map_or(0, AlarmClockInfo::trigger_wall_time_millis));
            }
            Err(error) => {
                let status = alarm_status(error);
                complete(output, StatusRef::borrow(&status), false, 0);
            }
        }
    }
    unsafe extern "C" fn cancel_operation(context: *mut c_void,
        operation: *mut native_framework::native_pending_intent_client::NativePendingIntentLocalLease,
        output: *mut c_void, complete: SetResult) {
        let operation = NativePendingIntent::from_local_lease(std::ptr::read(operation));
        let _transaction = BinderTransactionContext::capture();
        let status = match (*context.cast::<NativeAlarmManagerService>())
            .remove_pair(Some(operation.as_binder()), None) {
            Ok(()) => Status::ok(),
            Err(error) => alarm_status(error),
        };
        complete(output, StatusRef::borrow(&status));
    }
    static LOCAL_TABLE: LocalAlarmManager = LocalAlarmManager {
        set, next_alarm_time, cancel_operation,
    };
    assert!(unsafe {
        native_framework::native_framework_binder_client::attach_interface(
            &binder,
            LOCAL_DESCRIPTOR,
            Arc::into_raw(owner).cast_mut().cast(),
            (&LOCAL_TABLE as *const LocalAlarmManager).cast(),
            release,
        )
    });
    binder
}

fn original_status(status: &Status) -> Status {
    let message = status.exception_message();
    let mut copy = Status::from_ndk_fields(
        status.exception_code() as i32,
        status.raw_transaction_error(),
        status.service_specific_error(),
        Some(&message),
        status.transaction_request_size(),
    );
    if let Some(local) = status.local_exception() {
        copy = copy.with_local_exception(local.clone());
    }
    copy
}

pub fn alarm_status(error: AlarmError) -> Status {
    let message = error.to_string();
    match &error {
        AlarmError::Original(original) => {
            native_framework::native_binder_death::failure::callback_failure_to_status(original.clone())
        }
        AlarmError::InvalidArgument(_) => {
            Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT, Some(&message))
        }
        AlarmError::Security(_) => {
            Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(&message))
        }
        AlarmError::Receiver(status)
        | AlarmError::Power(status)
        | AlarmError::Framework(status)
        | AlarmError::Package(status)
        | AlarmError::ActivityManager(status)
        | AlarmError::DeviceIdle(status) => original_status(status),
        AlarmError::PendingIntent(
            native_framework::native_pending_intent_client::PendingIntentClientError::BinderFailure { cause, .. },
        )
        | AlarmError::PendingIntent(
            native_framework::native_pending_intent_client::PendingIntentClientError::CanceledRemote(cause),
        ) => original_status(cause),
        AlarmError::Broadcast(native_framework::native_activity_thread_runtime::BroadcastSendError::Exception(
            status,
        )) => original_status(status),
        _ => Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&message)),
    }
}

fn caller(transaction: &BinderTransactionContext, package_name: String) -> CallerIdentity {
    CallerIdentity {
        uid: transaction.calling_uid() as i32,
        pid: transaction.calling_pid(),
        package_name,
    }
}

impl Interface for NativeAlarmBinderService {}
impl AlarmManagerBinder for NativeAlarmBinderService {
    fn set(&self, request: AlarmSetWire) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let package = request.calling_package.ok_or_else(|| {
            Status::new_exception_str(
                binder::ExceptionCode::SECURITY,
                Some(&format!(
                    "Package null does not belong to the calling uid {}",
                    transaction.calling_uid()
                )),
            )
        })?;
        let operation = request
            .operation
            .map(NativePendingIntent::from_parcel_binder)
            .transpose()
            .map_err(|error| {
                Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_STATE,
                    Some(&error.to_string()),
                )
            })?;
        self.set(
            caller(&transaction, package),
            SetAlarmRequest {
                alarm_type: request.alarm_type,
                trigger_at_time_millis: request.trigger,
                window_length_millis: request.window,
                interval_millis: request.interval,
                flags: request.flags,
                operation,
                direct_listener: request.listener,
                listener_tag: request.listener_tag,
                work_source: request.work_source,
                alarm_clock: request.alarm_clock,
            },
        )
        .map_err(alarm_status)
    }

    fn set_time(&self, millis: i64) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.set_time(caller(&transaction, String::new()), millis)
            .map_err(alarm_status)
    }

    fn set_time_zone(&self, zone: Option<String>) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.set_time_zone(
            caller(&transaction, String::new()),
            zone.as_deref().unwrap_or(""),
        )
        .map_err(alarm_status)
    }

    fn remove(
        &self,
        operation: Option<SpIBinder>,
        listener: Option<SpIBinder>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.remove(operation, listener).map_err(alarm_status)
    }

    fn remove_all(&self, package: Option<String>) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let package = match package {
            Some(package) => package,
            None if transaction.calling_uid() == 1000 => "null".to_owned(),
            None => {
                return Err(Status::new_exception_str(
                    binder::ExceptionCode::SECURITY,
                    Some(&format!(
                        "Package null does not belong to the calling uid {}",
                        transaction.calling_uid()
                    )),
                ))
            }
        };
        self.remove_all(caller(&transaction, package))
            .map_err(alarm_status)
    }

    fn get_next_wake_from_idle_time(&self) -> binder::Result<i64> {
        let _transaction = BinderTransactionContext::capture();
        self.get_next_wake_from_idle_time().map_err(alarm_status)
    }

    fn get_next_alarm_clock(&self, user: i32) -> binder::Result<Option<AlarmClockInfo>> {
        let transaction = BinderTransactionContext::capture();
        self.get_next_alarm_clock(caller(&transaction, String::new()), user)
            .map_err(alarm_status)
    }

    fn can_schedule_exact_alarms(&self, package: Option<String>) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        let package = package.ok_or_else(|| {
            Status::new_exception_str(
                binder::ExceptionCode::SECURITY,
                Some(&format!(
                    "Uid {} cannot query canScheduleExactAlarms for package null",
                    transaction.calling_uid()
                )),
            )
        })?;
        self.can_schedule_exact_alarms(caller(&transaction, package))
            .map_err(alarm_status)
    }

    fn has_schedule_exact_alarm(&self, package: Option<String>, user: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.has_schedule_exact_alarm(
            caller(&transaction, String::new()),
            package.as_deref(),
            user,
        )
        .map_err(alarm_status)
    }

    fn get_config_version(&self) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        self.get_config_version(caller(&transaction, String::new()))
            .map_err(alarm_status)
    }
}

impl AlarmManagerBinder for Binder<BnAlarmManagerBinder> {
    fn set(&self, request: AlarmSetWire) -> binder::Result<()> {
        self.0.set(request)
    }
    fn set_time(&self, millis: i64) -> binder::Result<bool> {
        self.0.set_time(millis)
    }
    fn set_time_zone(&self, zone: Option<String>) -> binder::Result<()> {
        self.0.set_time_zone(zone)
    }
    fn remove(
        &self,
        operation: Option<SpIBinder>,
        listener: Option<SpIBinder>,
    ) -> binder::Result<()> {
        self.0.remove(operation, listener)
    }
    fn remove_all(&self, package: Option<String>) -> binder::Result<()> {
        self.0.remove_all(package)
    }
    fn get_next_wake_from_idle_time(&self) -> binder::Result<i64> {
        self.0.get_next_wake_from_idle_time()
    }
    fn get_next_alarm_clock(&self, user: i32) -> binder::Result<Option<AlarmClockInfo>> {
        self.0.get_next_alarm_clock(user)
    }
    fn can_schedule_exact_alarms(&self, package: Option<String>) -> binder::Result<bool> {
        self.0.can_schedule_exact_alarms(package)
    }
    fn has_schedule_exact_alarm(&self, package: Option<String>, user: i32) -> binder::Result<bool> {
        self.0.has_schedule_exact_alarm(package, user)
    }
    fn get_config_version(&self) -> binder::Result<i32> {
        self.0.get_config_version()
    }
}

fn read_pending_intent(data: &BorrowedParcel<'_>) -> Result<Option<SpIBinder>, StatusCode> {
    let present: i32 = data.read()?;
    if present == 0 {
        Ok(None)
    } else {
        data.read()
    }
}
fn write_pending_intent(
    data: &mut BorrowedParcel<'_>,
    operation: Option<&SpIBinder>,
) -> Result<(), StatusCode> {
    data.write(&i32::from(operation.is_some()))?;
    if let Some(operation) = operation {
        data.write(operation)?;
    }
    Ok(())
}
fn read_alarm_clock(data: &BorrowedParcel<'_>) -> Result<Option<AlarmClockInfo>, StatusCode> {
    let present: i32 = data.read()?;
    if present == 0 {
        return Ok(None);
    }
    let trigger: i64 = data.read()?;
    let class: Option<String> = data.read()?;
    let show_intent = match class.as_deref() {
        None => None,
        Some("android.app.PendingIntent") => {
            let binder: Option<SpIBinder> = data.read()?;
            binder
                .map(NativePendingIntent::from_parcel_binder)
                .transpose()
                .map_err(|_| StatusCode::BAD_TYPE)?
        }
        _ => return Err(StatusCode::BAD_VALUE),
    };
    Ok(Some(AlarmClockInfo::new(trigger, show_intent)))
}
fn write_alarm_clock(
    data: &mut BorrowedParcel<'_>,
    alarm: Option<&AlarmClockInfo>,
) -> Result<(), StatusCode> {
    data.write(&i32::from(alarm.is_some()))?;
    let Some(alarm) = alarm else { return Ok(()); };
    data.write(&alarm.trigger_wall_time_millis())?;
    match alarm.show_intent() {
        None => data.write(&Option::<String>::None),
        Some(intent) => {
            data.write(&Some("android.app.PendingIntent".to_owned()))?;
            data.write(&intent.as_binder())
        }
    }
}
enum DecodeError {
    Parcel(StatusCode),
    TrailingData(i32),
}
impl From<StatusCode> for DecodeError {
    fn from(error: StatusCode) -> Self {
        Self::Parcel(error)
    }
}
fn no_trailing_data(data: &BorrowedParcel<'_>) -> Result<(), DecodeError> {
    let remaining = data.get_data_size() - data.get_data_position();
    if remaining > 0 {
        Err(DecodeError::TrailingData(remaining))
    } else {
        Ok(())
    }
}

fn endpoint(code: u32) -> Option<Endpoint> {
    let method = match code {
        SET => "set",
        SET_TIME => "setTime",
        SET_TIME_ZONE => "setTimeZone",
        REMOVE => "remove",
        REMOVE_ALL => "removeAll",
        GET_NEXT_WAKE_FROM_IDLE_TIME => "getNextWakeFromIdleTime",
        GET_NEXT_ALARM_CLOCK => "getNextAlarmClock",
        CAN_SCHEDULE_EXACT_ALARMS => "canScheduleExactAlarms",
        HAS_SCHEDULE_EXACT_ALARM => "hasScheduleExactAlarm",
        GET_CONFIG_VERSION => "getConfigVersion",
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.alarm.AlarmManagerService$5",
        method_name: method,
        transaction_code: code as i32,
        trace_name: None,
    })
}
extern "C" fn before_header(
    code: u32,
    _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void,
    flags: u32,
    _context: *mut std::ffi::c_void,
) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint| {
        native_framework::native_framework_binder_dispatch_client::preopen(endpoint, flags)
    })
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

fn dispatch<T, R>(
    code: u32,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
    decode: impl FnOnce() -> Result<T, DecodeError>,
    invoke: impl FnOnce(T) -> binder::Result<R>,
    write: impl FnOnce(&mut BorrowedParcel<'_>, R) -> Result<(), StatusCode>,
) -> Result<(), StatusCode> {
    let mut transaction = Transaction::enter(endpoint(code).expect("known Alarm transaction"))?;
    let result = match decode() {
        Err(DecodeError::Parcel(error)) => transaction.recover_parcel_decode_failure(error, reply),
        Err(DecodeError::TrailingData(remaining)) => transaction.recover_service_failure(
            &Status::new_exception_str(
                ExceptionCode::BAD_PARCELABLE,
                Some(&format!(
                    "Parcel data not fully consumed, unread size: {remaining}"
                )),
            ),
            reply,
        ),
        Ok(arguments) => match invoke(arguments) {
            Ok(value) => reply.write(&Status::ok()).and_then(|_| write(reply, value)),
            Err(error) => transaction.recover_service_failure(&error, reply),
        },
    };
    transaction.finish(data, reply);
    result
}

fn on_transact(
    service: &dyn AlarmManagerBinder,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    match code {
        SET => dispatch(
            code,
            data,
            reply,
            || {
                let request = AlarmSetWire {
                    calling_package: data.read()?,
                    alarm_type: data.read()?,
                    trigger: data.read()?,
                    window: data.read()?,
                    interval: data.read()?,
                    flags: data.read()?,
                    operation: read_pending_intent(data)?,
                    listener: data.read()?,
                    listener_tag: data.read()?,
                    work_source: read_work_source(data)?,
                    alarm_clock: read_alarm_clock(data)?,
                };
                no_trailing_data(data)?;
                Ok(request)
            },
            |request| service.set(request),
            |_, ()| Ok(()),
        ),
        SET_TIME => dispatch(
            code,
            data,
            reply,
            || {
                let millis = data.read()?;
                no_trailing_data(data)?;
                Ok(millis)
            },
            |millis| service.set_time(millis),
            |reply, value| reply.write(&value),
        ),
        SET_TIME_ZONE => dispatch(
            code,
            data,
            reply,
            || {
                let zone = data.read()?;
                no_trailing_data(data)?;
                Ok(zone)
            },
            |zone| service.set_time_zone(zone),
            |_, ()| Ok(()),
        ),
        REMOVE => dispatch(
            code,
            data,
            reply,
            || {
                let operation = read_pending_intent(data)?;
                let listener = data.read()?;
                no_trailing_data(data)?;
                Ok((operation, listener))
            },
            |(operation, listener)| service.remove(operation, listener),
            |_, ()| Ok(()),
        ),
        REMOVE_ALL => dispatch(
            code,
            data,
            reply,
            || {
                let package = data.read()?;
                no_trailing_data(data)?;
                Ok(package)
            },
            |package| service.remove_all(package),
            |_, ()| Ok(()),
        ),
        GET_NEXT_WAKE_FROM_IDLE_TIME => dispatch(
            code,
            data,
            reply,
            || Ok(()),
            |()| service.get_next_wake_from_idle_time(),
            |reply, value| reply.write(&value),
        ),
        GET_NEXT_ALARM_CLOCK => dispatch(
            code,
            data,
            reply,
            || {
                let user = data.read()?;
                no_trailing_data(data)?;
                Ok(user)
            },
            |user| service.get_next_alarm_clock(user),
            |reply, value| write_alarm_clock(reply, value.as_ref()),
        ),
        CAN_SCHEDULE_EXACT_ALARMS => dispatch(
            code,
            data,
            reply,
            || {
                let package = data.read()?;
                no_trailing_data(data)?;
                Ok(package)
            },
            |package| service.can_schedule_exact_alarms(package),
            |reply, value| reply.write(&value),
        ),
        HAS_SCHEDULE_EXACT_ALARM => dispatch(
            code,
            data,
            reply,
            || {
                let package = data.read()?;
                let user = data.read()?;
                no_trailing_data(data)?;
                Ok((package, user))
            },
            |(package, user)| service.has_schedule_exact_alarm(package, user),
            |reply, value| reply.write(&value),
        ),
        GET_CONFIG_VERSION => dispatch(
            code,
            data,
            reply,
            || Ok(()),
            |()| service.get_config_version(),
            |reply, value| reply.write(&value),
        ),
        _ => Err(StatusCode::UNKNOWN_TRANSACTION),
    }
}

fn transact_alarm<F>(target: &SpIBinder, code: u32, write: F) -> binder::Result<proxy::Reply>
where
    F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode>,
{
    let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
    proxy::transact_with_descriptor(target, &descriptor, code, 0, true, write)
}

impl AlarmManagerBinder for BpAlarmManagerBinder {
    fn set(&self, request: AlarmSetWire) -> binder::Result<()> {
        let reply = transact_alarm(&self.binder, SET, |mut data| {
            data.write(&request.calling_package)?;
            data.write(&request.alarm_type)?;
            data.write(&request.trigger)?;
            data.write(&request.window)?;
            data.write(&request.interval)?;
            data.write(&request.flags)?;
            write_pending_intent(&mut data, request.operation.as_ref())?;
            data.write(&request.listener)?;
            data.write(&request.listener_tag)?;
            write_work_source(&mut data, request.work_source.as_ref())?;
            write_alarm_clock(&mut data, request.alarm_clock.as_ref())
        })?
        .parcel
        .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn set_time(&self, millis: i64) -> binder::Result<bool> {
        let reply = transact_alarm(&self.binder, SET_TIME, |mut data| data.write(&millis))?
            .parcel
            .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(proxy::read_int(reply.borrowed_ref()) != 0)
    }
    fn set_time_zone(&self, zone: Option<String>) -> binder::Result<()> {
        let reply = transact_alarm(&self.binder, SET_TIME_ZONE, |mut data| data.write(&zone))?
            .parcel
            .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn remove(
        &self,
        operation: Option<SpIBinder>,
        listener: Option<SpIBinder>,
    ) -> binder::Result<()> {
        let reply = transact_alarm(&self.binder, REMOVE, |mut data| {
            write_pending_intent(&mut data, operation.as_ref())?;
            data.write(&listener)
        })?
        .parcel
        .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn remove_all(&self, package: Option<String>) -> binder::Result<()> {
        let reply = transact_alarm(&self.binder, REMOVE_ALL, |mut data| data.write(&package))?
            .parcel
            .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn get_next_wake_from_idle_time(&self) -> binder::Result<i64> {
        let reply = transact_alarm(&self.binder, GET_NEXT_WAKE_FROM_IDLE_TIME, |_data| Ok(()))?
            .parcel
            .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.read::<i64>().map_err(Status::from)
    }
    fn get_next_alarm_clock(&self, user: i32) -> binder::Result<Option<AlarmClockInfo>> {
        let reply = transact_alarm(&self.binder, GET_NEXT_ALARM_CLOCK, |mut data| {
            data.write(&user)
        })?
        .parcel
        .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())?;
        read_alarm_clock(reply.borrowed_ref()).map_err(Status::from)
    }
    fn can_schedule_exact_alarms(&self, package: Option<String>) -> binder::Result<bool> {
        let reply = transact_alarm(&self.binder, CAN_SCHEDULE_EXACT_ALARMS, |mut data| {
            data.write(&package)
        })?
        .parcel
        .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(proxy::read_int(reply.borrowed_ref()) != 0)
    }
    fn has_schedule_exact_alarm(&self, package: Option<String>, user: i32) -> binder::Result<bool> {
        let reply = transact_alarm(&self.binder, HAS_SCHEDULE_EXACT_ALARM, |mut data| {
            data.write(&package)?;
            data.write(&user)
        })?
        .parcel
        .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(proxy::read_int(reply.borrowed_ref()) != 0)
    }
    fn get_config_version(&self) -> binder::Result<i32> {
        let reply = transact_alarm(&self.binder, GET_CONFIG_VERSION, |_data| Ok(()))?
            .parcel
            .expect("synchronous Alarm reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(proxy::read_int(reply.borrowed_ref()))
    }
}
