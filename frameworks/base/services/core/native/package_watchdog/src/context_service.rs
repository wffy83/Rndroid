// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ExplicitHealthCheckController Context/PackageManager/ServiceConnection adapter.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::{SpIBinder, Strong};
use native_framework::native_activity_thread_runtime::{BindServiceRequest, NativeSystemActivityThread};
use native_framework::native_context_impl::{NativeServiceConnection, NativeServiceConnectionCallbacks};
use native_framework::native_explicit_health_check_client::{from_binder, IExplicitHealthCheckService, PackageConfig,
    EXTRA_PASSED_PACKAGE, EXTRA_REQUESTED_PACKAGES, EXTRA_SUPPORTED_PACKAGES, PACKAGE_CONFIG_CLASS};
use native_framework::native_bundle::{Bundle, ScalarValue, StringArrayListRead};
use native_framework::native_intent::{ComponentName, Intent};
use native_framework::OnResultListener;

fn gap(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
pub(super) fn null_dereference_failure() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view),
        root_view: None, get_cause: None, unknown_host: false, dead_system: false,
        java_error: false, thread_death: false, runtime_exception: true,
    };
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(native_throwable_text_abi::Description::utf8(
            "java.lang.NullPointerException", None), native_stack_trace_capture()),
        (&READOUT as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    native_framework::native_binder_death::failure::status_to_callback_failure(
        binder::Status::new_exception(binder::ExceptionCode::NULL_POINTER, None)
            .with_local_exception(original))
}
pub(super) fn resolve(context: &NativeApplicationContext)
    -> Result<Option<ResolvedHealthCheckService>, PackageWatchdogError> {
    let manager = context.package_manager()?.ok_or_else(null_dereference_failure)?;
    let Some(package) = manager.services_system_shared_library_package_name()? else { return Ok(None); };
    let package_utf16: Vec<u16> = package.to_utf16_vec();
    Ok(manager.system_service_components(EXPLICIT_HEALTH_CHECK_SERVICE_ACTION, Some(&package_utf16),
        context.user_id() as i32)?.into_iter().next().map(|service| ResolvedHealthCheckService {
            package_name: service.packageName, class_name: service.className,
            required_permission: service.permission,
        }))
}

pub struct ContextHealthCheckConnector {
    activity_thread: Arc<NativeSystemActivityThread>,
    context: NativeApplicationContext,
    connections: Mutex<BTreeMap<u64, NativeServiceConnection>>,
}
impl ContextHealthCheckConnector {
    pub fn new(activity_thread: Arc<NativeSystemActivityThread>, context: NativeApplicationContext) -> Self {
        Self { activity_thread, context, connections: Mutex::new(BTreeMap::new()) }
    }
}
impl ExplicitHealthCheckServiceConnector for ContextHealthCheckConnector {
    fn bind_as_user(&self, service: &ResolvedHealthCheckService, user_id: i32, generation: u64,
        callbacks: Arc<dyn ExplicitHealthCheckConnectionCallbacks>) -> Result<bool, PackageWatchdogError> {
        let connection = NativeServiceConnection::new(Arc::new(Connection(callbacks)));
        lock_unpoisoned(&self.connections).insert(generation, connection.clone());
        self.activity_thread.bind_service_from_context(&self.context, &connection, BindServiceRequest {
            intent: Intent { component: Some(ComponentName::new(service.package_name.clone(), service.class_name.clone())),
                ..Default::default() }, user_id, flags: 1, instance_name: None,
        }).map_err(|error| Box::new(error) as PackageWatchdogError)
    }
    fn unbind(&self, generation: u64) -> Result<(), PackageWatchdogError> {
        let connection = lock_unpoisoned(&self.connections).get(&generation).cloned()
            .ok_or_else(|| gap("ExplicitHealthCheckController original connection reference missing"))?;
        self.activity_thread.unbind_service_from_context(&self.context, &connection)?;
        lock_unpoisoned(&self.connections).remove(&generation);
        Ok(())
    }
}
struct Connection(Arc<dyn ExplicitHealthCheckConnectionCallbacks>);
impl NativeServiceConnectionCallbacks for Connection {
    // Legacy entrypoints remain thin diagnostic adapters. The actual ActivityThread H invokes
    // the typed entries below, retaining the original callback error on its own main thread.
    fn on_service_connected(&self, component: &ComponentName, binder: &SpIBinder) -> Result<(), String> {
        self.on_service_connected_typed(component, binder).map_err(|e| e.to_string())
    }
    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String> {
        self.on_service_disconnected_typed(component).map_err(|e| e.to_string())
    }
    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String> {
        self.on_binding_died_typed(component).map_err(|e| e.to_string())
    }
    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String> {
        self.on_null_binding_typed(component).map_err(|e| e.to_string())
    }
    fn on_service_connected_typed(&self, _component: &ComponentName, binder: &SpIBinder) -> Result<(), CallbackFailure> {
        let remote = from_binder(binder.clone()).map_err(|error| callback_failure(error.into()))?;
        self.0.on_connected(Arc::new(Remote(remote)))
    }
    fn on_service_disconnected_typed(&self, _component: &ComponentName) -> Result<(), CallbackFailure> { self.0.on_disconnected() }
    fn on_binding_died_typed(&self, _component: &ComponentName) -> Result<(), CallbackFailure> { self.0.on_binding_died() }
    fn on_null_binding_typed(&self, _component: &ComponentName) -> Result<(), CallbackFailure> { self.0.on_null_binding() }
}
struct ResultListener<F>(F);
impl<F> OnResultListener for ResultListener<F>
where F: Fn(Option<Bundle>) -> Result<(), CallbackFailure> + Send + Sync + 'static {
    fn on_result(&self, result: Option<native_framework::native_bundle_object_client::Bundle>)
        -> Result<(), CallbackFailure> {
        let result = result.map(|bundle| unsafe {
            native_framework::native_bundle_object::BundleReference::from_owner_reference(bundle.as_owner_reference())
        }.original_callback_payload()).transpose()?;
        (self.0)(result)
    }
}
struct Remote(Strong<dyn IExplicitHealthCheckService>);
impl ExplicitHealthCheckRemote for Remote {
    fn set_passed_callback(&self, callback: Arc<dyn ExplicitHealthCheckResultCallback<Option<String>>>) -> binder::Result<()> {
        let listener = ResultListener(move |bundle: Option<Bundle>| {
            let bundle = bundle.ok_or_else(null_dereference_failure)?;
            let name = bundle.scalar_entries().map_err(CallbackFailure::new)?.into_iter()
                .find(|(key, _)| key == EXTRA_PASSED_PACKAGE).and_then(|(_, value)| match value {
                    ScalarValue::String(name) => name, _ => None,
                });
            callback.on_result(name)
        });
        self.0.set_callback(Some(native_framework::native_remote_callback::new_original(Arc::new(listener))?))
    }
    fn get_supported_packages(&self, callback: Arc<dyn ExplicitHealthCheckResultCallback<Vec<SupportedPackage>>>) -> binder::Result<()> {
        let listener = ResultListener(move |bundle: Option<Bundle>| {
            let bundle = bundle.ok_or_else(null_dereference_failure)?;
            let values = bundle.cache_quota_requests(EXTRA_SUPPORTED_PACKAGES, PACKAGE_CONFIG_CLASS,
                PackageConfig::read_from_parcel).map_err(CallbackFailure::new)?
                .ok_or_else(null_dereference_failure)?;
            let values = values.into_iter().map(|value| value.map(|value| SupportedPackage {
                package_name: value.package_name, health_check_timeout_millis: value.health_check_timeout_millis,
            }).ok_or_else(null_dereference_failure))
                .collect::<Result<Vec<_>, _>>()?;
            callback.on_result(values)
        });
        self.0.get_supported_packages(Some(native_framework::native_remote_callback::new_original(Arc::new(listener))?))
    }
    fn get_requested_packages(&self, callback: Arc<dyn ExplicitHealthCheckResultCallback<Option<Vec<Option<String>>>>>) -> binder::Result<()> {
        let listener = ResultListener(move |bundle: Option<Bundle>| {
            let bundle = bundle.ok_or_else(null_dereference_failure)?;
            let values = match bundle.string_array_list(EXTRA_REQUESTED_PACKAGES).map_err(CallbackFailure::new)? {
                StringArrayListRead::Value(values) => values,
                StringArrayListRead::TypeWarning => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::MAIN, "Bundle", "Key requested_packages expected ArrayList but value was a different type. The default value <null> was returned.");
                    None
                }
            };
            callback.on_result(values)
        });
        self.0.get_requested_packages(Some(native_framework::native_remote_callback::new_original(Arc::new(listener))?))
    }
    fn request(&self, package: Option<&str>) -> binder::Result<()> { self.0.request(package.map(str::to_owned)) }
    fn cancel(&self, package: Option<&str>) -> binder::Result<()> { self.0.cancel(package.map(str::to_owned)) }
}

pub struct ConnectivityHealthAuthority(crate::native_connectivity_module_connector_client::ConnectivityModuleConnector);
impl ConnectivityHealthAuthority { pub fn get_instance() -> Self {
    Self(crate::native_connectivity_module_connector_client::ConnectivityModuleConnector::get_instance())
} }
struct HealthListener(Arc<dyn ConnectivityHealthListener>);
impl crate::native_connectivity_module_connector_client::ConnectivityModuleHealthListener for HealthListener {
    fn on_network_stack_failure(&self, package: &str) -> Result<(), CallbackFailure> {
        self.0.on_network_stack_failure(package.to_owned())
    }
}
struct HealthRegistration;
impl ConnectivityHealthRegistration for HealthRegistration {}
impl ConnectivityModuleHealthAuthority for ConnectivityHealthAuthority {
    fn register_health_listener(&self, listener: Arc<dyn ConnectivityHealthListener>)
        -> Result<Arc<dyn ConnectivityHealthRegistration>, PackageWatchdogError> {
        self.0.register_health_listener(Arc::new(HealthListener(listener)));
        // Original singleton retains the listener; dropping this bookkeeping lease does not
        // unregister (the original Connector has no unregisterHealthListener operation).
        Ok(Arc::new(HealthRegistration))
    }
}
