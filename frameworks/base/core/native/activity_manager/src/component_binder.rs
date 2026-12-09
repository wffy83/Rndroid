// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! One Framework canonical Native ActivityManager interface and local Binder class.
//! Existing component transactions keep their AIDL field order. The Uri argument
//! borrows the original object locally and uses Uri.CREATOR only for real IPC;
//! no ParcelableHolder envelope or process-local identity metadata enters wire.
use binder::binder_impl::{Binder, BorrowedParcel, IBinderInternal, Parcel, TransactionCode,
    FIRST_CALL_TRANSACTION, FLAG_ONEWAY, FLAG_PRIVATE_LOCAL};
use binder::{Interface, SpIBinder, Status, StatusCode, Strong};
use crate::native_uri::Uri;
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::{
    NativePendingIntentRequest::NativePendingIntentRequest as WirePendingIntentRequest,
    NativeContentProviderAppProcessHandoff::NativeContentProviderAppProcessHandoff as WireContentProviderAppProcessHandoff,
};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
    INativeApplicationThread::INativeApplicationThread,
    NativeBroadcastRequest::NativeBroadcastRequest as WireBroadcastRequest,
    NativeBroadcastResult::NativeBroadcastResult as WireBroadcastResult,
    NativeComponentName::NativeComponentName as WireComponentName,
    NativeReceiverRegistration::NativeReceiverRegistration as WireReceiverRegistration,
    NativeServiceBindingRequest::NativeServiceBindingRequest as WireServiceBindingRequest,
    NativeServiceForegroundRequest::NativeServiceForegroundRequest as WireServiceForegroundRequest,
    NativeServiceRequest::NativeServiceRequest as WireServiceRequest,
    NativeStickyResult::NativeStickyResult,
};
use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::INativeUnsafeIntentStrictModeCallback::INativeUnsafeIntentStrictModeCallback;
use native_content_aidl::aidl::android::content::nativecontent::{
    INativeContentProviderConnection::INativeContentProviderConnection,
    INativeExternalProviderToken::INativeExternalProviderToken,
    NativeAcquiredExternalProvider::NativeAcquiredExternalProvider as NativeAcquiredExternalProviderWire,
    NativeContentProviderAcquireResult::NativeContentProviderAcquireResult as NativeContentProviderAcquireResultWire,
    NativePublishedContentProvider::NativePublishedContentProvider as NativePublishedContentProviderWire,
};
/// Original owner-specific component interface on the one activity Binder extension.
/// Method spellings are the existing AIDL names, not a separate API or authority.
#[allow(non_snake_case)]
pub trait INativeActivityManager: Interface {
    /// Original attachApplication transaction.
    fn r#attachApplication(&self, application_thread: &Strong<dyn INativeApplicationThread>, start_seq: i64,) -> binder::Result<()>;
    /// Original finishAttachApplication transaction.
    fn r#finishAttachApplication(&self, start_seq: i64) -> binder::Result<()>;
    /// Original publishService transaction.
    fn r#publishService(&self, service_token: &SpIBinder, intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent, endpoint: Option<&SpIBinder>,) -> binder::Result<()>;
    /// Original unbindFinished transaction.
    fn r#unbindFinished(&self, service_token: &SpIBinder, intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent, do_rebind: bool,) -> binder::Result<()>;
    /// Original serviceDoneExecuting transaction.
    fn r#serviceDoneExecuting(&self, service_token: &SpIBinder, execution_type: i32, start_id: i32, result: i32,) -> binder::Result<()>;
    /// Original registerReceiver transaction.
    fn r#registerReceiver(&self, registration: &WireReceiverRegistration,) -> binder::Result<NativeStickyResult>;
    /// Original unregisterReceiver transaction.
    fn r#unregisterReceiver(&self, receiver: &SpIBinder) -> binder::Result<()>;
    /// Original broadcastIntent transaction.
    fn r#broadcastIntent(&self, request: &WireBroadcastRequest) -> binder::Result<i32>;
    /// Original finishReceiver transaction.
    fn r#finishReceiver(&self, result: &WireBroadcastResult) -> binder::Result<()>;
    /// Original startService transaction.
    fn r#startService(&self, request: &WireServiceRequest,) -> binder::Result<Option<WireComponentName>>;
    /// Original stopService transaction.
    fn r#stopService(&self, request: &WireServiceRequest) -> binder::Result<i32>;
    /// Original setServiceForeground transaction.
    fn r#setServiceForeground(&self, request: &WireServiceForegroundRequest) -> binder::Result<()>;
    /// Original shouldServiceTimeOut transaction.
    fn r#shouldServiceTimeOut(&self, component: &WireComponentName, service_token: &SpIBinder,) -> binder::Result<bool>;
    /// Original bindService transaction.
    fn r#bindService(&self, request: &WireServiceBindingRequest) -> binder::Result<i32>;
    /// Original unbindService transaction.
    fn r#unbindService(&self, connection: &SpIBinder) -> binder::Result<bool>;
    /// Original updateServiceGroup transaction.
    fn r#updateServiceGroup(&self, connection: &SpIBinder, group: i32, importance: i32,) -> binder::Result<()>;
    /// Original getPendingIntent transaction.
    fn r#getPendingIntent(&self, request: &WirePendingIntentRequest,) -> binder::Result<Option<SpIBinder>>;
    /// Original addPackageDependency transaction.
    fn r#addPackageDependency(&self, package_name: &str) -> binder::Result<()>;
    /// Original acquireProvider transaction.
    fn r#acquireProvider(&self, calling_package: &str, authority: &str, user_id: i32, reference_kind: i32, ready_timeout_millis: i64,) -> binder::Result<NativeContentProviderAcquireResultWire>;
    /// Original adjustProviderRefs transaction.
    fn r#adjustProviderRefs(&self, connection: &Strong<dyn INativeContentProviderConnection>, stable_delta: i32, unstable_delta: i32,) -> binder::Result<bool>;
    /// Original removeProvider transaction.
    fn r#removeProvider(&self, connection: &Strong<dyn INativeContentProviderConnection>, stable: bool,) -> binder::Result<()>;
    /// Original unstableProviderDied transaction.
    fn r#unstableProviderDied(&self, connection: &Strong<dyn INativeContentProviderConnection>,) -> binder::Result<()>;
    /// Original acquireExternalProvider transaction.
    fn r#acquireExternalProvider(&self, authority: &str, user_id: i32, calling_tag: &str, token: &Strong<dyn INativeExternalProviderToken>, ready_timeout_millis: i64,) -> binder::Result<Option<NativeAcquiredExternalProviderWire>>;
    /// Original removeExternalProvider transaction.
    fn r#removeExternalProvider(&self, token: &Strong<dyn INativeExternalProviderToken>, authority: &str, user_id: i32, generation: i64,) -> binder::Result<bool>;
    /// Original appNotRespondingViaProvider transaction.
    fn r#appNotRespondingViaProvider(&self, connection: &Strong<dyn INativeContentProviderConnection>,) -> binder::Result<()>;
    /// Original publishContentProviders transaction.
    fn r#publishContentProviders(&self, caller: &SpIBinder, process_generation: i64, package_generation: i64, providers: Option<&[Option<NativePublishedContentProviderWire>]>,) -> binder::Result<()>;
    /// Original takeContentProviderAppProcessHandoff transaction.
    fn r#takeContentProviderAppProcessHandoff(&self, start_seq: i64,) -> binder::Result<WireContentProviderAppProcessHandoff>;
    /// Original getCurrentUserId transaction.
    fn r#getCurrentUserId(&self) -> binder::Result<i32>;
    /// Original getTagForIntentSender transaction.
    fn r#getTagForIntentSender(&self, target: Option<&SpIBinder>, prefix: Option<&str>) -> binder::Result<Option<String>>;
    /// Original registerStrictModeCallback transaction.
    fn r#registerStrictModeCallback(&self, callback: &Strong<dyn INativeUnsafeIntentStrictModeCallback>) -> binder::Result<()>;
    /// Original handleApplicationStrictModeViolation transaction.
    fn r#handleApplicationStrictModeViolation(&self, app: Option<&SpIBinder>, penalty_mask: i32, info: &native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport) -> binder::Result<()>;
    /// Original registerUserSwitchObserver transaction.
    fn r#registerUserSwitchObserver(&self, observer: Option<&SpIBinder>, name: Option<&str>) -> binder::Result<()>;
    /// Original unregisterUserSwitchObserver transaction.
    fn r#unregisterUserSwitchObserver(&self, observer: Option<&SpIBinder>) -> binder::Result<()>;
    /// Original getPackageProcessState transaction.
    fn r#getPackageProcessState(&self, package: &str, calling_package: Option<&str>) -> binder::Result<i32>;
    /// Original checkUriPermission transaction.
    fn r#checkUriPermission(&self, uri: Option<&Arc<Uri>>, pid: i32, uid: i32, mode: i32, user: i32, caller_token: Option<&SpIBinder>) -> binder::Result<i32>;
    /// Delivers the permission-filtered provider MIME type to a RemoteCallback.
    fn r#getMimeTypeFilterAsync(&self, uri: &Arc<Uri>, user_id: i32, callback: &SpIBinder) -> binder::Result<()>;
}
binder::declare_binder_interface! {
    INativeActivityManager["android.app.nativeactivitymanager.INativeActivityManager"] {
        native: BnNativeActivityManager(on_transact), proxy: BpNativeActivityManager,
    }
}
impl INativeActivityManager for Binder<BnNativeActivityManager> {
    fn r#attachApplication(&self, application_thread: &Strong<dyn INativeApplicationThread>, start_seq: i64,) -> binder::Result<()> {
        self.0.r#attachApplication(application_thread, start_seq)
    }
    fn r#finishAttachApplication(&self, start_seq: i64) -> binder::Result<()> {
        self.0.r#finishAttachApplication(start_seq)
    }
    fn r#publishService(&self, service_token: &SpIBinder, intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent, endpoint: Option<&SpIBinder>,) -> binder::Result<()> {
        self.0.r#publishService(service_token, intent, endpoint)
    }
    fn r#unbindFinished(&self, service_token: &SpIBinder, intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent, do_rebind: bool,) -> binder::Result<()> {
        self.0.r#unbindFinished(service_token, intent, do_rebind)
    }
    fn r#serviceDoneExecuting(&self, service_token: &SpIBinder, execution_type: i32, start_id: i32, result: i32,) -> binder::Result<()> {
        self.0.r#serviceDoneExecuting(service_token, execution_type, start_id, result)
    }
    fn r#registerReceiver(&self, registration: &WireReceiverRegistration,) -> binder::Result<NativeStickyResult> {
        self.0.r#registerReceiver(registration)
    }
    fn r#unregisterReceiver(&self, receiver: &SpIBinder) -> binder::Result<()> {
        self.0.r#unregisterReceiver(receiver)
    }
    fn r#broadcastIntent(&self, request: &WireBroadcastRequest) -> binder::Result<i32> {
        self.0.r#broadcastIntent(request)
    }
    fn r#finishReceiver(&self, result: &WireBroadcastResult) -> binder::Result<()> {
        self.0.r#finishReceiver(result)
    }
    fn r#startService(&self, request: &WireServiceRequest,) -> binder::Result<Option<WireComponentName>> {
        self.0.r#startService(request)
    }
    fn r#stopService(&self, request: &WireServiceRequest) -> binder::Result<i32> {
        self.0.r#stopService(request)
    }
    fn r#setServiceForeground(&self, request: &WireServiceForegroundRequest) -> binder::Result<()> {
        self.0.r#setServiceForeground(request)
    }
    fn r#shouldServiceTimeOut(&self, component: &WireComponentName, service_token: &SpIBinder,) -> binder::Result<bool> {
        self.0.r#shouldServiceTimeOut(component, service_token)
    }
    fn r#bindService(&self, request: &WireServiceBindingRequest) -> binder::Result<i32> {
        self.0.r#bindService(request)
    }
    fn r#unbindService(&self, connection: &SpIBinder) -> binder::Result<bool> {
        self.0.r#unbindService(connection)
    }
    fn r#updateServiceGroup(&self, connection: &SpIBinder, group: i32, importance: i32,) -> binder::Result<()> {
        self.0.r#updateServiceGroup(connection, group, importance)
    }
    fn r#getPendingIntent(&self, request: &WirePendingIntentRequest,) -> binder::Result<Option<SpIBinder>> {
        self.0.r#getPendingIntent(request)
    }
    fn r#addPackageDependency(&self, package_name: &str) -> binder::Result<()> {
        self.0.r#addPackageDependency(package_name)
    }
    fn r#acquireProvider(&self, calling_package: &str, authority: &str, user_id: i32, reference_kind: i32, ready_timeout_millis: i64,) -> binder::Result<NativeContentProviderAcquireResultWire> {
        self.0.r#acquireProvider(calling_package, authority, user_id, reference_kind, ready_timeout_millis)
    }
    fn r#adjustProviderRefs(&self, connection: &Strong<dyn INativeContentProviderConnection>, stable_delta: i32, unstable_delta: i32,) -> binder::Result<bool> {
        self.0.r#adjustProviderRefs(connection, stable_delta, unstable_delta)
    }
    fn r#removeProvider(&self, connection: &Strong<dyn INativeContentProviderConnection>, stable: bool,) -> binder::Result<()> {
        self.0.r#removeProvider(connection, stable)
    }
    fn r#unstableProviderDied(&self, connection: &Strong<dyn INativeContentProviderConnection>,) -> binder::Result<()> {
        self.0.r#unstableProviderDied(connection)
    }
    fn r#acquireExternalProvider(&self, authority: &str, user_id: i32, calling_tag: &str, token: &Strong<dyn INativeExternalProviderToken>, ready_timeout_millis: i64,) -> binder::Result<Option<NativeAcquiredExternalProviderWire>> {
        self.0.r#acquireExternalProvider(authority, user_id, calling_tag, token, ready_timeout_millis)
    }
    fn r#removeExternalProvider(&self, token: &Strong<dyn INativeExternalProviderToken>, authority: &str, user_id: i32, generation: i64,) -> binder::Result<bool> {
        self.0.r#removeExternalProvider(token, authority, user_id, generation)
    }
    fn r#appNotRespondingViaProvider(&self, connection: &Strong<dyn INativeContentProviderConnection>,) -> binder::Result<()> {
        self.0.r#appNotRespondingViaProvider(connection)
    }
    fn r#publishContentProviders(&self, caller: &SpIBinder, process_generation: i64, package_generation: i64, providers: Option<&[Option<NativePublishedContentProviderWire>]>,) -> binder::Result<()> {
        self.0.r#publishContentProviders(caller, process_generation, package_generation, providers)
    }
    fn r#takeContentProviderAppProcessHandoff(&self, start_seq: i64,) -> binder::Result<WireContentProviderAppProcessHandoff> {
        self.0.r#takeContentProviderAppProcessHandoff(start_seq)
    }
    fn r#getCurrentUserId(&self) -> binder::Result<i32> {
        self.0.r#getCurrentUserId()
    }
    fn r#getTagForIntentSender(&self, target: Option<&SpIBinder>, prefix: Option<&str>) -> binder::Result<Option<String>> {
        self.0.r#getTagForIntentSender(target, prefix)
    }
    fn r#registerStrictModeCallback(&self, callback: &Strong<dyn INativeUnsafeIntentStrictModeCallback>) -> binder::Result<()> {
        self.0.r#registerStrictModeCallback(callback)
    }
    fn r#handleApplicationStrictModeViolation(&self, app: Option<&SpIBinder>, penalty_mask: i32, info: &native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport) -> binder::Result<()> {
        self.0.r#handleApplicationStrictModeViolation(app, penalty_mask, info)
    }
    fn r#registerUserSwitchObserver(&self, observer: Option<&SpIBinder>, name: Option<&str>) -> binder::Result<()> {
        self.0.r#registerUserSwitchObserver(observer, name)
    }
    fn r#unregisterUserSwitchObserver(&self, observer: Option<&SpIBinder>) -> binder::Result<()> {
        self.0.r#unregisterUserSwitchObserver(observer)
    }
    fn r#getPackageProcessState(&self, package: &str, calling_package: Option<&str>) -> binder::Result<i32> {
        self.0.r#getPackageProcessState(package, calling_package)
    }
    fn r#checkUriPermission(&self, uri: Option<&Arc<Uri>>, pid: i32, uid: i32, mode: i32, user: i32, caller_token: Option<&SpIBinder>) -> binder::Result<i32> {
        self.0.r#checkUriPermission(uri, pid, uid, mode, user, caller_token)
    }
    fn r#getMimeTypeFilterAsync(&self, uri: &Arc<Uri>, user_id: i32, callback: &SpIBinder) -> binder::Result<()> {
        self.0.r#getMimeTypeFilterAsync(uri, user_id, callback)
    }
}
fn transact(target: &SpIBinder, index: u32,
    write: impl FnOnce(BorrowedParcel<'_>) -> binder::Result<()>) -> binder::Result<Parcel> {
    // Keep the existing generated Native component proxy's prepare/flags,
    // request-size transport classification and typed exception-header reader.
    // Uri writer errors remain a genuine Status before any transaction.
    let mut request = target.prepare_transact()?;
    write(request.borrowed())?;
    let request_size = request.get_data_size();
    let reply = target.submit_transact(FIRST_CALL_TRANSACTION + index,
        request, FLAG_PRIVATE_LOCAL)
        .map_err(|status| Status::from_transaction_error(status, request_size))?;
    let status: Status = reply.read()?;
    if !status.is_ok() { return Err(status); }
    Ok(reply)
}
impl INativeActivityManager for BpNativeActivityManager {
    fn r#attachApplication(&self, application_thread: &Strong<dyn INativeApplicationThread>, start_seq: i64,) -> binder::Result<()> {
        let reply = transact(&self.binder, 0, |mut parcel| {
            parcel.write(application_thread)?;
            parcel.write(&start_seq)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#finishAttachApplication(&self, start_seq: i64) -> binder::Result<()> {
        let reply = transact(&self.binder, 1, |mut parcel| {
            parcel.write(&start_seq)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#publishService(&self, service_token: &SpIBinder, intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent, endpoint: Option<&SpIBinder>,) -> binder::Result<()> {
        let reply = transact(&self.binder, 2, |mut parcel| {
            parcel.write(service_token)?;
            parcel.write(intent)?;
            parcel.write(&endpoint)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#unbindFinished(&self, service_token: &SpIBinder, intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent, do_rebind: bool,) -> binder::Result<()> {
        let reply = transact(&self.binder, 3, |mut parcel| {
            parcel.write(service_token)?;
            parcel.write(intent)?;
            parcel.write(&do_rebind)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#serviceDoneExecuting(&self, service_token: &SpIBinder, execution_type: i32, start_id: i32, result: i32,) -> binder::Result<()> {
        let reply = transact(&self.binder, 4, |mut parcel| {
            parcel.write(service_token)?;
            parcel.write(&execution_type)?;
            parcel.write(&start_id)?;
            parcel.write(&result)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#registerReceiver(&self, registration: &WireReceiverRegistration,) -> binder::Result<NativeStickyResult> {
        let reply = transact(&self.binder, 5, |mut parcel| {
            parcel.write(registration)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#unregisterReceiver(&self, receiver: &SpIBinder) -> binder::Result<()> {
        let reply = transact(&self.binder, 6, |mut parcel| {
            parcel.write(receiver)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#broadcastIntent(&self, request: &WireBroadcastRequest) -> binder::Result<i32> {
        let reply = transact(&self.binder, 7, |mut parcel| {
            parcel.write(request)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#finishReceiver(&self, result: &WireBroadcastResult) -> binder::Result<()> {
        let reply = transact(&self.binder, 8, |mut parcel| {
            parcel.write(result)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#startService(&self, request: &WireServiceRequest,) -> binder::Result<Option<WireComponentName>> {
        let reply = transact(&self.binder, 9, |mut parcel| {
            parcel.write(request)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#stopService(&self, request: &WireServiceRequest) -> binder::Result<i32> {
        let reply = transact(&self.binder, 10, |mut parcel| {
            parcel.write(request)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#setServiceForeground(&self, request: &WireServiceForegroundRequest) -> binder::Result<()> {
        let reply = transact(&self.binder, 11, |mut parcel| {
            parcel.write(request)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#shouldServiceTimeOut(&self, component: &WireComponentName, service_token: &SpIBinder,) -> binder::Result<bool> {
        let reply = transact(&self.binder, 12, |mut parcel| {
            parcel.write(component)?;
            parcel.write(service_token)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#bindService(&self, request: &WireServiceBindingRequest) -> binder::Result<i32> {
        let reply = transact(&self.binder, 13, |mut parcel| {
            parcel.write(request)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#unbindService(&self, connection: &SpIBinder) -> binder::Result<bool> {
        let reply = transact(&self.binder, 14, |mut parcel| {
            parcel.write(connection)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#updateServiceGroup(&self, connection: &SpIBinder, group: i32, importance: i32,) -> binder::Result<()> {
        let reply = transact(&self.binder, 15, |mut parcel| {
            parcel.write(connection)?;
            parcel.write(&group)?;
            parcel.write(&importance)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#getPendingIntent(&self, request: &WirePendingIntentRequest,) -> binder::Result<Option<SpIBinder>> {
        let reply = transact(&self.binder, 16, |mut parcel| {
            parcel.write(request)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#addPackageDependency(&self, package_name: &str) -> binder::Result<()> {
        let reply = transact(&self.binder, 17, |mut parcel| {
            parcel.write(package_name)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#acquireProvider(&self, calling_package: &str, authority: &str, user_id: i32, reference_kind: i32, ready_timeout_millis: i64,) -> binder::Result<NativeContentProviderAcquireResultWire> {
        let reply = transact(&self.binder, 18, |mut parcel| {
            parcel.write(calling_package)?;
            parcel.write(authority)?;
            parcel.write(&user_id)?;
            parcel.write(&reference_kind)?;
            parcel.write(&ready_timeout_millis)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#adjustProviderRefs(&self, connection: &Strong<dyn INativeContentProviderConnection>, stable_delta: i32, unstable_delta: i32,) -> binder::Result<bool> {
        let reply = transact(&self.binder, 19, |mut parcel| {
            parcel.write(connection)?;
            parcel.write(&stable_delta)?;
            parcel.write(&unstable_delta)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#removeProvider(&self, connection: &Strong<dyn INativeContentProviderConnection>, stable: bool,) -> binder::Result<()> {
        let reply = transact(&self.binder, 20, |mut parcel| {
            parcel.write(connection)?;
            parcel.write(&stable)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#unstableProviderDied(&self, connection: &Strong<dyn INativeContentProviderConnection>,) -> binder::Result<()> {
        let reply = transact(&self.binder, 21, |mut parcel| {
            parcel.write(connection)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#acquireExternalProvider(&self, authority: &str, user_id: i32, calling_tag: &str, token: &Strong<dyn INativeExternalProviderToken>, ready_timeout_millis: i64,) -> binder::Result<Option<NativeAcquiredExternalProviderWire>> {
        let reply = transact(&self.binder, 22, |mut parcel| {
            parcel.write(authority)?;
            parcel.write(&user_id)?;
            parcel.write(calling_tag)?;
            parcel.write(token)?;
            parcel.write(&ready_timeout_millis)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#removeExternalProvider(&self, token: &Strong<dyn INativeExternalProviderToken>, authority: &str, user_id: i32, generation: i64,) -> binder::Result<bool> {
        let reply = transact(&self.binder, 23, |mut parcel| {
            parcel.write(token)?;
            parcel.write(authority)?;
            parcel.write(&user_id)?;
            parcel.write(&generation)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#appNotRespondingViaProvider(&self, connection: &Strong<dyn INativeContentProviderConnection>,) -> binder::Result<()> {
        let reply = transact(&self.binder, 24, |mut parcel| {
            parcel.write(connection)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#publishContentProviders(&self, caller: &SpIBinder, process_generation: i64, package_generation: i64, providers: Option<&[Option<NativePublishedContentProviderWire>]>,) -> binder::Result<()> {
        let reply = transact(&self.binder, 25, |mut parcel| {
            parcel.write(caller)?;
            parcel.write(&process_generation)?;
            parcel.write(&package_generation)?;
            parcel.write(&providers)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#takeContentProviderAppProcessHandoff(&self, start_seq: i64,) -> binder::Result<WireContentProviderAppProcessHandoff> {
        let reply = transact(&self.binder, 26, |mut parcel| {
            parcel.write(&start_seq)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#getCurrentUserId(&self) -> binder::Result<i32> {
        let reply = transact(&self.binder, 27, |_| {
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#getTagForIntentSender(&self, target: Option<&SpIBinder>, prefix: Option<&str>) -> binder::Result<Option<String>> {
        let reply = transact(&self.binder, 28, |mut parcel| {
            parcel.write(&target)?;
            parcel.write(&prefix)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#registerStrictModeCallback(&self, callback: &Strong<dyn INativeUnsafeIntentStrictModeCallback>) -> binder::Result<()> {
        let reply = transact(&self.binder, 29, |mut parcel| {
            parcel.write(callback)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#handleApplicationStrictModeViolation(&self, app: Option<&SpIBinder>, penalty_mask: i32, info: &native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport) -> binder::Result<()> {
        let reply = transact(&self.binder, 30, |mut parcel| {
            parcel.write(&app)?;
            parcel.write(&penalty_mask)?;
            parcel.write(info)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#registerUserSwitchObserver(&self, observer: Option<&SpIBinder>, name: Option<&str>) -> binder::Result<()> {
        let reply = transact(&self.binder, 31, |mut parcel| {
            parcel.write(&observer)?;
            parcel.write(&name)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#unregisterUserSwitchObserver(&self, observer: Option<&SpIBinder>) -> binder::Result<()> {
        let reply = transact(&self.binder, 32, |mut parcel| {
            parcel.write(&observer)?;
            Ok(())
        })?;
        drop(reply);
        Ok(())
    }
    fn r#getPackageProcessState(&self, package: &str, calling_package: Option<&str>) -> binder::Result<i32> {
        let reply = transact(&self.binder, 33, |mut parcel| {
            parcel.write(package)?;
            parcel.write(&calling_package)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#checkUriPermission(&self, uri: Option<&Arc<Uri>>, pid: i32, uid: i32, mode: i32, user: i32, caller_token: Option<&SpIBinder>) -> binder::Result<i32> {
        let reply = transact(&self.binder, 34, |mut parcel| {
            match uri {
                Some(value) => { parcel.write(&1i32)?; value.write_to_parcel(&mut parcel)?; }
                None => parcel.write(&0i32)?,
            }
            parcel.write(&pid)?;
            parcel.write(&uid)?;
            parcel.write(&mode)?;
            parcel.write(&user)?;
            parcel.write(&caller_token)?;
            Ok(())
        })?;
        reply.read().map_err(Status::from)
    }
    fn r#getMimeTypeFilterAsync(&self, uri: &Arc<Uri>, user_id: i32, callback: &SpIBinder) -> binder::Result<()> {
        crate::native_binder_failure_sdk::transact_status(&self.binder,
            Some(&"android.app.nativeactivitymanager.INativeActivityManager".to_utf16_vec()),
            None, FIRST_CALL_TRANSACTION + 35, FLAG_ONEWAY, false, |mut data| {
                data.write(&1i32)?;
                uri.write_to_parcel(&mut data)?;
                data.write(&user_id)?;
                data.write(callback)?;
                Ok(())
            })?;
        Ok(())
    }
}
fn on_transact(service: &dyn INativeActivityManager, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    match code.checked_sub(FIRST_CALL_TRANSACTION) {
        Some(0) => {
            let application_thread: Strong<dyn INativeApplicationThread> = data.read()?;
            let start_seq: i64 = data.read()?;
            let result = service.r#attachApplication(&application_thread, start_seq);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(1) => {
            let start_seq: i64 = data.read()?;
            let result = service.r#finishAttachApplication(start_seq);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(2) => {
            let service_token: SpIBinder = data.read()?;
            let intent: native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent = data.read()?;
            let endpoint: Option<SpIBinder> = data.read()?;
            let result = service.r#publishService(&service_token, &intent, endpoint.as_ref());
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(3) => {
            let service_token: SpIBinder = data.read()?;
            let intent: native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent = data.read()?;
            let do_rebind: bool = data.read()?;
            let result = service.r#unbindFinished(&service_token, &intent, do_rebind);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(4) => {
            let service_token: SpIBinder = data.read()?;
            let execution_type: i32 = data.read()?;
            let start_id: i32 = data.read()?;
            let result: i32 = data.read()?;
            let result = service.r#serviceDoneExecuting(&service_token, execution_type, start_id, result);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(5) => {
            let registration: WireReceiverRegistration = data.read()?;
            let result = service.r#registerReceiver(&registration);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(6) => {
            let receiver: SpIBinder = data.read()?;
            let result = service.r#unregisterReceiver(&receiver);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(7) => {
            let request: WireBroadcastRequest = data.read()?;
            let result = service.r#broadcastIntent(&request);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(8) => {
            let result: WireBroadcastResult = data.read()?;
            let result = service.r#finishReceiver(&result);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(9) => {
            let request: WireServiceRequest = data.read()?;
            let result = service.r#startService(&request);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(10) => {
            let request: WireServiceRequest = data.read()?;
            let result = service.r#stopService(&request);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(11) => {
            let request: WireServiceForegroundRequest = data.read()?;
            let result = service.r#setServiceForeground(&request);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(12) => {
            let component: WireComponentName = data.read()?;
            let service_token: SpIBinder = data.read()?;
            let result = service.r#shouldServiceTimeOut(&component, &service_token);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(13) => {
            let request: WireServiceBindingRequest = data.read()?;
            let result = service.r#bindService(&request);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(14) => {
            let connection: SpIBinder = data.read()?;
            let result = service.r#unbindService(&connection);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(15) => {
            let connection: SpIBinder = data.read()?;
            let group: i32 = data.read()?;
            let importance: i32 = data.read()?;
            let result = service.r#updateServiceGroup(&connection, group, importance);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(16) => {
            let request: WirePendingIntentRequest = data.read()?;
            let result = service.r#getPendingIntent(&request);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(17) => {
            let package_name: String = data.read()?;
            let result = service.r#addPackageDependency(&package_name);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(18) => {
            let calling_package: String = data.read()?;
            let authority: String = data.read()?;
            let user_id: i32 = data.read()?;
            let reference_kind: i32 = data.read()?;
            let ready_timeout_millis: i64 = data.read()?;
            let result = service.r#acquireProvider(&calling_package, &authority, user_id, reference_kind, ready_timeout_millis);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(19) => {
            let connection: Strong<dyn INativeContentProviderConnection> = data.read()?;
            let stable_delta: i32 = data.read()?;
            let unstable_delta: i32 = data.read()?;
            let result = service.r#adjustProviderRefs(&connection, stable_delta, unstable_delta);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(20) => {
            let connection: Strong<dyn INativeContentProviderConnection> = data.read()?;
            let stable: bool = data.read()?;
            let result = service.r#removeProvider(&connection, stable);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(21) => {
            let connection: Strong<dyn INativeContentProviderConnection> = data.read()?;
            let result = service.r#unstableProviderDied(&connection);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(22) => {
            let authority: String = data.read()?;
            let user_id: i32 = data.read()?;
            let calling_tag: String = data.read()?;
            let token: Strong<dyn INativeExternalProviderToken> = data.read()?;
            let ready_timeout_millis: i64 = data.read()?;
            let result = service.r#acquireExternalProvider(&authority, user_id, &calling_tag, &token, ready_timeout_millis);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(23) => {
            let token: Strong<dyn INativeExternalProviderToken> = data.read()?;
            let authority: String = data.read()?;
            let user_id: i32 = data.read()?;
            let generation: i64 = data.read()?;
            let result = service.r#removeExternalProvider(&token, &authority, user_id, generation);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(24) => {
            let connection: Strong<dyn INativeContentProviderConnection> = data.read()?;
            let result = service.r#appNotRespondingViaProvider(&connection);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(25) => {
            let caller: SpIBinder = data.read()?;
            let process_generation: i64 = data.read()?;
            let package_generation: i64 = data.read()?;
            let providers: Option<Vec<Option<NativePublishedContentProviderWire>>> = data.read()?;
            let result = service.r#publishContentProviders(&caller, process_generation, package_generation, providers.as_deref());
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(26) => {
            let start_seq: i64 = data.read()?;
            let result = service.r#takeContentProviderAppProcessHandoff(start_seq);
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(27) => {
            let result = service.r#getCurrentUserId();
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(28) => {
            let target: Option<SpIBinder> = data.read()?;
            let prefix: Option<String> = data.read()?;
            let result = service.r#getTagForIntentSender(target.as_ref(), prefix.as_deref());
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(29) => {
            let callback: Strong<dyn INativeUnsafeIntentStrictModeCallback> = data.read()?;
            let result = service.r#registerStrictModeCallback(&callback);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(30) => {
            let app: Option<SpIBinder> = data.read()?;
            let penalty_mask: i32 = data.read()?;
            let info: native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport = data.read()?;
            let result = service.r#handleApplicationStrictModeViolation(app.as_ref(), penalty_mask, &info);
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(31) => {
            let observer: Option<SpIBinder> = data.read()?;
            let name: Option<String> = data.read()?;
            let result = service.r#registerUserSwitchObserver(observer.as_ref(), name.as_deref());
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(32) => {
            let observer: Option<SpIBinder> = data.read()?;
            let result = service.r#unregisterUserSwitchObserver(observer.as_ref());
            match result {
                Ok(()) => reply.write(&Status::ok())?,
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(33) => {
            let package: String = data.read()?;
            let calling_package: Option<String> = data.read()?;
            let result = service.r#getPackageProcessState(&package, calling_package.as_deref());
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(34) => {
            let uri = if data.read::<i32>()? == 0 { None } else {
                match Uri::read_from_parcel(data) {
                    Ok(value) => value.map(Arc::new),
                    Err(error) => { reply.write(&error)?; return Ok(()); }
                }
            };
            let pid: i32 = data.read()?;
            let uid: i32 = data.read()?;
            let mode: i32 = data.read()?;
            let user: i32 = data.read()?;
            let caller_token: Option<SpIBinder> = data.read()?;
            let result = service.r#checkUriPermission(uri.as_ref(), pid, uid, mode, user, caller_token.as_ref());
            match result {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value)?; }
                Err(error) => reply.write(&error)?,
            }
            Ok(())
        }
        Some(35) => {
            if data.read::<i32>()? == 0 { return Err(StatusCode::UNEXPECTED_NULL); }
            let uri = Uri::read_from_parcel(data).map_err(|_| StatusCode::BAD_VALUE)?
                .map(Arc::new).ok_or(StatusCode::UNEXPECTED_NULL)?;
            let user = data.read()?;
            let callback: SpIBinder = data.read()?;
            crate::native_binder_failure_sdk::enforce_no_data_avail(data)
                .map_err(|_| StatusCode::BAD_VALUE)?;
            service.r#getMimeTypeFilterAsync(&uri, user, &callback).map_err(|_| StatusCode::FAILED_TRANSACTION)
        }
        _ => Err(StatusCode::UNKNOWN_TRANSACTION),
    }
}
