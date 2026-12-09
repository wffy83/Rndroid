// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Canonical Framework allocation of ActivityManager's existing component Stub.
//! The same activity Binder/extension and system-server authority are retained.
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use std::sync::Arc;
use crate::native_uri::Uri;
use super::component_binder::{BnNativeActivityManager, INativeActivityManager};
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
/// Non-generic entry: Bn's class and Framework FromIBinder live in the same image.
/// The actual SS object supplies every method, lock, identity and state transition.
pub fn create_component_binder(service: Arc<dyn INativeActivityManager>) -> Strong<dyn INativeActivityManager> {
    BnNativeActivityManager::new_binder(ComponentStub(service), BinderFeatures::default())
}
struct ComponentStub(Arc<dyn INativeActivityManager>);
impl Interface for ComponentStub {}
impl INativeActivityManager for ComponentStub {
    fn r#getMimeTypeFilterAsync(&self, uri: &Arc<Uri>, user_id: i32, callback: &SpIBinder) -> binder::Result<()> {
        self.0.r#getMimeTypeFilterAsync(uri, user_id, callback)
    }
    fn r#getPackageProcessState(&self, package: &str, calling_package: Option<&str>)
        -> binder::Result<i32> {
        self.0.r#getPackageProcessState(package, calling_package)
    }
    fn r#handleApplicationStrictModeViolation(&self, app: Option<&SpIBinder>, penalty_mask: i32,
        info: &native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport)
        -> binder::Result<()> {
        self.0.r#handleApplicationStrictModeViolation(app, penalty_mask, info)
    }
    fn r#registerStrictModeCallback(&self,
        callback: &Strong<dyn INativeUnsafeIntentStrictModeCallback>) -> binder::Result<()> {
        self.0.r#registerStrictModeCallback(callback)
    }
    fn r#getCurrentUserId(&self) -> binder::Result<i32> {
        self.0.r#getCurrentUserId()
    }
    fn r#registerUserSwitchObserver(&self, observer: Option<&SpIBinder>, name: Option<&str>) -> binder::Result<()> {
        self.0.r#registerUserSwitchObserver(observer, name)
    }
    fn r#unregisterUserSwitchObserver(&self, observer: Option<&SpIBinder>) -> binder::Result<()> {
        self.0.r#unregisterUserSwitchObserver(observer)
    }
    fn r#takeContentProviderAppProcessHandoff(
        &self,
        start_seq: i64,
    ) -> binder::Result<WireContentProviderAppProcessHandoff> {
        self.0.r#takeContentProviderAppProcessHandoff(start_seq)
    }
    fn r#attachApplication(
        &self,
        application_thread: &Strong<dyn INativeApplicationThread>,
        start_seq: i64,
    ) -> binder::Result<()> {
        self.0.r#attachApplication(application_thread, start_seq)
    }
    fn r#finishAttachApplication(&self, start_seq: i64) -> binder::Result<()> {
        self.0.r#finishAttachApplication(start_seq)
    }
    fn r#publishService(
        &self,
        service_token: &SpIBinder,
        intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent,
        endpoint: Option<&SpIBinder>,
    ) -> binder::Result<()> {
        self.0.r#publishService(service_token, intent, endpoint)
    }
    fn r#unbindFinished(
        &self,
        service_token: &SpIBinder,
        intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent,
        do_rebind: bool,
    ) -> binder::Result<()> {
        self.0.r#unbindFinished(service_token, intent, do_rebind)
    }
    fn r#serviceDoneExecuting(
        &self,
        service_token: &SpIBinder,
        execution_type: i32,
        start_id: i32,
        result: i32,
    ) -> binder::Result<()> {
        self.0.r#serviceDoneExecuting(service_token, execution_type, start_id, result)
    }
    fn r#registerReceiver(
        &self,
        registration: &WireReceiverRegistration,
    ) -> binder::Result<NativeStickyResult> {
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
    fn r#startService(
        &self,
        request: &WireServiceRequest,
    ) -> binder::Result<Option<WireComponentName>> {
        self.0.r#startService(request)
    }
    fn r#stopService(&self, request: &WireServiceRequest) -> binder::Result<i32> {
        self.0.r#stopService(request)
    }
    fn r#setServiceForeground(&self, request: &WireServiceForegroundRequest) -> binder::Result<()> {
        self.0.r#setServiceForeground(request)
    }
    fn r#shouldServiceTimeOut(
        &self,
        component: &WireComponentName,
        service_token: &SpIBinder,
    ) -> binder::Result<bool> {
        self.0.r#shouldServiceTimeOut(component, service_token)
    }
    fn r#bindService(&self, request: &WireServiceBindingRequest) -> binder::Result<i32> {
        self.0.r#bindService(request)
    }
    fn r#unbindService(&self, connection: &SpIBinder) -> binder::Result<bool> {
        self.0.r#unbindService(connection)
    }
    fn r#updateServiceGroup(
        &self,
        connection: &SpIBinder,
        group: i32,
        importance: i32,
    ) -> binder::Result<()> {
        self.0.r#updateServiceGroup(connection, group, importance)
    }
    fn r#getPendingIntent(
        &self,
        request: &WirePendingIntentRequest,
    ) -> binder::Result<Option<SpIBinder>> {
        self.0.r#getPendingIntent(request)
    }
    fn r#getTagForIntentSender(&self, target: Option<&SpIBinder>, prefix: Option<&str>)
        -> binder::Result<Option<String>>
    {
        self.0.r#getTagForIntentSender(target, prefix)
    }
    fn r#addPackageDependency(&self, package_name: &str) -> binder::Result<()> {
        self.0.r#addPackageDependency(package_name)
    }
    fn r#acquireProvider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<NativeContentProviderAcquireResultWire> {
        self.0.r#acquireProvider(calling_package, authority, user_id, reference_kind, ready_timeout_millis)
    }
    fn r#adjustProviderRefs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool> {
        self.0.r#adjustProviderRefs(connection, stable_delta, unstable_delta)
    }
    fn r#removeProvider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()> {
        self.0.r#removeProvider(connection, stable)
    }
    fn r#unstableProviderDied(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.0.r#unstableProviderDied(connection)
    }
    fn r#acquireExternalProvider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<NativeAcquiredExternalProviderWire>> {
        self.0.r#acquireExternalProvider(authority, user_id, calling_tag, token, ready_timeout_millis)
    }
    fn r#removeExternalProvider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool> {
        self.0.r#removeExternalProvider(token, authority, user_id, generation)
    }
    fn r#appNotRespondingViaProvider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.0.r#appNotRespondingViaProvider(connection)
    }
    fn r#publishContentProviders(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<NativePublishedContentProviderWire>]>,
    ) -> binder::Result<()> {
        self.0.r#publishContentProviders(caller, process_generation, package_generation, providers)
    }
    fn r#checkUriPermission(&self, uri: Option<&Arc<Uri>>, pid: i32, uid: i32,
        mode: i32, user: i32, caller_token: Option<&SpIBinder>) -> binder::Result<i32> {
        // Real IPC decoded Uri.CREATOR before this entry; local calls retain
        // the supplied original object without serialization or validation.
        self.0.r#checkUriPermission(uri, pid, uid, mode, user, caller_token)
    }
}

