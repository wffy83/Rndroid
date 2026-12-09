// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FrameworkAppSearchConfig's class singleton, Bundle and listener, once in
//! service-appsearch. DeviceConfig owns its original static tables/parsers.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{denylist::Denylist, executors::ExecutorService};
use native_device_config_read::{
    DeviceConfigPropertiesExt, HandlerListener, NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties,
};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::{native_array_map::ArrayMap, native_monitor_client::Monitor};
use native_handler_runtime::CallbackFailure;
use native_icing_proto::{
    initialize::IcingSearchEngineOptions, optimize::GetOptimizeInfoResultProto,
};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard};

/// Original KEYS owner/value for the selected AppSearch path.
pub(crate) const KEYS: &[&str] = &[
    "min_time_interval_between_samples_millis",
    "sampling_interval_default",
    "sampling_interval_for_batch_call_stats",
    "sampling_interval_for_put_document_stats",
    "sampling_interval_for_initialize_stats",
    "sampling_interval_for_search_stats",
    "sampling_interval_for_global_search_stats",
    "sampling_interval_for_optimize_stats",
    "limit_config_max_document_size_bytes",
    "limit_config_max_document_count",
    "limit_config_max_suggestion_count",
    "bytes_optimize_threshold",
    "time_optimize_threshold",
    "doc_count_optimize_threshold",
    "min_time_optimize_threshold",
    "api_call_stats_limit",
    "denylist",
    "rate_limit_enabled",
    "rate_limit_task_queue_total_capacity",
    "rate_limit_task_queue_per_package_capacity_percentage",
    "rate_limit_api_costs",
    "icing_max_token_length",
    "icing_index_merge_size",
    "icing_document_store_namespace_id_fingerprint",
    "icing_optimize_rebuild_index_threshold",
    "icing_compression_level",
    "icing_use_read_only_search",
    "icing_use_pre_mapping_with_file_backed_vector",
    "icing_use_persistent_hashmap",
    "icing_max_page_bytes_limit",
];
enum Value {
    Int(i32),
    Long(i64),
    Float(f32),
    Boolean(bool),
    String(String),
}
struct Bundle {
    values: ArrayMap<String, Value>,
    denylist: Arc<Denylist>,
    rate: Arc<RateLimitConfig>,
    closed: bool,
}
struct Fields {
    monitor: Monitor,
    bundle: Mutex<Bundle>,
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Same config allocation. Escaping listener holds its exact fields, not a
/// strong backedge into this object's resident registration/executor.
pub struct FrameworkAppSearchConfig {
    fields: Arc<Fields>,
    registration: Mutex<Option<Arc<NativeDeviceConfigListenerRegistration>>>,
}
impl FrameworkAppSearchConfig {
    /// Original class double-checked singleton. Assignment follows successful
    /// initialize enqueue; a rejected construction does not publish the value.
    pub fn get_instance(
        executor: Arc<ExecutorService>,
        properties: SystemServerDeviceConfig,
        source: native_core_oj::native_application_abi::Reference,
    ) -> Result<Arc<Self>, CallbackFailure> {
        static MONITOR: OnceCell<Monitor> = OnceCell::new();
        static VALUE: Mutex<Option<Arc<FrameworkAppSearchConfig>>> = Mutex::new(None);
        if let Some(value) = lock(&VALUE).clone() {
            return Ok(value);
        }
        let _monitor = MONITOR.get_or_init(Monitor::new).enter();
        if let Some(value) = lock(&VALUE).clone() {
            return Ok(value);
        }
        let value = Arc::new(Self {
            fields: Arc::new(Fields {
                monitor: Monitor::new(),
                bundle: Mutex::new(Bundle {
                    values: ArrayMap::new(),
                    denylist: Denylist::empty(),
                    rate: RateLimitConfig::new(i32::MAX, 1.0, "")?,
                    closed: false,
                }),
            }),
            registration: Mutex::new(None),
        });
        let config = value.clone();
        let source = unsafe { native_core_oj::native_application_abi::SharedReference::from_owned(source) };
        let listener_executor = executor.clone();
        executor.execute(Box::new(move || {
            let fields = config.fields.clone();
            let executor = listener_executor.clone();
            let listener: Arc<HandlerListener> = Arc::new(move |properties| {
                let fields = fields.clone();
                executor.execute(Box::new(move || {
                    if properties.namespace != "appsearch" {
                        return Ok(());
                    }
                    fields.update(&properties)
                }))
            });
            // Original add precedes getProperties. An error after add leaves
            // that committed original registration in the class table.
            let registration = native_device_config_read::register_current_namespace_listener(
                "appsearch",
                listener,
                source.as_reference(),
            )
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let old = lock(&config.registration).replace(Arc::new(registration));
            drop(old);
            let values = properties
                .read_properties("appsearch", KEYS)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            config.fields.update(&values)
        }))?;
        *lock(&VALUE) = Some(value.clone());
        Ok(value)
    }
    /// Original close holds mLock, removes same listener before closed commit.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.fields.monitor.enter();
        if lock(&self.fields.bundle).closed {
            return Ok(());
        }
        let registration = lock(&self.registration).clone();
        if let Some(value) = registration {
            value
                .unregister()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        lock(&self.fields.bundle).closed = true;
        Ok(())
    }
    /// Original int operation on this owner's actual fields/objects.
    pub(crate) fn int(&self, key: &str, default: i32) -> Result<i32, CallbackFailure> {
        self.fields.int(key, default)
    }
    /// Original sampling interval operation on this owner's actual fields/objects.
    pub(crate) fn sampling_interval(&self, key: &str) -> Result<i32, CallbackFailure> {
        // Original getter holds the same reentrant mLock while evaluating the
        // default getter, even when its specialized Bundle key is present.
        let _monitor = self.fields.monitor.enter();
        self.fields
            .int(key, self.fields.int("sampling_interval_default", 10)?)
    }
    /// Original long operation on this owner's actual fields/objects.
    pub(crate) fn long(&self, key: &str, default: i64) -> Result<i64, CallbackFailure> {
        let _monitor = self.fields.monitor.enter();
        let bundle = lock(&self.fields.bundle);
        bundle.check_open()?;
        Ok(match bundle.values.get(key) {
            Some(Value::Long(value)) => *value,
            _ => default,
        })
    }
    /// Original boolean operation on this owner's actual fields/objects.
    pub(crate) fn boolean(&self, key: &str, default: bool) -> Result<bool, CallbackFailure> {
        self.fields.boolean(key, default)
    }
    /// Original float operation on this owner's actual fields/objects.
    pub(crate) fn float(&self, key: &str, default: f32) -> Result<f32, CallbackFailure> {
        let _monitor = self.fields.monitor.enter();
        let bundle = lock(&self.fields.bundle);
        bundle.check_open()?;
        Ok(match bundle.values.get(key) {
            Some(Value::Float(value)) => *value,
            _ => default,
        })
    }
    /// Same original immutable Denylist object, not a caller-owned policy table.
    pub fn denylist(&self) -> Result<Arc<Denylist>, CallbackFailure> {
        let _monitor = self.fields.monitor.enter();
        let bundle = lock(&self.fields.bundle);
        bundle.check_open()?;
        Ok(bundle.denylist.clone())
    }
    /// Live per-request getter including closed failure.
    pub fn rate_limit_enabled(&self) -> Result<bool, CallbackFailure> {
        self.boolean("rate_limit_enabled", false)
    }
    /// Original rate limit config operation on this owner's actual fields/objects.
    pub(crate) fn rate_limit_config(&self) -> Result<Arc<RateLimitConfig>, CallbackFailure> {
        let _monitor = self.fields.monitor.enter();
        let bundle = lock(&self.fields.bundle);
        bundle.check_open()?;
        Ok(bundle.rate.clone())
    }
}
impl Bundle {
    fn check_open(&self) -> Result<(), CallbackFailure> {
        if self.closed {
            Err(native_throwable_sdk::illegal_state_message(Some(
                &"Trying to use a closed AppSearchConfig instance."
                    .to_utf16_vec(),
            )))
        } else {
            Ok(())
        }
    }
}
impl Fields {
    fn int(&self, key: &str, default: i32) -> Result<i32, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let bundle = lock(&self.bundle);
        bundle.check_open()?;
        Ok(match bundle.values.get(key) {
            Some(Value::Int(value)) => *value,
            _ => default,
        })
    }
    fn boolean(&self, key: &str, default: bool) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let bundle = lock(&self.bundle);
        bundle.check_open()?;
        Ok(match bundle.values.get(key) {
            Some(Value::Boolean(value)) => *value,
            _ => default,
        })
    }
    fn update(&self, properties: &NativeDeviceConfigProperties) -> Result<(), CallbackFailure> {
        for (key, value) in &properties.properties {
            // Deleted/null keys retain the old Bundle value, not a stored default.
            let Some(text) = value else { continue; };
            // Denylist.create precedes mLock in the original switch. All other
            // Properties getter/parse/log evaluations happen inside that lock.
            let denylist = if key == "denylist" {
                Some(if text.is_empty() {
                    Denylist::empty()
                } else {
                    Denylist::new(text)?
                })
            } else {
                None
            };
            let _monitor = self.monitor.enter();
            let updated = match key.as_str() {
                "min_time_interval_between_samples_millis" => {
                    Value::Long(properties.get_long(key, 50))
                }
                name if name.starts_with("sampling_interval_") && KEYS.contains(&name) => {
                    Value::Int(properties.get_int(key, 10))
                }
                "limit_config_max_document_size_bytes" => {
                    Value::Int(properties.get_int(key, 512 * 1024))
                }
                "limit_config_max_document_count" | "limit_config_max_suggestion_count" => {
                    Value::Int(properties.get_int(key, 20_000))
                }
                "bytes_optimize_threshold" | "icing_index_merge_size" => {
                    Value::Int(properties.get_int(key, 1_048_576))
                }
                "time_optimize_threshold"
                | "rate_limit_task_queue_total_capacity"
                | "icing_max_page_bytes_limit" => Value::Int(properties.get_int(key, i32::MAX)),
                "doc_count_optimize_threshold" => Value::Int(properties.get_int(key, 10_000)),
                "min_time_optimize_threshold" | "api_call_stats_limit" => {
                    Value::Int(properties.get_int(key, 0))
                }
                "denylist" => {
                    let mut bundle = lock(&self.bundle);
                    let old = std::mem::replace(
                        &mut bundle.denylist,
                        denylist.expect("same original denylist switch entry"),
                    );
                    drop(bundle);
                    drop(old);
                    // Preserve the original switch fall-through: the denylist
                    // key is also stored as a boolean under that SAME key.
                    Value::Boolean(properties.get_boolean(key, false))
                }
                "rate_limit_enabled"
                | "icing_document_store_namespace_id_fingerprint"
                | "icing_use_pre_mapping_with_file_backed_vector"
                | "icing_use_persistent_hashmap" => {
                    Value::Boolean(properties.get_boolean(key, false))
                }
                "rate_limit_task_queue_per_package_capacity_percentage" => {
                    Value::Float(properties.get_float(key, 1.0))
                }
                "rate_limit_api_costs" => Value::String(text.clone()),
                "icing_max_token_length" => Value::Int(properties.get_int(key, 30)),
                "icing_optimize_rebuild_index_threshold" => {
                    Value::Float(properties.get_float(key, 0.0))
                }
                "icing_compression_level" => Value::Int(properties.get_int(key, 3)),
                "icing_use_read_only_search" => Value::Boolean(properties.get_boolean(key, true)),
                _ => continue,
            };
            let old = lock(&self.bundle).values.insert(key.clone(), updated);
            drop(old);
        }
        if self.boolean("rate_limit_enabled", false)? {
            let _monitor = self.monitor.enter();
            let (total, percent, costs, old) = {
                let bundle = lock(&self.bundle);
                (
                    match bundle.values.get("rate_limit_task_queue_total_capacity") {
                        Some(Value::Int(v)) => *v,
                        _ => i32::MAX,
                    },
                    match bundle
                        .values
                        .get("rate_limit_task_queue_per_package_capacity_percentage")
                    {
                        Some(Value::Float(v)) => *v,
                        _ => 1.0,
                    },
                    match bundle.values.get("rate_limit_api_costs") {
                        Some(Value::String(v)) => v.clone(),
                        _ => String::new(),
                    },
                    bundle.rate.clone(),
                )
            };
            if total != old.total
                || (total as f32 * percent) as i32 != old.per_package
                || costs != old.cost_string
            {
                let value = RateLimitConfig::new(total, percent, &costs)?;
                let old = std::mem::replace(&mut lock(&self.bundle).rate, value);
                drop(old);
            }
        }
        Ok(())
    }
}
/// Original immutable AppSearchRateLimitConfig and its actual default API costs.
pub(crate) struct RateLimitConfig {
    /// Original total field.
    pub(crate) total: i32,
    /// Original per package field.
    pub(crate) per_package: i32,
    cost_string: String,
    costs: ArrayMap<i32, i32>,
}
impl RateLimitConfig {
    /// Original cost operation on this owner's actual fields/objects.
    pub(crate) fn cost(&self, kind: i32) -> i32 {
        self.costs.get(&kind).copied().unwrap_or(1)
    }
    fn new(total: i32, percent: f32, text: &str) -> Result<Arc<Self>, CallbackFailure> {
        let mut costs = ArrayMap::new();
        if !text.trim_matches(|c: char| u32::from(c) <= 0x20).is_empty() {
            let text_units: Vec<_> = text.to_utf16_vec();
            for entry in crate::denylist::split(&text_units, 0x3b) {
                let entry = native_framework::native_app_search_manager::model::proto_text(entry);
                let separator = entry.find(':');
                let Some(separator) = separator.filter(|index| *index + 1 < entry.len()) else {
                    log(6, "AppSearchRateLimitConfi", &format!("No cost specified in entry: {entry}"))?; continue;
                };
                let number: Vec<_> = entry[separator + 1..].to_utf16_vec();
                let Some(cost) = native_core_oj::native_decimal_parse::i32_from_utf16(&number) else {
                    log(6, "AppSearchRateLimitConfi", &format!("Invalid cost for API cost entry: {entry}"))?; continue;
                };
                if cost < 0 {
                    log(
                        6,
                        "AppSearchRateLimitConfi",
                        &format!("API cost must be positive. Invalid entry: {entry}"),
                    )?;
                    continue;
                }
                let kind = crate::denylist::call_type(
                    &entry[..separator].to_utf16_vec(),
                );
                if kind == 0 {
                    log(
                        6,
                        "AppSearchRateLimitConfi",
                        &format!("Invalid API name for entry: {entry}"),
                    )?;
                    continue;
                }
                costs.insert(kind, cost);
            }
        }
        Ok(Arc::new(Self {
            total,
            per_package: (total as f32 * percent) as i32,
            cost_string: text.to_owned(),
            costs,
        }))
    }
}
/// Original log operation on this owner's actual fields/objects.
pub(crate) fn log(priority: i32, tag: &str, text: &str) -> Result<(), CallbackFailure> {
    let tag = tag.to_utf16_vec();
    let text = text.to_utf16_vec();
    match priority {
        4 => native_log_output::info_nullable(0, Some(&tag), Some(&text)),
        5 => native_log_output::warning_nullable(0, Some(&tag), Some(&text)),
        6 => native_log_output::error_nullable(0, Some(&tag), Some(&text)),
        _ => unreachable!("original AppSearch config Log overload"),
    }
    .map(|_| ())
}
impl native_appsearch_localstorage::Config for FrameworkAppSearchConfig {
    fn use_read_only_search(&self) -> Result<bool, CallbackFailure> {
        self.boolean("icing_use_read_only_search",true)
    }
    fn icing_options(&self, directory: &str) -> Result<IcingSearchEngineOptions, CallbackFailure> {
        let mut options = IcingSearchEngineOptions::new();
        options.set_base_dir(directory.to_owned());
        options.set_max_token_length(self.int("icing_max_token_length", 30)?);
        options.set_index_merge_size(self.int("icing_index_merge_size", 1_048_576)?);
        options.set_document_store_namespace_id_fingerprint(
            self.boolean("icing_document_store_namespace_id_fingerprint", false)?,
        );
        options.set_optimize_rebuild_index_threshold(
            self.float("icing_optimize_rebuild_index_threshold", 0.0)?,
        );
        options.set_compression_level(self.int("icing_compression_level", 3)?);
        {
            let _monitor = self.fields.monitor.enter();
            lock(&self.fields.bundle).check_open()?;
        }
        options.set_allow_circular_schema_definitions(true); // this matching API-34 product
        options.set_pre_mapping_fbv(
            self.boolean("icing_use_pre_mapping_with_file_backed_vector", false)?,
        );
        options.set_use_persistent_hash_map(self.boolean("icing_use_persistent_hashmap", false)?);
        Ok(options)
    }
    fn max_document_size_bytes(&self) -> Result<i32, CallbackFailure> {
        self.int("limit_config_max_document_size_bytes", 512 * 1024)
    }
    fn max_document_count(&self) -> Result<i32, CallbackFailure> {
        self.int("limit_config_max_document_count", 20_000)
    }
    fn should_optimize(&self, info: &GetOptimizeInfoResultProto) -> Result<bool, CallbackFailure> {
        let wanted = info.get_optimizable_docs()
            >= i64::from(self.int("doc_count_optimize_threshold", 10_000)?)
            || info.get_estimated_optimizable_bytes()
                >= i64::from(self.int("bytes_optimize_threshold", 1_048_576)?)
            || info.get_time_since_last_optimize_ms()
                >= i64::from(self.int("time_optimize_threshold", i32::MAX)?);
        if wanted
            && info.get_time_since_last_optimize_ms()
                < i64::from(self.int("min_time_optimize_threshold", 0)?)
        {
            log(4, "AppSearchOptimize", &format!("Skipping optimization because time since last optimize [{} ms] is lesser than the threshold for minimum time between optimizations [{} ms]",
                info.get_time_since_last_optimize_ms(), self.int("min_time_optimize_threshold", 0)?))?;
            Ok(false)
        } else {
            Ok(wanted)
        }
    }
}
