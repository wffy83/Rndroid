// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original first-user scan's Package/handler operations, on the same objects.
//! No state-diff producer, extra authority or replacement callback collection.
#[cfg(target_os = "android")]
use native_framework::native_array_set;
#[cfg(native_services_image)]
use native_framework::native_array_map;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct ActivityKey(Option<ComponentName>);
#[cfg(target_os = "android")]
impl native_array_map::KeyHash for ActivityKey {
    fn original_hash(&self) -> i32 {
        self.0.as_ref().map_or(0, |value| {
            native_array_map::KeyHash::original_hash(value.package_name.as_str())
                .wrapping_add(native_array_map::KeyHash::original_hash(value.class_name.as_str()))
        })
    }
}
#[cfg(target_os = "android")]
type ActivityMap<T> = native_array_map::ArrayMap<ActivityKey, T>;
#[cfg(not(target_os = "android"))]
type ActivityMap<T> = BTreeMap<ActivityKey, T>;
// Stale shortcut IDs are the original ArraySet<String> value domain; this
// helper is not ShortcutInfo's lossless category-field representation.
#[cfg(target_os="android")]
type ShortcutIdSet=native_array_set::StringSet;
#[cfg(not(target_os="android"))]
type ShortcutIdSet=BTreeSet<String>;
fn shortcuts_to_activities(package: &ShortcutPackageObject) -> ActivityMap<Vec<ShortcutInfo>> {
    let _monitor = package.monitor().enter();
    let mut activities = ActivityMap::<Vec<ShortcutInfo>>::new();
    for shortcut in package.fields().shortcuts.values().rev() {
        if !shortcut.is_floating() {
            activities.entry(ActivityKey(shortcut.activity())).or_default().push(shortcut.clone());
        }
    }
    activities
}

impl ShortcutAuthority {
    pub(super) fn clean_up_package_locked(&self, name: &str, owner_user: u32, package_user: u32,
        app_still_exists: bool) -> Result<(), ShortcutError> {
        let was_loaded = lock(&self.state).users.contains_key(&owner_user);
        self.ensure_user_loaded(owner_user)?;
        let user = lock(&self.state).users[&owner_user].clone();
        let removed = if package_user == owner_user {
            let removed = user.fields().packages.remove(name);
            if let Some(package) = &removed {
                self.package_app_search_action(package, ShortcutAppSearchAction::RemoveAll)?;
            }
            self.boot.clean_package_bitmap_directory(&self.paths.bitmap_directory(owner_user, name))?;
            removed
        } else { None };
        let retired = user.fields().launchers.remove(&(package_user, name.into()));
        drop(retired);
        {
            let mut fields = user.fields();
            for launcher in fields.launchers.values_mut() {
                let retired = launcher.pinned_shortcuts.remove(&(package_user, name.into()));
                drop(retired);
            }
        }
        let packages = user.fields().packages.values().cloned().collect::<Vec<_>>();
        for package in packages {
            self.refresh_package_pinned_flags(&user, &package)?;
        }
        if removed.is_some() {
            self.boot.post_notify_listeners(self.myself.upgrade().expect("active original Service"), name, owner_user)?;
        }
        if app_still_exists && package_user == owner_user { self.rescan_package(owner_user, name, true)?; }
        if !app_still_exists && package_user == owner_user {
            if let Some(package) = removed {
                self.boot.post_package_work(package.rooted()?, ShortcutPackageWork::Remove, false, 0)?;
            }
        }
        if !was_loaded {
            self.save_dirty_info()?;
            lock(&self.state).users.remove(&owner_user);
        }
        Ok(())
    }

    fn refresh_package_pinned_flags(&self, user: &ShortcutUserObject, package: &ShortcutPackageObject)
        -> Result<(), ShortcutError> {
        let (name, package_user) = { let fields = package.fields();
            (fields.package_name.clone(), fields.package_user_id) };
        let pinned = user.fields().launchers.values().filter_map(|launcher|
            launcher.pinned_shortcuts.get(&(package_user, name.clone())))
            .flatten().cloned().collect::<BTreeSet<_>>();
        {
            let _monitor = package.monitor().enter();
            for shortcut in package.fields().shortcuts.values_mut() {
                if pinned.contains(&shortcut.id()) { shortcut.fields_mut().flags |= FLAG_PINNED; }
                else { shortcut.fields_mut().flags &= !FLAG_PINNED; }
            }
        }
        if !user.fields().launchers.is_empty() {
            // The original next statement is forAllLaunchers(scheduleSave). An
            // actual restored/stale launcher needs its same-object escaping
            // public Message source; do not substitute the old typed/id callback.
            return Err(ShortcutError::Dependency("NativeBoundary: actual Launcher PackageItem save source is not paired".into()));
        }
        let _monitor = package.monitor().enter();
        remove_orphans(&mut package.fields());
        Ok(())
    }

    pub(super) fn save_launcher_original(&self, launcher: &ShortcutLauncher) -> Result<(), ShortcutError> {
        { let _monitor = launcher.monitor.0.enter(); self.wait_item_bitmap_saves(&launcher.bitmap_saver)?; }
        let path = self.paths.launcher_file(launcher.owner_user_id, &launcher.package_name, launcher.package_user_id);
        let _monitor = launcher.monitor.0.enter();
        #[cfg(target_os = "android")]
        self.paths.save_launcher_reported(&path, launcher,
            &mut |prefix, path, cause| self.boot.report_package_file_error(prefix, path, cause),
            &mut || self.boot.protect_package_file(&path))?;
        #[cfg(not(target_os = "android"))]
        {
        match self.paths.save_launcher(launcher) {
            Err(ShortcutError::Original(cause)) if native_throwable_sdk::has_catch_membership(&cause,
                native_throwable_sdk::CatchMembership::IOException) => {
                self.boot.report_package_file_error("Failed to write to file ", &path, cause)?;
            },
            Err(cause) => return Err(cause),
            Ok(()) => if let Err(cause) = self.boot.protect_package_file(&path) {
                match cause {
                    ShortcutError::Original(cause) if native_throwable_sdk::has_catch_membership(&cause,
                        native_throwable_sdk::CatchMembership::IOException) =>
                        self.boot.report_package_file_error("Failed to verity-protect ", &path, cause)?,
                    cause => return Err(cause),
                }
            },
        }
        }
        // This class really inherits PackageItem's empty AppSearch method; do
        // not route Launcher saves through Package's override or initialize it.
        Ok(())
    }

    pub(super) fn cleanup_user_bitmap_directories(&self, user_id: u32) -> Result<(), ShortcutError> {
        #[cfg(target_os = "android")]
        let start = self.boot.stat_start_time();
        self.ensure_user_loaded(user_id)?;
        let directory = native_file_path_client::FilePath::from_native_path(
            &self.paths.user_directory(user_id).join("bitmaps"))?;
        let Some(children) = directory.list_files().map_err(file_query)? else { return Ok(()); };
        for child in children {
            if !child.is_directory().map_err(file_query)? { continue; }
            let name = String::from_utf16(child.name()).map_err(|_| ShortcutError::Dependency(
                "NativeBoundary: non-scalar bitmap directory key".into()))?;
            let package = lock(&self.state).users[&user_id].fields().packages.get(&name).cloned();
            let Some(package) = package else {
                self.boot.clean_package_bitmap_directory(&self.paths.bitmap_directory(user_id, &name))?;
                continue;
            };
            self.attempt_restore_package(user_id, &name)?;
            let _monitor = package.monitor().enter();
            let saver = package.fields().bitmap_saver.clone();
            self.wait_item_bitmap_saves(&saver)?;
            let used = package.fields().shortcuts.values().rev().filter_map(|shortcut|
                shortcut.bitmap_path().as_ref().map(|path| path.rsplit('/').next().unwrap_or("")
                    .to_utf16_vec())).collect::<Vec<_>>();
            // Original enhanced-for dereferences listFiles' nullable result.
            let files = child.list_files().map_err(file_query)?
                .ok_or_else(|| ShortcutError::Original(native_throwable_sdk::null_pointer_failure()))?;
            for file in files {
                if !file.is_file().map_err(file_query)? { continue; }
                if !used.iter().any(|name| name.as_slice() == file.name()) {
                    let _ = file.delete().map_err(file_query)?;
                }
            }
        }
        #[cfg(target_os = "android")]
        self.boot.log_duration_stat(5, start)?;
        Ok(())
    }

    /// Original disableDynamicWithId selected by rescan. Package's monitor is
    /// distinct from Service.mLock and never replaced by its storage Mutex.
    pub fn disable_shortcut_for_rescan(&self, package: &ShortcutPackageObject, id: &str,
        override_immutable: bool, reason: i32, ignore_persisted: bool) -> Result<bool, ShortcutError> {
        self.delete_or_disable_for_scan(package, id, true, override_immutable, false, reason, ignore_persisted)
    }

    #[allow(clippy::too_many_arguments)]
    fn delete_or_disable_for_scan(&self, package: &ShortcutPackageObject, id: &str,
        disable: bool, override_immutable: bool, ignore_invisible: bool, reason: i32,
        ignore_persisted: bool) -> Result<bool, ShortcutError> {
        let _monitor = package.monitor().enter();
        let Some(old) = package.fields().shortcuts.get(id).cloned() else { return Ok(false); };
        let visible = old.disabled_reason() < DISABLED_REASON_RESTORE_ISSUE;
        if !old.is_enabled() && ignore_invisible && !visible { return Ok(false); }
        if !override_immutable && old.is_immutable() && visible {
            return Err(ShortcutError::Original(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Manifest shortcut ID={id} may not be manipulated via APIs")
                    .to_utf16_vec()))));
        }
        if !ignore_persisted {
            self.package_app_search_action(package, ShortcutAppSearchAction::RemoveIds(vec![id.into()]))?;
        }
        if old.has_flags(FLAG_PINNED | FLAG_CACHED_ALL) {
            let now = self.boot.wall_time_millis();
            let mut fields = package.fields();
            let value = fields.shortcuts.get_mut(id).expect("same Package monitor");
            value.fields_mut().rank = 0;
            value.fields_mut().flags &= !(FLAG_DYNAMIC | FLAG_MANIFEST);
            if disable {
                value.fields_mut().flags |= FLAG_DISABLED;
                if value.disabled_reason() == DISABLED_REASON_NOT_DISABLED { value.fields_mut().disabled_reason = reason; }
            }
            value.fields_mut().last_changed_timestamp = now;
            if value.activity().as_ref().map_or(false, |component| component.class_name == "android.__dummy__") {
                value.fields_mut().activity = None;
            }
            Ok(false)
        } else {
            let retired = package.fields().shortcuts.remove(id);
            if let Some(mut value) = retired {
                value.clear_icon();
                value.fields_mut().flags &= !(FLAG_DYNAMIC | FLAG_PINNED | FLAG_MANIFEST | FLAG_CACHED_ALL);
            }
            Ok(true)
        }
    }

    pub fn package_app_search_action(&self, package: &ShortcutPackageObject,
        action: ShortcutAppSearchAction) -> Result<(), ShortcutError> {
        if !self.app_search_enabled.load(Ordering::Relaxed) { return Ok(()); }
        if matches!(&action, ShortcutAppSearchAction::Save(values) if values.is_empty()) { return Ok(()); }
        let source = package.rooted()?;
        let runtime = source.user().fields().runtime.clone()
            .ok_or_else(|| ShortcutError::Dependency("NativeBoundary: original ShortcutUser constructor fields are absent".into()))?;
        runtime.0.package_app_search_action(source, action)
    }
    pub(super) fn new_package(&self, name: &str, user: u32) -> Result<ShortcutPackageObject, ShortcutError> {
        let mut fields = ShortcutPackage::new(name.into(), user, 0);
        fields.runtime = Some(self.boot.new_package_fields(name, user)?);
        let object = ShortcutPackageObject::new(fields);
        let parent = lock(&self.state).users[&user].clone();
        object.replace_user(&parent);
        Ok(object)
    }

    pub(super) fn package_activities_enabled(&self, package: &ShortcutPackageObject, user: u32)
        -> Result<bool, ShortcutError> {
        let mut checked = Vec::new();
        let shortcuts = package.fields().shortcuts.values().cloned().collect::<Vec<_>>();
        for shortcut in shortcuts.into_iter().rev() {
            let Some(activity) = shortcut.activity() else { continue; };
            if checked.contains(&activity) { continue; }
            checked.push(activity.clone());
            if !self.boot.activity_enabled_exported(&activity, user, false)? { return Ok(false); }
        }
        Ok(true)
    }

    pub(super) fn refresh_package_resources(&self, package: &ShortcutPackageObject, user: u32,
        is_new: bool) -> Result<(), ShortcutError> {
        // The original per-shortcut VERSION_LOWER gate uses the retained backup-source
        // version, not the mutable current package version or newly supplied signatures.
        let ids = package.fields().shortcuts.keys().cloned().collect::<Vec<_>>();
        for id in ids.into_iter().rev() {
            let should_restore = { let fields = package.fields();
                fields.shortcuts[&id].disabled_reason() == DISABLED_REASON_VERSION_LOWER
                    && fields.package_info.backup_source_version_code <= fields.package_info.version_code };
            if should_restore {
                self.boot.log_package_error(&format!("Restoring shortcut: {id}"))?;
                let mut fields = package.fields();
                let shortcut = fields.shortcuts.get_mut(&id).expect("same mLock shortcut");
                shortcut.fields_mut().flags &= !FLAG_DISABLED;
                shortcut.fields_mut().disabled_reason = DISABLED_REASON_NOT_DISABLED;
            }
        }
        self.boot.refresh_package_resources(package, user, is_new)
    }

    pub(super) fn publish_manifest_shortcuts(&self, package: &ShortcutPackageObject,
        manifest: Option<&[ShortcutInfo]>) -> Result<(), ShortcutError> {
        let mut stale=ShortcutIdSet::new();
        { let fields = package.fields();
            for shortcut in fields.shortcuts.values().rev() {
                if shortcut.has_flags(FLAG_MANIFEST) { stale.insert(shortcut.id()); }
            }
        }
        if let Some(manifest) = manifest {
            for value in manifest {
                let mut shortcut = value.clone();
                let old = package.fields().shortcuts.get(&shortcut.id()).cloned();
                let mut was_pinned = false;
                if let Some(old) = old {
                    if !old.has_flags(FLAG_IMMUTABLE) {
                        self.boot.log_package_error(&format!("Shortcut with ID={} exists but is not from AndroidManifest.xml, not updating.", shortcut.id()))?;
                        continue;
                    }
                    was_pinned = old.has_flags(FLAG_PINNED);
                    if was_pinned { shortcut.fields_mut().flags |= FLAG_PINNED; }
                }
                let disabled = !shortcut.is_enabled();
                if disabled && !was_pinned { continue; }
                let id = shortcut.id();
                // The new manifest value contains no mIcon bitmap. Replacing the old
                // original ShortcutInfo drops its retired canonical Intent references here.
                let retired = package.fields().shortcuts.remove(&id);
                drop(retired);
                self.boot.fix_shortcut_resources(&mut shortcut)?;
                package.fields().shortcuts.insert(id.clone(), shortcut);
                if !disabled { stale.remove(&id); }
            }
        }
        let ids = stale.iter().map(|value| value.to_owned()).collect::<Vec<_>>();
        for id in ids.into_iter().rev() {
            self.disable_shortcut_for_rescan(package, &id, true, DISABLED_REASON_APP_CHANGED, false)?;
        }
        {
            let mut fields = package.fields();
            remove_orphans(&mut fields);
        }
        self.adjust_package_ranks(package)?;
        Ok(())
    }

    pub(super) fn push_out_excess_shortcuts(&self, package: &ShortcutPackageObject)
        -> Result<(), ShortcutError> {
        let maximum = self.configuration().max_shortcuts_per_activity as usize;
        let activities = shortcuts_to_activities(package);
        for (_, mut shortcuts) in activities.into_iter().rev() {
            if shortcuts.len() <= maximum { continue; }
            shortcuts.sort_by_key(|shortcut| (!shortcut.has_flags(FLAG_MANIFEST), shortcut.rank() as i32));
            for shortcut in shortcuts.into_iter().skip(maximum).rev() {
                if shortcut.has_flags(FLAG_MANIFEST) {
                    self.boot.report_wtf_message("Found manifest shortcuts in excess list.")?;
                    continue;
                }
                self.delete_or_disable_for_scan(package, &shortcut.id(), false, false, true,
                    DISABLED_REASON_NOT_DISABLED, true)?;
            }
        }
        Ok(())
    }

    fn adjust_package_ranks(&self, package: &ShortcutPackageObject) -> Result<(), ShortcutError> {
        let now = self.boot.wall_time_millis();
        {
            let _monitor = package.monitor().enter();
            for shortcut in package.fields().shortcuts.values_mut().rev() {
                if shortcut.is_floating() && shortcut.rank() != 0 {
                    shortcut.fields_mut().last_changed_timestamp = now;
                    shortcut.fields_mut().rank = 0;
                }
            }
        }
        for (_, mut values) in shortcuts_to_activities(package).into_iter().rev() {
            values.sort_by(|left, right| (left.rank() as i32).cmp(&(right.rank() as i32))
                .then_with(|| right.rank_changed().cmp(&left.rank_changed()))
                .then_with(|| left.implicit_rank().cmp(&right.implicit_rank()))
                .then_with(|| left.id().encode_utf16().cmp(right.id().encode_utf16())));
            let mut rank = 0;
            for shortcut in values {
                if shortcut.has_flags(FLAG_MANIFEST) { continue; }
                if !shortcut.has_flags(FLAG_DYNAMIC) {
                    // sortShortcutsToActivities excludes floating values; a concurrent
                    // original mutation still follows the same wtf branch, not a rank.
                    self.boot.report_wtf_message("Non-dynamic shortcut found.")?;
                    continue;
                }
                let this_rank = rank;
                rank += 1;
                if shortcut.rank() != this_rank {
                    let _monitor = package.monitor().enter();
                    if let Some(shortcut) = package.fields().shortcuts.get_mut(&shortcut.id()) {
                        shortcut.fields_mut().last_changed_timestamp = now;
                        shortcut.fields_mut().rank = this_rank;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn package_shortcuts_changed(&self, package: ShortcutPackageObject,
        changed: Option<Vec<ShortcutInfo>>, removed: Option<Vec<ShortcutInfo>>) -> Result<(), ShortcutError> {
        let source = package.rooted()?;
        let (name, user) = { let fields = package.fields(); (fields.package_name.clone(), fields.package_user_id) };
        self.boot.post_package_work(source.clone(), ShortcutPackageWork::NotifyListeners, true, CALLBACK_DELAY_MILLIS)?;
        fn key_fields(values:Option<Vec<ShortcutInfo>>)->Result<Option<Vec<ShortcutInfo>>,ShortcutError>{
            values.map(|values|values.into_iter().map(|value|{
                if value.has_flags(FLAG_KEY_FIELDS_ONLY){Ok(value)}
                else{value.clone_filtered(CLONE_REMOVE_NON_KEY_INFO).map_err(ShortcutError::Original)}
            }).collect::<Result<Vec<_>,_>>()).transpose()
        }
        self.boot.post_change_callbacks(self.myself.upgrade().expect("active original service"), &name, user,
            key_fields(changed)?, key_fields(removed)?)?;
        // scheduleSave uses the distinct, constructor-created save Runner as both
        // Message.obj and callback identity, not sp's notification-debounce token.
        self.boot.post_package_work(source, ShortcutPackageWork::Save, true, CALLBACK_DELAY_MILLIS)
    }

    pub fn notify_package_listeners(&self, package: &str, user: u32) -> Result<(), ShortcutError> {
        #[cfg(target_os = "android")]
        {
            let result = (|| {
                let copy = { let _owner = self.owner_lock.enter();
                    if !self.is_user_unlocked_l(user)? { return Ok(()); }
                    lock(&self.state).package_listeners.clone() };
                for listener in copy.into_iter().rev() { listener.shortcut_changed(package, user).map_err(ShortcutError::Original)?; }
                Ok(())
            })();
            catch_original_exception(result)
        }
        #[cfg(not(target_os = "android"))]
        { let _ = (package, user); Err(ShortcutError::Dependency("Host sample does not execute Android launcher callbacks".into())) }
    }

    pub fn dispatch_change_callbacks(&self, package: &str, user: u32,
        changed: Option<&[ShortcutInfo]>, removed: Option<&[ShortcutInfo]>) -> Result<(), ShortcutError> {
        #[cfg(target_os = "android")]
        {
            let result = (|| {
                let copy = { let _owner = self.owner_lock.enter();
                    if !self.is_user_unlocked_l(user)? { return Ok(()); }
                    lock(&self.state).shortcut_change_callbacks.clone() };
                for callback in copy.into_iter().rev() {
                    if let Some(changed) = changed.filter(|values| !values.is_empty()) {
                        callback.shortcuts_added_or_updated(package, changed, user).map_err(ShortcutError::Original)?;
                    }
                    if let Some(removed) = removed.filter(|values| !values.is_empty()) {
                        callback.shortcuts_removed(package, removed, user).map_err(ShortcutError::Original)?;
                    }
                }
                Ok(())
            })();
            catch_original_exception(result)
        }
        #[cfg(not(target_os = "android"))]
        { let _ = (package, user, changed, removed); Err(ShortcutError::Dependency("Host sample does not execute Android shortcut callbacks".into())) }
    }

    pub fn dispatch_package_work(&self, source: &ShortcutPackageSource, work: ShortcutPackageWork)
        -> Result<(), ShortcutError> {
        let (name, user) = { let fields = source.package.fields(); (fields.package_name.clone(), fields.package_user_id) };
        match work {
            ShortcutPackageWork::NotifyListeners => self.notify_package_listeners(&name, user),
            ShortcutPackageWork::Remove => {
                let _monitor = source.package.monitor().enter();
                self.paths.delete_package(source.user().fields().user_id, &name).map_err(Into::into)
            },
            ShortcutPackageWork::Save => {
                let saver = source.package.fields().bitmap_saver.clone();
                { let _monitor = source.package.monitor().enter(); self.wait_item_bitmap_saves(&saver)?; }
                let path = self.paths.package_file(source.user().fields().user_id, &name);
                let _monitor = source.package.monitor().enter();
                let fields = source.package.fields().clone();
                #[cfg(target_os = "android")]
                self.paths.save_package_reported(&path, &fields,
                    &mut |prefix, path, cause| self.boot.report_package_file_error(prefix, path, cause),
                    &mut || self.boot.protect_package_file(&path))?;
                #[cfg(not(target_os = "android"))]
                {
                let saved = self.paths.save_package(&fields);
                match saved {
                    Err(ShortcutError::Original(cause)) if native_throwable_sdk::has_catch_membership(&cause,
                        native_throwable_sdk::CatchMembership::IOException) =>
                        self.boot.report_package_file_error("Failed to write to file ", &path, cause)?,
                    Err(cause) => return Err(cause),
                    Ok(()) => {
                        if let Err(cause) = self.boot.protect_package_file(&path) {
                            match cause {
                                ShortcutError::Original(cause) if native_throwable_sdk::has_catch_membership(&cause,
                                    native_throwable_sdk::CatchMembership::IOException) =>
                                    self.boot.report_package_file_error("Failed to verity-protect ", &path, cause)?,
                                cause => return Err(cause),
                            }
                        }
                    },
                }
                }
                // Dynamic dispatch is ShortcutPackage's actual override, not the
                // empty PackageItem superclass. Merge/clear transient values before
                // saveShortcutsAsync tests its constructor-captured selector.
                let (copy,retired)={
                    let mut fields=source.package.fields();
                    let mut copy=fields.shortcuts.clone();
                    // Original copy.putAll completes before clearing transient.
                    // On replacement, the old copy value is still rooted by
                    // mShortcuts; only native Arc headers retire under this loan.
                    for(id,shortcut)in &fields.transient_shortcuts{
                        copy.insert(id.clone(),shortcut.clone());
                    }
                    let retired=std::mem::take(&mut fields.transient_shortcuts);
                    (copy,retired)
                };
                // Cleared same-object handles retire after the storage loan.
                drop(retired);
                let shortcuts=copy.values().filter(|shortcut|shortcut.has_flags(FLAG_DYNAMIC|FLAG_MANIFEST))
                    .cloned().collect::<Vec<_>>();
                self.package_app_search_action(&source.package, ShortcutAppSearchAction::Save(shortcuts))
            },
        }
    }
}

fn file_query(cause: native_file_path_client::QueryError) -> ShortcutError {
    match native_file_path_client::OperationError::from(cause).into_uncaught() {
        Ok(cause) => ShortcutError::Original(unsafe {
            native_handler_runtime::CallbackFailure::from_uncaught(cause) }),
        Err(cause) => ShortcutError::Original(native_handler_runtime::CallbackFailure::new(cause)),
    }
}

#[cfg(target_os = "android")]
fn catch_original_exception(result: Result<(), ShortcutError>) -> Result<(), ShortcutError> {
    match result {
        Err(ShortcutError::Original(cause)) if native_throwable_sdk::is_exception(&cause) => Ok(()),
        result => result,
    }
}
