// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherPrefs, with the same Context-selected SharedPreferencesImpl.
//! Items select original files; no APP preference state/cache or disk writer is made.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, Error};
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::{Editor, NativeSharedPreferences};
use std::borrow::Cow;
use std::sync::{Arc, Mutex};

const ENCRYPTED_FILE: &str = "com.android.launcher3.prefs";
const DEVICE_FILE: &str = "com.android.launcher3.device.prefs";
const BOOT_AWARE_FILE: &str = "boot_aware_prefs";

pub struct Item<T> {
    pub key: Cow<'static, str>,
    backed_up: bool,
    boot_aware: bool,
    default: T,
}
/// Original Item file-selection metadata. Contextual defaults are not read by
/// chooseSharedPreferences, put, has or listener registration.
pub trait PreferenceKey {
    fn key(&self) -> &str;
    fn backed_up(&self) -> bool;
    fn boot_aware(&self) -> bool;
}
impl<T> PreferenceKey for Item<T> {
    fn key(&self) -> &str { self.key.as_ref() }
    fn backed_up(&self) -> bool { self.backed_up }
    fn boot_aware(&self) -> bool { self.boot_aware }
}
pub trait PreferenceItem<T>: PreferenceKey {
    fn default_value(&self, context: &InwardApplicationContext) -> Result<T, CallbackFailure>;
}
impl<T: Clone> PreferenceItem<T> for Item<T> {
    fn default_value(&self, _: &InwardApplicationContext) -> Result<T, CallbackFailure> { Ok(self.default.clone()) }
}
/// Original ALLOW_ROTATION ContextualItem. Its nullable cached default belongs
/// to that same item in Launcher class fields, not each constant borrow/caller.
pub struct ContextualBooleanItem;
pub const ALLOW_ROTATION: ContextualBooleanItem = ContextualBooleanItem;
impl PreferenceKey for ContextualBooleanItem {
    fn key(&self) -> &str { "pref_allowRotation" }
    fn backed_up(&self) -> bool { true }
    fn boot_aware(&self) -> bool { false }
}
impl PreferenceItem<bool> for ContextualBooleanItem {
    fn default_value(&self, context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        let fields = crate::image::class_fields()?;
        let cache = fields.allow_rotation_default_cache();
        if let Some(value) = *cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner) { return Ok(value); }
        // No lock crosses the original context supplier. A thrown supplier
        // leaves ContextualItem.default null, exactly as the original assignment.
        let info = fields.display_controller(context)?.get_info()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = crate::states::rotation_helper::RotationHelper::allow_rotation_default_value(&info)?;
        *cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value);
        let result = *cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        result.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
pub const GRID_NAME: Item<Option<String>> = Item { key: Cow::Borrowed("idp_grid_name"), backed_up: true,
    boot_aware: true, default: None };
pub const WORKSPACE_SIZE: Item<Option<String>> = Item { key: Cow::Borrowed("migration_src_workspace_size"),
    backed_up: true, boot_aware: true, default: Some(String::new()) };
pub const HOTSEAT_COUNT: Item<i32> = Item { key: Cow::Borrowed("migration_src_hotseat_count"),
    backed_up: true, boot_aware: true, default: -1 };
pub const DEVICE_TYPE: Item<i32> = Item { key: Cow::Borrowed("migration_src_device_type"),
    backed_up: true, boot_aware: true, default: 0 };
pub const DB_FILE: Item<Option<String>> = Item { key: Cow::Borrowed("migration_src_db_file"),
    backed_up: true, boot_aware: true, default: Some(String::new()) };
pub const TASKBAR_PINNING: Item<bool> = Item { key: Cow::Borrowed("TASKBAR_PINNING_KEY"),
    backed_up: true, boot_aware: false, default: false };
pub const RESTORE_DEVICE: Item<i32> = Item { key: Cow::Borrowed("restored_task_pending"),
    backed_up: true, boot_aware: true, default: 0 };
pub const ICON_STATE: Item<Option<String>> = Item { key: Cow::Borrowed("pref_icon_shape_path"),
    backed_up: false, boot_aware: true, default: Some(String::new()) };
pub const THEMED_ICONS: Item<bool> = Item { key: Cow::Borrowed("themed_icons"),
    backed_up: true, boot_aware: true, default: false };
pub const IS_STARTUP_DATA_MIGRATED: Item<bool> = Item { key: Cow::Borrowed("is_startup_data_boot_aware"),
    backed_up: false, boot_aware: true, default: false };

pub struct LauncherPrefs {
    encrypted_context: InwardApplicationContext,
    device_context: Context,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum File { Encrypted, Device, BootAware }

/// Original listener object plus its resident weak-key projections. The
/// projections are language ownership metadata, not extra registrations or a
/// preferences cache. The SDK declaration preserves original object identity.
pub struct PreferenceListener {
    registrations: Mutex<Vec<(File, native_shared_preferences_client::PreferenceListenerRegistration)>>,
    // Resident adapter releases return before retiring the original key.
    declaration: native_shared_preferences_client::PreferenceChangeListener,
}
impl PreferenceListener {
    pub fn new(declaration: native_shared_preferences_client::PreferenceChangeListener) -> Arc<Self> {
        Arc::new(Self { registrations: Mutex::new(Vec::new()), declaration })
    }
    fn retain_projection(&self, file: File,
        projection: native_shared_preferences_client::PreferenceListenerRegistration) {
        let retired = {
            let mut entries = self.registrations.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((_, entry)) = entries.iter_mut().find(|(key, _)| *key == file) {
                Some(std::mem::replace(entry, projection))
            } else { entries.push((file, projection)); None }
        };
        drop(retired);
    }
    fn retire_projection(&self, file: File) {
        let retired = {
            let mut entries = self.registrations.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            entries.iter().position(|(key, _)| *key == file).map(|index| entries.remove(index))
        };
        drop(retired);
    }
}

// Kotlin's getInner dispatch is over these original boxed value types. The
// compiled consumers choose the same typed operation, not a coercing decoder.
pub trait PreferenceValue: Clone {
    fn read(prefs: &NativeSharedPreferences, key: &str, default: &Self)
        -> Result<Self, CallbackFailure>;
    fn put(editor: &Editor, key: &str, value: &Self) -> Result<(), CallbackFailure>;
}
impl PreferenceValue for bool {
    fn read(p: &NativeSharedPreferences, k: &str, d: &Self) -> Result<Self, CallbackFailure> {
        p.get_boolean(k, *d)
    }
    fn put(e: &Editor, k: &str, v: &Self) -> Result<(), CallbackFailure> { e.put_boolean(k, *v).map(|_| ()) }
}
impl PreferenceValue for i32 {
    fn read(p: &NativeSharedPreferences, k: &str, d: &Self) -> Result<Self, CallbackFailure> {
        p.get_int(k, *d)
    }
    fn put(e: &Editor, k: &str, v: &Self) -> Result<(), CallbackFailure> { e.put_int(k, *v).map(|_| ()) }
}
impl PreferenceValue for Option<String> {
    fn read(p: &NativeSharedPreferences, k: &str, d: &Self) -> Result<Self, CallbackFailure> {
        p.get_string_optional(k).map(|value| value.or_else(|| d.clone()))
    }
    fn put(e: &Editor, k: &str, v: &Self) -> Result<(), CallbackFailure> {
        e.put_string(k, v.as_deref()).map(|_| ())
    }
}

pub enum Change<'a> {
    String(&'a Item<Option<String>>, Option<&'a str>),
    Integer(&'a Item<i32>, i32),
    Boolean(&'a Item<bool>, bool),
}
impl Change<'_> {
    fn item(&self) -> (&str, bool, bool) {
        match self {
            Self::String(item, _) => (item.key.as_ref(), item.backed_up, item.boot_aware),
            Self::Integer(item, _) => (item.key.as_ref(), item.backed_up, item.boot_aware),
            Self::Boolean(item, _) => (item.key.as_ref(), item.backed_up, item.boot_aware),
        }
    }
    fn put(&self, editor: &Editor) -> Result<(), CallbackFailure> {
        match self {
            Self::String(item, value) => editor.put_string(item.key.as_ref(), *value).map(|_| ()),
            Self::Integer(item, value) => editor.put_int(item.key.as_ref(), *value).map(|_| ()),
            Self::Boolean(item, value) => editor.put_boolean(item.key.as_ref(), *value).map(|_| ()),
        }
    }
}

impl LauncherPrefs {
    /// Original getPrefs(Context): evaluate this incoming Context's virtual
    /// Application getter before MODE_PRIVATE on that SAME returned instance.
    pub fn prefs_from_constructor(context: &native_view_client::ConstructorContext)
        -> Result<NativeSharedPreferences, CallbackFailure> {
        let issued = context.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_application_client::ApplicationContext::from(issued)
            .get_shared_preferences_named(ENCRYPTED_FILE)
    }
    /// Original companion getDevicePrefs(Context): getApplicationContext on
    /// the supplied receiver before selecting the same MODE_PRIVATE file.
    pub fn device_prefs(context:&InwardApplicationContext)->Result<NativeSharedPreferences,CallbackFailure>{
        let application=context.rooted()?;
        let sdk=Context::from(&application);
        let original=sdk.application_context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_context_sdk::Context::from(&original).shared_preferences(&DEVICE_FILE.to_utf16_vec(),0)
            .map_err(Error::into_callback_failure)
    }
    /// Kotlin map(chooseSharedPreferences).distinct() evaluates every original
    /// selection before the first registration. Publish each resident projection
    /// with its successful original registration, retaining a failed later prefix.
    pub fn add_listener<K: PreferenceKey>(&self, listener: &PreferenceListener, items: &[&K])
        -> Result<(), CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        let context = Context::from(&application);
        let mut preferences = Vec::new();
        for item in items {
            let file = self.selected_file(*item)?;
            let prefs = self.prefs(&context, file)?;
            if !preferences.iter().any(|(key, _)| *key == file) { preferences.push((file, prefs)); }
        }
        for (file, prefs) in preferences {
            let handler = context.main_executor_handler()?;
            let projection = prefs.register_listener(&listener.declaration,
                self.encrypted_context.source_binding().weak_owner(), &handler)?;
            listener.retain_projection(file, projection);
        }
        Ok(())
    }
    pub fn remove_listener<K: PreferenceKey>(&self, listener: &PreferenceListener, items: &[&K])
        -> Result<(), CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        let context = Context::from(&application);
        let mut preferences = Vec::new();
        for item in items {
            let file = self.selected_file(*item)?;
            let prefs = self.prefs(&context, file)?;
            if !preferences.iter().any(|(key, _)| *key == file) { preferences.push((file, prefs)); }
        }
        for (file, prefs) in preferences {
            prefs.unregister_listener(listener.declaration.key())?;
            listener.retire_projection(file);
        }
        Ok(())
    }
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let encrypted = Context::from(&application);
        let device_context = encrypted.create_device_protected_storage_context()
            .map_err(Error::into_callback_failure)?;
        Ok(Arc::new(Self { encrypted_context: context, device_context }))
    }
    fn prefs(&self, context: &Context, file: File) -> Result<NativeSharedPreferences, CallbackFailure> {
        let (context, name) = match file {
            File::Encrypted => (context, ENCRYPTED_FILE),
            File::Device => (context, DEVICE_FILE),
            File::BootAware => (&self.device_context, BOOT_AWARE_FILE),
        };
        context.shared_preferences(&name.to_utf16_vec(), 0)
            .map_err(Error::into_callback_failure)
    }
    pub fn is_startup_data_migrated(&self) -> Result<bool, CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        self.prefs(&Context::from(&application), File::BootAware)?
            .get_boolean(IS_STARTUP_DATA_MIGRATED.key.as_ref(), IS_STARTUP_DATA_MIGRATED.default)
    }
    fn selected_file(&self, item: &impl PreferenceKey) -> Result<File, CallbackFailure> {
        if crate::image::class_fields()?.boot_aware_startup_data_enabled()
            && item.boot_aware() && self.is_startup_data_migrated()? {
            Ok(File::BootAware)
        } else { Ok(if item.backed_up() { File::Encrypted } else { File::Device }) }
    }
    pub fn get<T: PreferenceValue>(&self, item: &impl PreferenceItem<T>) -> Result<T, CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        let default = item.default_value(&self.encrypted_context)?;
        let context = Context::from(&application);
        let prefs = self.prefs(&context, self.selected_file(item)?)?;
        T::read(&prefs, item.key(), &default)
    }
    pub fn has(&self, item: &impl PreferenceKey) -> Result<bool, CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        let context = Context::from(&application);
        self.prefs(&context, self.selected_file(item)?)?.contains(item.key())
    }
    pub fn put<T: PreferenceValue>(&self, item: &impl PreferenceKey, value: T) -> Result<(), CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        let context = Context::from(&application);
        let mut files = vec![self.prefs(&context,
            if item.backed_up() { File::Encrypted } else { File::Device })?];
        if crate::image::class_fields()?.boot_aware_startup_data_enabled() && item.boot_aware() {
            files.push(self.prefs(&context, File::BootAware)?);
        }
        let mut editors = Vec::new();
        for prefs in files {
            let editor = prefs.edit()?;
            T::put(&editor, item.key(), &value)?;
            editors.push(editor);
        }
        for editor in editors { editor.apply()?; }
        Ok(())
    }
    pub fn put_all(&self, changes: &[Change<'_>]) -> Result<(), CallbackFailure> {
        let (editors, _application) = self.prepare_to_put_values(changes)?;
        for editor in editors { editor.apply()?; }
        Ok(())
    }
    pub fn put_sync(&self, changes: &[Change<'_>]) -> Result<(), CallbackFailure> {
        let (editors, _application) = self.prepare_to_put_values(changes)?;
        for editor in editors { let _ = editor.commit()?; }
        Ok(())
    }
    pub fn remove_sync(&self, item: &impl PreferenceKey) -> Result<(), CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        let context = Context::from(&application);
        let file = if item.backed_up() { File::Encrypted } else { File::Device };
        let mut editors = vec![self.prefs(&context, file)?.edit()?];
        if crate::image::class_fields()?.boot_aware_startup_data_enabled() && item.boot_aware() {
            editors.push(self.prefs(&context, File::BootAware)?.edit()?);
        }
        for editor in &editors { editor.remove(item.key())?; }
        for editor in editors { let _ = editor.commit()?; }
        Ok(())
    }
    fn prepare_to_put_values(&self, changes: &[Change<'_>])
        -> Result<(Vec<Editor>, native_application_client::ApplicationContext), CallbackFailure> {
        let application = self.encrypted_context.rooted()?;
        let context = Context::from(&application);
        // Original groupBy resolves encryptedPrefs for EVERY argument before
        // opening any Editor. Only two original file identities are possible.
        let mut groups: Vec<(File, NativeSharedPreferences, Vec<&Change<'_>>)> = Vec::new();
        for change in changes {
            let (_, backed_up, _) = change.item();
            let file = if backed_up { File::Encrypted } else { File::Device };
            let prefs = self.prefs(&context, file)?;
            if let Some((_, _, group)) = groups.iter_mut().find(|(key, _, _)| *key == file) {
                group.push(change);
            } else { groups.push((file, prefs, vec![change])); }
        }
        if crate::image::class_fields()?.boot_aware_startup_data_enabled() {
            let boot: Vec<_> = changes.iter().filter(|change| change.item().2).collect();
            if !boot.is_empty() { groups.push((File::BootAware, self.prefs(&context, File::BootAware)?, boot)); }
        }
        let mut editors = Vec::new();
        for (_, prefs, changes) in groups {
            let editor = prefs.edit()?;
            for change in changes { change.put(&editor)?; }
            editors.push(editor);
        }
        // All edits complete before the caller's first apply/commit.
        Ok((editors, application))
    }
}

/// Original backedUpItem factory, including runtime-computed immutable keys.
pub fn backed_up_item<T>(key: String, default: T, boot_aware: bool) -> Item<T> {
    Item { key: Cow::Owned(key), backed_up: true, boot_aware, default }
}
