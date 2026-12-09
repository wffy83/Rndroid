// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidgetServiceImpl's original instance fields. These are the service's one
//! live provider/host/widget graph, not the old backup-only diagnostic authority.
//! The original mLock surrounds accesses. Short cell borrows do NOT span Binder,
//! callbacks, log output or file/serializer operations.
use native_framework::native_appwidget_manager_client::provider_info::AppWidgetProviderInfo;
use native_framework::native_intent::Utf16ComponentName;
use parking_lot::Mutex;
use std::{collections::{BTreeMap, BTreeSet}, sync::{Arc, Weak}};

pub(in crate::appwidget_service) use native_framework::native_appwidget_manager_client::provider_info::ProviderInfo;
pub(in crate::appwidget_service) fn new_info(value: AppWidgetProviderInfo) -> ProviderInfo {
    native_framework::native_appwidget_manager_client::provider_info::new_info(value)
}

#[derive(Clone, Eq, PartialEq, Hash)]
pub(in crate::appwidget_service) struct ProviderId { pub uid: i32, pub component: Utf16ComponentName }
pub(in crate::appwidget_service) struct Provider { pub fields: Mutex<ProviderFields> }
pub(in crate::appwidget_service) struct ProviderFields {
    pub id: ProviderId,
    pub info: Option<ProviderInfo>,
    // Original strong membership, with the same Widget's actual Host source.
    // Widget parent links are inward; these owning fields cannot form a cycle.
    pub widgets: Vec<ProviderWidget>,
    pub info_tag: Option<Vec<u16>>,
    pub zombie: bool,
    pub masked_by_locked_profile: bool,
    pub masked_by_quiet_profile: bool,
    pub masked_by_suspended_package: bool,
    pub info_parsed: bool,
    pub tag: i32,
}
impl Provider {
    pub fn new(id: ProviderId, info: AppWidgetProviderInfo, zombie: bool) -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(ProviderFields { id, info: Some(new_info(info)),
            widgets: Vec::new(), info_tag: None, zombie,
            masked_by_locked_profile: false, masked_by_quiet_profile: false,
            masked_by_suspended_package: false, info_parsed: false, tag: -1 }) })
    }
    pub fn user_id(&self) -> i32 { self.fields.lock().id.uid / 100_000 }
    pub fn set_info(&self, info: AppWidgetProviderInfo, parsed: bool) {
        let mut fields = self.fields.lock();
        fields.info = Some(new_info(info));
        fields.info_parsed = parsed;
    }
    pub fn masked(&self) -> bool {
        let fields = self.fields.lock();
        fields.masked_by_locked_profile || fields.masked_by_quiet_profile || fields.masked_by_suspended_package
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(in crate::appwidget_service) struct HostId { pub uid: i32, pub id: i32, pub package: Option<Vec<u16>> }
pub(in crate::appwidget_service) struct Host { pub fields: Mutex<HostFields> }
pub(in crate::appwidget_service) struct HostFields {
    pub id: HostId,
    pub widgets: Vec<Arc<Widget>>,
    pub callbacks: Option<binder::Strong<dyn native_framework::native_appwidget_manager_client::host_binder::IAppWidgetHost>>,
    pub last_widget_update_sequence_no: i64,
    pub zombie: bool,
    pub tag: i32,
}
impl Host {
    pub fn new(id: HostId, zombie: bool, tag: i32) -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(HostFields { id, widgets: Vec::new(),
            callbacks: None, last_widget_update_sequence_no: 0, zombie, tag }) })
    }
    pub fn user_id(&self) -> i32 { self.fields.lock().id.uid / 100_000 }
}

/// Bundle's selected persisted options, including absence separately from zero.
/// Reading the state constructs this same options value before widget binding.
#[derive(Default)]
pub(in crate::appwidget_service) struct WidgetOptions {
    pub min_width: Option<i32>, pub min_height: Option<i32>,
    pub max_width: Option<i32>, pub max_height: Option<i32>,
    pub host_category: Option<i32>, pub restore_completed: bool,
}
pub(in crate::appwidget_service) struct Widget { pub fields: Mutex<WidgetFields> }
pub(in crate::appwidget_service) struct WidgetFields {
    pub id: i32, pub restored_id: i32,
    pub host: Option<Weak<Host>>, pub provider: Option<Weak<Provider>>,
    pub options: Option<WidgetOptions>,
    pub tracking_update: bool,
    // Original null RemoteViews and request map are constructed with every
    // widget. The selected recovery/unlock path does not update RemoteViews;
    // retain these fields for that real receiving path without a fake read.
    #[allow(dead_code)]
    pub views: Option<native_framework::native_application_abi::SharedReference>,
    pub masked_views: Option<native_framework::native_application_abi::SharedReference>,
    #[allow(dead_code)]
    pub update_sequence_numbers: BTreeMap<i32, i64>,
}
impl Widget {
    pub fn new(id: i32) -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(WidgetFields { id, restored_id: 0,
            host: None, provider: None, options: None, tracking_update: false,
            views: None, masked_views: None, update_sequence_numbers: BTreeMap::new() }) })
    }
}
/// The original Provider.widgets slot owns the same Widget and its actual Host.
/// The enclosing Provider is independently rooted by State.providers throughout
/// this selected service lifetime. No current path removes or reparents it;
/// admitting such a writer requires its matching parent/source store protocol.
pub(in crate::appwidget_service) struct ProviderWidget {
    pub widget: Arc<Widget>,
    pub _host_root: Option<Arc<Host>>,
}
/// A local outward view of one Widget, with its original parent objects alive
/// through the operation and final Widget release. It cannot outlive this Service
/// borrow; there is no Widget API or queued bare-Widget escape in this component.
pub(in crate::appwidget_service) struct WidgetLoan<'a> {
    widget: Arc<Widget>,
    _host: Option<Arc<Host>>,
    _provider: Option<Arc<Provider>>,
    _service: std::marker::PhantomData<&'a crate::appwidget_service::service_impl::AppWidgetServiceImpl>,
}
impl WidgetLoan<'_> {
    pub fn object(&self) -> &Arc<Widget> { &self.widget }
}
impl std::ops::Deref for WidgetLoan<'_> {
    type Target = Widget;
    fn deref(&self) -> &Widget { &self.widget }
}
impl<'a> WidgetLoan<'a> {
    pub fn new(_service: &'a crate::appwidget_service::service_impl::AppWidgetServiceImpl, widget: Arc<Widget>)
        -> crate::appwidget_service::service_impl::Result<Self> {
        let host = widget.host()?;
        let provider = widget.provider()?;
        Ok(Self { widget, _host: host, _provider: provider, _service: std::marker::PhantomData })
    }
}
impl Widget {
    pub fn host(&self) -> crate::appwidget_service::service_impl::Result<Option<Arc<Host>>> {
        let parent = self.fields.lock().host.clone();
        parent.map(|parent| parent.upgrade().ok_or_else(|| missing_parent("Host"))).transpose()
    }
    pub fn provider(&self) -> crate::appwidget_service::service_impl::Result<Option<Arc<Provider>>> {
        let parent = self.fields.lock().provider.clone();
        parent.map(|parent| parent.upgrade().ok_or_else(|| missing_parent("Provider"))).transpose()
    }
}
fn missing_parent(parent: &str) -> native_framework::native_handler_runtime::CallbackFailure {
    native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, format!("AppWidget inward {parent} outlived its original field/source root")))
}
pub(in crate::appwidget_service) struct LoadedWidget { pub widget: Arc<Widget>, pub host_tag: i32, pub provider_tag: i32 }

/// Original Pair<Integer,String> ArraySet order: captured signed Java hash with
/// insertion at the END of an equal-hash run, and equality de-duplication. This
/// is a Rust representation of this field, not a different permission authority.
pub(in crate::appwidget_service) struct BindPermission { pub user: i32, pub package: Vec<u16>, hash: i32 }
#[derive(Default)]
pub(in crate::appwidget_service) struct State {
    pub providers: Vec<Arc<Provider>>, pub hosts: Vec<Arc<Host>>, pub widgets: Vec<Arc<Widget>>,
    pub bind_permissions: Vec<BindPermission>, pub loaded_users: BTreeSet<i32>,
    pub next_widget_ids: BTreeMap<i32, i32>,
}
pub(in crate::appwidget_service) fn string_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}
impl State {
    pub fn provider(&self, id: &ProviderId) -> Option<Arc<Provider>> {
        self.providers.iter().find(|entry| entry.fields.lock().id == *id).cloned()
    }
    pub fn provider_by_tag(&self, tag: i32) -> Option<Arc<Provider>> {
        if tag < 0 { return None; }
        self.providers.iter().find(|entry| entry.fields.lock().tag == tag).cloned()
    }
    pub fn host_by_tag(&self, tag: i32) -> Option<Arc<Host>> {
        if tag < 0 { return None; }
        self.hosts.iter().find(|entry| entry.fields.lock().tag == tag).cloned()
    }
    pub fn clear_tags(&self) {
        for provider in &self.providers { provider.fields.lock().tag = -1; }
        for host in &self.hosts { host.fields.lock().tag = -1; }
    }
    pub fn tag_providers_hosts(&self) {
        for (index, provider) in self.providers.iter().enumerate() { provider.fields.lock().tag = index as i32; }
        for (index, host) in self.hosts.iter().enumerate() { host.fields.lock().tag = index as i32; }
    }
    pub fn set_min_widget_id(&mut self, user: i32, minimum: i32) {
        let next = self.next_widget_ids.get(&user).copied().unwrap_or(1);
        if next < minimum { self.next_widget_ids.insert(user, minimum); }
    }
    pub fn add_bind_permission(&mut self, user: i32, package: Vec<u16>) {
        let hash = user ^ string_hash(&package);
        if self.bind_permissions.iter().any(|entry| entry.hash == hash && entry.user == user && entry.package == package) { return; }
        let index = self.bind_permissions.partition_point(|entry| entry.hash <= hash);
        self.bind_permissions.insert(index, BindPermission { user, package, hash });
    }
}
