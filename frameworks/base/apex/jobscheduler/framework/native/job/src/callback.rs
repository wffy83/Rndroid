// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Android 14 IJobCallback transactions used by JobServiceEngine and JobServiceContext.
//! This is wire transport only. The context owning each Binder checks its current callback
//! identity and execution verb; no job table or callback identity is replicated here.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{
    declare_binder_interface, BinderFeatures, ExceptionCode, Interface, SpIBinder, Status,
    StatusCode, Strong,
};
use native_binder_death::proxy;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use crate::native_notification::{Notification, NotificationLease, NotificationValueError};
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeNotificationValue::NativeNotificationValue;

const DESCRIPTOR: &str = "android.app.job.IJobCallback";
const START: u32 = FIRST_CALL_TRANSACTION + 2;
const STOP: u32 = FIRST_CALL_TRANSACTION + 3;
const FINISHED: u32 = FIRST_CALL_TRANSACTION + 6;
const SET_NOTIFICATION: u32 = FIRST_CALL_TRANSACTION + 9;
const METHODS: [&str; 10] = [
    "acknowledgeGetTransferredDownloadBytesMessage",
    "acknowledgeGetTransferredUploadBytesMessage",
    "acknowledgeStartMessage",
    "acknowledgeStopMessage",
    "dequeueWork",
    "completeWork",
    "jobFinished",
    "updateEstimatedNetworkBytes",
    "updateTransferredNetworkBytes",
    "setNotification",
];

pub trait IJobCallback: Interface {
    fn acknowledge_start_message(&self, job_id: i32, ongoing: bool) -> binder::Result<()>;
    fn acknowledge_stop_message(&self, job_id: i32, reschedule: bool) -> binder::Result<()>;
    fn job_finished(&self, job_id: i32, reschedule: bool) -> binder::Result<()>;
    fn set_notification(&self, job_id: i32, notification_id: i32,
        notification: Option<&NotificationLease>, end_policy: i32) -> binder::Result<()>;
}

declare_binder_interface! {
    IJobCallback["android.app.job.IJobCallback"] {
        native: BnJobCallback(on_transact),
        proxy: BpJobCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

impl IJobCallback for Binder<BnJobCallback> {
    fn acknowledge_start_message(&self, id: i32, value: bool) -> binder::Result<()> {
        self.0.acknowledge_start_message(id, value)
    }
    fn acknowledge_stop_message(&self, id: i32, value: bool) -> binder::Result<()> {
        self.0.acknowledge_stop_message(id, value)
    }
    fn job_finished(&self, id: i32, value: bool) -> binder::Result<()> {
        self.0.job_finished(id, value)
    }
    fn set_notification(&self, id: i32, notification_id: i32,
        notification: Option<&NotificationLease>, end_policy: i32) -> binder::Result<()> {
        self.0.set_notification(id, notification_id, notification, end_policy)
    }
}

/// Original Stub publication. Ownership of the specific JobServiceContext callback stays
/// with that context, including its stale-callback and timeout checks.
pub fn new_binder(callback: impl IJobCallback + 'static) -> SpIBinder {
    BnJobCallback::new_binder(callback, BinderFeatures::default()).as_binder()
}

/// Framework proxy construction does not query the remote descriptor or establish readiness.
#[derive(Clone)]
pub struct JobCallback { binder: SpIBinder, local: Option<Strong<dyn IJobCallback>> }
impl JobCallback {
    pub fn new(binder: SpIBinder) -> Self {
        let local: Option<Strong<dyn IJobCallback>> = Binder::<BnJobCallback>::try_from(binder.clone()).ok()
            .map(|local| Strong::<dyn IJobCallback>::new(Box::new(local)));
        Self { binder, local }
    }
    pub fn as_binder(&self) -> &SpIBinder {
        &self.binder
    }
    pub fn acknowledge_start_message(&self, id: i32, ongoing: bool) -> binder::Result<()> {
        match &self.local { Some(local) => local.acknowledge_start_message(id, ongoing),
            None => transact(&self.binder, START, id, ongoing) }
    }
    pub fn acknowledge_stop_message(&self, id: i32, reschedule: bool) -> binder::Result<()> {
        match &self.local { Some(local) => local.acknowledge_stop_message(id, reschedule),
            None => transact(&self.binder, STOP, id, reschedule) }
    }
    pub fn job_finished(&self, id: i32, reschedule: bool) -> binder::Result<()> {
        match &self.local { Some(local) => local.job_finished(id, reschedule),
            None => transact(&self.binder, FINISHED, id, reschedule) }
    }
    /// Same-version Native endpoints carry the original Notification owner value, not its
    /// Java Parcelable shape. This does not assert compatibility with a Java Binder peer.
    pub fn set_notification(&self, id: i32, notification_id: i32,
        notification: Option<&NotificationLease>, end_policy: i32) -> binder::Result<()> {
        match &self.local { Some(local) => local.set_notification(id, notification_id, notification, end_policy),
            None => transact_notification(&self.binder, id, notification_id, notification, end_policy) }
    }
}

fn transact_notification(target: &SpIBinder, id: i32, notification_id: i32,
    notification: Option<&NotificationLease>, end_policy: i32) -> binder::Result<()> {
    let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
    let result = proxy::transact_with_descriptor_typed(target, &descriptor, SET_NOTIFICATION, 0, true,
        |mut data| {
            data.write(&id)?;
            data.write(&notification_id)?;
            // Collect PendingIntents only at the actual write position, not on construction
            // or local dispatch. The receiving owner preserves null separately from empty.
            let value = notification.map(NotificationLease::to_native_value).transpose()
                .map_err(NotificationValueError::into_binder_status)?;
            data.write(&value)?;
            data.write(&end_policy)?;
            Ok(())
        })?;
    proxy::read_exception(result.parcel.expect("synchronous IJobCallback reply").borrowed_ref())
}

fn transact(target: &SpIBinder, code: u32, id: i32, value: bool) -> binder::Result<()> {
    let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
    let result = proxy::transact_with_descriptor(target, &descriptor, code, 0, true, |mut data| {
        data.write(&id)?;
        data.write(&value)
    })?;
    proxy::read_exception(
        result
            .parcel
            .expect("synchronous IJobCallback reply")
            .borrowed_ref(),
    )
}

impl IJobCallback for BpJobCallback {
    fn acknowledge_start_message(&self, id: i32, value: bool) -> binder::Result<()> {
        transact(&self.binder, START, id, value)
    }
    fn acknowledge_stop_message(&self, id: i32, value: bool) -> binder::Result<()> {
        transact(&self.binder, STOP, id, value)
    }
    fn job_finished(&self, id: i32, value: bool) -> binder::Result<()> {
        transact(&self.binder, FINISHED, id, value)
    }
    fn set_notification(&self, id: i32, notification_id: i32,
        notification: Option<&NotificationLease>, end_policy: i32) -> binder::Result<()> {
        transact_notification(&self.binder, id, notification_id, notification, end_policy)
    }
}

fn endpoint(code: u32) -> Option<Endpoint> {
    let method_name = *METHODS.get(code.checked_sub(FIRST_CALL_TRANSACTION)? as usize)?;
    Some(Endpoint {
        binder_class: "com.android.server.job.JobServiceContext$JobCallback",
        method_name,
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
        native_framework_binder_dispatch_client::preopen(endpoint, flags)
    })
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
fn on_transact(
    service: &dyn IJobCallback,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut transaction = Transaction::enter(endpoint)?;
    let result = (|| {
        if !matches!(code, START | STOP | FINISHED | SET_NOTIFICATION) {
            return transaction.recover_service_failure(
                &Status::new_exception_str(
                    ExceptionCode::ILLEGAL_STATE,
                    Some(&format!(
                        "IJobCallback {} has no admitted Native consumer",
                        endpoint.method_name
                    )),
                ),
                reply,
            );
        }
        let id = proxy::read_int(data);
        if code == SET_NOTIFICATION {
            let notification_id = proxy::read_int(data);
            let value: Option<NativeNotificationValue> = data.read()?;
            let notification = match value.as_ref().map(Notification::from_native_value).transpose() {
                Ok(notification) => notification,
                Err(error) => return transaction.recover_service_failure(
                    &error.into_binder_status(), reply),
            };
            let end_policy = proxy::read_int(data);
            if data.get_data_position() != data.get_data_size() {
                return Err(StatusCode::BAD_VALUE);
            }
            let lease = notification.as_ref().map(Notification::lease);
            return match service.set_notification(id, notification_id, lease.as_ref(), end_policy) {
                Ok(()) => reply.write(&Status::ok()),
                Err(error) => transaction.recover_service_failure(&error, reply),
            };
        }
        let value = proxy::read_int(data) != 0;
        if data.get_data_position() != data.get_data_size() {
            return Err(StatusCode::BAD_VALUE);
        }
        let result = match code {
            START => service.acknowledge_start_message(id, value),
            STOP => service.acknowledge_stop_message(id, value),
            FINISHED => service.job_finished(id, value),
            _ => unreachable!(),
        };
        match result {
            Ok(()) => reply.write(&Status::ok()),
            Err(error) => transaction.recover_service_failure(&error, reply),
        }
    })();
    transaction.finish(data, reply);
    result
}
