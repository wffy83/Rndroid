// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VoicemailContentProvider's actual superclass, two table delegates and startup
//! task. These objects retain the original first CallLog helper and Contexts.
use super::call_log_database::CallLogDatabaseHelper;
use super::call_log_insertion::DefaultCallLogInsertionHelper;
use super::task_scheduler::{PerformTask, TaskScheduler};
use super::voicemail_permissions::VoicemailPermissions;
use native_application_abi::SourceBinding;
use native_content_provider_client::ContentProvider;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

pub(crate) const CLASS: &str = "com.android.providers.contacts.VoicemailContentProvider";
pub(crate) const SIMPLE_NAME: &str = "VoicemailContentProvider";
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn required<T>(value: Option<T>) -> Result<T, CallbackFailure> {
    value.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

// The same immutable source-query projection owned by each original delegate.
pub(crate) struct VoicemailContentTable {
    #[allow(dead_code)]
    // Original mutation/file-serving capture; startup queries still use helper.
    pub(crate) context: Context,
    pub(crate) helper: Arc<CallLogDatabaseHelper>,
    #[allow(dead_code)]
    pub(crate) insertion: Arc<DefaultCallLogInsertionHelper>,
    #[allow(dead_code)]
    pub(crate) projection: Vec<(Vec<u16>, Vec<u16>)>,
}
impl VoicemailContentTable {
    fn new(
        context: Context,
        helper: Arc<CallLogDatabaseHelper>,
        insertion: Arc<DefaultCallLogInsertionHelper>,
    ) -> Result<Self, CallbackFailure> {
        // Original projection creation happens after mContext/mDbHelper are set
        // and before the insertion-helper field is assigned. Resolve the actual
        // localized resource here, not a hardcoded English display-name prefix.
        let mut projection: Vec<_> = [
            "_id",
            "number",
            "date",
            "duration",
            "new",
            "is_read",
            "transcription",
            "transcription_state",
            "state",
            "source_data",
            "source_package",
            "has_content",
            "mime_type",
            "_data",
            "subscription_component_name",
            "subscription_id",
            "dirty",
            "deleted",
            "last_modified",
            "backed_up",
            "restored",
            "archived",
            "is_omtp_voicemail",
        ]
        .into_iter()
        .map(|column| (units(column), units(column)))
        .collect();
        let resources =
            required(context.context_resources().map_err(
                native_system_resources_client::ResourceReadError::into_callback_failure,
            )?)?;
        let prefix = resources
            .string(super::resource_ids::app::VOICEMAIL_FROM_COLUMN)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let mut display_name = vec![u16::from(b'\'')];
        for unit in prefix.encode_utf16() {
            display_name.push(unit);
            if unit == u16::from(b'\'') {
                display_name.push(unit);
            }
        }
        display_name.extend(units("' || number"));
        projection.push((units("_display_name"), display_name));
        projection.push((units("_size"), units("NULL")));
        // ProjectionMap extends ArrayMap. Stable sort retains collision order.
        projection.sort_by_key(|(key, _)| java_hash(key));
        Ok(Self {
            context,
            helper,
            insertion,
            projection,
        })
    }
    fn source_packages(&self) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        self.helper
            .select_distinct_column("calls", "source_package")
    }
}
pub(crate) struct VoicemailStatusTable {
    #[allow(dead_code)] // Original context capture for the later status mutation path.
    pub(crate) context: Context,
    pub(crate) helper: Arc<CallLogDatabaseHelper>,
}
impl VoicemailStatusTable {
    fn source_packages(&self) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        self.helper
            .select_distinct_column("voicemail_status", "source_package")
    }
}
fn java_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}

#[derive(Default)]
struct Fields {
    source: Option<SourceBinding>,
    permissions: Option<Arc<VoicemailPermissions>>,
    content_table: Option<Arc<VoicemailContentTable>>,
    status_table: Option<Arc<VoicemailStatusTable>>,
    scheduler: Option<Arc<TaskScheduler<()>>>,
}
pub(crate) struct VoicemailContentProvider {
    base: ContentProvider,
    fields: Mutex<Fields>,
}
impl VoicemailContentProvider {
    pub(crate) fn new() -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self {
            base: ContentProvider::new()?,
            fields: Mutex::new(Fields::default()),
        }))
    }
    pub(crate) fn superclass(&self) -> native_content_provider_abi::Reference {
        self.base.as_reference()
    }
    pub(crate) fn context(&self) -> Result<Context, CallbackFailure> {
        Ok(Context::from_borrowed(&required(self.base.context())?))
    }
    pub(crate) fn on_create(
        self: &Arc<Self>,
        source: SourceBinding,
    ) -> Result<bool, CallbackFailure> {
        lock(&self.fields).source = Some(source.clone());
        if verbose() {
            log(
                2,
                &format!(
                    "onCreate: {SIMPLE_NAME} user={}",
                    native_process_uid::my_uid() / 100_000
                ),
            )?;
        }
        self.performance("start")?;
        let context = self.context()?;
        self.base.set_read_permission(Some(&units(
            "com.android.voicemail.permission.ADD_VOICEMAIL",
        )))?;
        self.base.set_write_permission(Some(&units(
            "com.android.voicemail.permission.ADD_VOICEMAIL",
        )))?;
        self.base.set_app_ops(52, 52);
        lock(&self.fields).permissions = Some(Arc::new(VoicemailPermissions::new(context.clone())));
        let code = required(source.rooted())?;
        // Preserve left-to-right constructor argument evaluation. In particular
        // getInstance(helper) precedes getInstance(insertion) and its resource read.
        let helper = CallLogDatabaseHelper::instance(&context, &code)?;
        let insertion = DefaultCallLogInsertionHelper::instance(&context, &source)?;
        let content = VoicemailContentTable::new(context.clone(), helper, insertion)?;
        lock(&self.fields).content_table = Some(Arc::new(content));
        let helper = CallLogDatabaseHelper::instance(&context, &code)?;
        lock(&self.fields).status_table = Some(Arc::new(VoicemailStatusTable {
            context: context.clone(),
            helper,
        }));
        let scheduler = TaskScheduler::new(&units(SIMPLE_NAME), &source);
        lock(&self.fields).scheduler = Some(scheduler.clone());
        scheduler.schedule(self.clone(), 0, None)?;
        super::package_monitor::ContactsPackageMonitor::start(&context, &source)?;
        self.performance("finish")?;
        Ok(true)
    }
    #[allow(dead_code)] // Original positive voicemail cleanup accessor, not a false startup read.
    pub(crate) fn permissions(&self) -> Result<Arc<VoicemailPermissions>, CallbackFailure> {
        required(lock(&self.fields).permissions.clone())
    }
    pub(crate) fn content_table(&self) -> Result<Arc<VoicemailContentTable>, CallbackFailure> {
        required(lock(&self.fields).content_table.clone())
    }
    pub(crate) fn status_table(&self) -> Result<Arc<VoicemailStatusTable>, CallbackFailure> {
        required(lock(&self.fields).status_table.clone())
    }
    fn performance(&self, suffix: &str) -> Result<(), CallbackFailure> {
        if native_log_output::is_loggable("ContactsPerf", 4) {
            native_log_output::info_nullable(
                native_log_output::MAIN,
                Some(&units("ContactsPerf")),
                Some(&units(&format!("{SIMPLE_NAME}.onCreate {suffix}"))),
            )?;
        }
        Ok(())
    }
    fn remove_stale_packages(&self) -> Result<(), CallbackFailure> {
        if verbose() {
            log(2, "scanStalePackages start")?;
        }
        let mut packages = self.content_table()?.source_packages()?;
        for package in self.status_table()?.source_packages()? {
            if !packages.contains(&package) {
                let hash = java_hash(&package);
                let index = packages
                    .iter()
                    .position(|other| java_hash(other) > hash)
                    .unwrap_or(packages.len());
                packages.insert(index, package);
            }
        }
        for package in packages.iter().rev() {
            let installed =
                super::package_monitor::is_package_installed(&self.context()?, package)?;
            if verbose() {
                let mut text = units("  ");
                text.extend_from_slice(package);
                text.extend(units(if installed { " installed" } else { " removed" }));
                native_log_output::verbose_nullable(
                    native_log_output::MAIN,
                    Some(&units("VoicemailProvider")),
                    Some(&text),
                )?;
            }
            if !installed {
                self.remove_by_source_package(package)?;
            }
        }
        if verbose() {
            log(2, "scanStalePackages finish")?;
        }
        Ok(())
    }
    pub(crate) fn remove_by_source_package(&self, package: &[u16]) -> Result<(), CallbackFailure> {
        // The original invokes this SAME provider's two delete paths, including
        // permission, file deletion and real notification behavior, in order.
        super::voicemail_cleanup::remove_content(self, package)?;
        super::voicemail_cleanup::remove_status(self, package)
    }
}
impl PerformTask<()> for VoicemailContentProvider {
    fn on_perform_task(
        self: Arc<Self>,
        task: i32,
        _arg: Option<()>,
    ) -> Result<(), CallbackFailure> {
        if task == 0 {
            self.remove_stale_packages()?;
        }
        Ok(())
    }
}
fn verbose() -> bool {
    static VALUE: once_cell::sync::OnceCell<bool> = once_cell::sync::OnceCell::new();
    *VALUE.get_or_init(|| native_log_output::is_loggable("VoicemailProvider", 2))
}
fn log(priority: i32, message: &str) -> Result<(), CallbackFailure> {
    let tag = units("VoicemailProvider");
    let message = units(message);
    if priority == 2 {
        native_log_output::verbose_nullable(native_log_output::MAIN, Some(&tag), Some(&message))?;
    } else {
        native_log_output::info_nullable(native_log_output::MAIN, Some(&tag), Some(&message))?;
    }
    Ok(())
}
