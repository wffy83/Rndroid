// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework's canonical IContentService Stub allocation. The SS implementation
//! retains its original observer registry and Sync authority; this stub only forwards.
use binder::{BinderFeatures, Interface, Strong};
use std::sync::Arc;
use native_content_aidl::aidl::android::content::nativecontent::{
    INativeContentService::{BnNativeContentService, INativeContentService},
    INativeContentObserver::INativeContentObserver,
    NativeContentUri::NativeContentUri as WireUri,
    NativeSyncAccount::NativeSyncAccount as WireAccount,
    NativeSyncExtra::NativeSyncExtra as WireExtra,
    NativeSyncRequest::NativeSyncRequest as WireRequest,
    NativeContentStringUtf16::NativeContentStringUtf16 as WireText,
};
/// Non-generic allocation in the same image as Framework's FromIBinder class.
pub fn create_content_service_binder(service: Arc<dyn INativeContentService>) -> Strong<dyn INativeContentService> {
    BnNativeContentService::new_binder(ContentServiceStub(service), BinderFeatures::default())
}
struct ContentServiceStub(Arc<dyn INativeContentService>);
impl Interface for ContentServiceStub {}
impl INativeContentService for ContentServiceStub {
    fn r#requestSync(&self, account: Option<&WireAccount>, authority: Option<&WireText>,
        extras: Option<&[Option<WireExtra>]>, package: Option<&str>) -> binder::Result<()> {
        self.0.r#requestSync(account, authority, extras, package)
    }
    fn r#syncAsUser(&self, request: &WireRequest, user: i32, package: Option<&str>) -> binder::Result<()> {
        self.0.r#syncAsUser(request, user, package)
    }
    fn r#cancelSyncAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, user: i32)
        -> binder::Result<()> {
        self.0.r#cancelSyncAsUser(account, authority, user)
    }
    fn r#cancelRequest(&self, request: &WireRequest) -> binder::Result<()> {
        self.0.r#cancelRequest(request)
    }
    fn r#getSyncAutomaticallyAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, user: i32)
        -> binder::Result<bool> {
        self.0.r#getSyncAutomaticallyAsUser(account, authority, user)
    }
    fn r#setSyncAutomaticallyAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, enabled: bool, user: i32)
        -> binder::Result<()> {
        self.0.r#setSyncAutomaticallyAsUser(account, authority, enabled, user)
    }
    fn r#getIsSyncableAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, user: i32)
        -> binder::Result<i32> {
        self.0.r#getIsSyncableAsUser(account, authority, user)
    }
    fn r#setIsSyncableAsUser(&self, account: Option<&WireAccount>, authority: Option<&WireText>, syncable: i32, user: i32)
        -> binder::Result<()> {
        self.0.r#setIsSyncableAsUser(account, authority, syncable, user)
    }
    fn r#addPeriodicSync(&self, account: Option<&WireAccount>, authority: Option<&WireText>, extras: Option<&[Option<WireExtra>]>, period: i64)
        -> binder::Result<()> {
        self.0.r#addPeriodicSync(account, authority, extras, period)
    }
    fn r#removePeriodicSync(&self, account: Option<&WireAccount>, authority: Option<&WireText>, extras: Option<&[Option<WireExtra>]>)
        -> binder::Result<()> {
        self.0.r#removePeriodicSync(account, authority, extras)
    }
    fn r#getPeriodicSyncs(&self, account: Option<&WireAccount>, authority: Option<&WireText>) -> binder::Result<Vec<WireRequest>> {
        self.0.r#getPeriodicSyncs(account, authority)
    }
    fn r#getSyncAdapterPackageAsUser(&self, account_type: &str, authority: &str,
        user_id: i32) -> binder::Result<Option<String>> {
        self.0.r#getSyncAdapterPackageAsUser(account_type, authority, user_id)
    }
    fn r#registerContentObserver(
        &self,
        uri: &WireUri,
        notify_for_descendants: bool,
        observer: &Strong<dyn INativeContentObserver>,
        user_id: i32,
        target_sdk: i32,
    ) -> binder::Result<bool> {
        self.0.r#registerContentObserver(uri, notify_for_descendants, observer, user_id, target_sdk)
    }
    fn r#unregisterContentObserver(
        &self,
        observer: &Strong<dyn INativeContentObserver>,
    ) -> binder::Result<()> {
        self.0.r#unregisterContentObserver(observer)
    }
    fn r#notifyChange(
        &self,
        uris: &[WireUri],
        observer: Option<&Strong<dyn INativeContentObserver>>,
        observer_wants_self_notifications: bool,
        flags: i32,
        user_id: i32,
        target_sdk: i32,
        calling_package: &str,
    ) -> binder::Result<()> {
        self.0.r#notifyChange(uris, observer, observer_wants_self_notifications, flags, user_id, target_sdk, calling_package)
    }
}

