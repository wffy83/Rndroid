// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin original LauncherApps and Info SDK handles. No Package parcel/value
//! state, resource authority or manager implementation is linked into the APP.
use super::LauncherApps;
use super::super::PackageManager;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
type ListReceiver = unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;

/// One actual original LauncherActivityInfo allocation; clones keep the same
/// ActivityInfo, nested ApplicationInfo, component and PackageManager fields.
#[derive(Clone)]
pub struct LauncherActivityInfo(SharedReference);
/// Same actual received ActivityInfo, not an APP manifest or a later PM query.
#[derive(Clone)]
pub struct ActivityInfo(SharedReference);
/// Same actual received ApplicationInfo retained inside that ActivityInfo.
#[derive(Clone)]
pub struct ApplicationInfo(SharedReference);
/// The real Framework PackageInstaller.SessionInfo, not a copied APP record.
#[derive(Clone)]
pub struct SessionInfo(SharedReference);
/// Original PackageManager-cached PackageInstaller API object.
#[derive(Clone)]
pub struct PackageInstaller(SharedReference);
/// Same original ShortcutInfo received by LauncherApps, allocated in Frame.
/// Clones retain that object rather than cloning an APP value or its activity.
#[derive(Clone)]
pub struct ShortcutInfo(SharedReference);
impl ShortcutInfo {
    /// Adopts an original received ShortcutInfo API reference, including an
    /// element retained from LauncherApps.Callback.onShortcutsChanged.
    /// # Safety
    /// The owned reference was issued by this same-platform ShortcutInfo owner.
    pub unsafe fn from_owned_reference(value:Reference)->Self{Self(SharedReference::from_owned(value))}
    /// The same original ShortcutInfo API object for another Android API call.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Reads this original ShortcutInfo's package name.
    pub fn package(&self)->Result<Vec<u16>,CallbackFailure>{
        read_text(self.0.as_reference(),native_shortcut_info_sdk_package)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Reads this same ShortcutInfo's original ID.
    pub fn id(&self)->Result<Vec<u16>,CallbackFailure>{
        read_text(self.0.as_reference(),native_shortcut_info_sdk_id)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Reads the original nullable short label through its UTF-16 projection.
    pub fn short_label(&self)->Result<Option<Vec<u16>>,CallbackFailure>{read_text(self.0.as_reference(),native_shortcut_info_sdk_short_label)}
    /// Reads the original nullable long label through its UTF-16 projection.
    pub fn long_label(&self)->Result<Option<Vec<u16>>,CallbackFailure>{read_text(self.0.as_reference(),native_shortcut_info_sdk_long_label)}
    /// Returns the original ShortcutInfo user's identifier.
    pub fn user(&self)->i32{unsafe{native_shortcut_info_sdk_user(self.0.as_reference())}}
    /// Returns the same original nullable activity ComponentName.
    pub fn activity(&self)->Option<native_component_name_sdk::ComponentName>{
        let mut value=MaybeUninit::uninit();let mut present=false;
        unsafe{native_shortcut_info_sdk_activity(self.0.as_reference(),value.as_mut_ptr(),&mut present);
            if present{Some(native_component_name_sdk::ComponentName::from_owned_reference(value.assume_init()))}else{None}}
    }
    /// Returns the original last-changed timestamp of this same object.
    pub fn last_changed_timestamp(&self)->i64{unsafe{native_shortcut_info_sdk_last_changed(self.0.as_reference())}}
    /// Reads this original shortcut's dynamic flag.
    pub fn is_dynamic(&self)->bool{unsafe{native_shortcut_info_sdk_dynamic(self.0.as_reference())}}
    /// Reads this original shortcut's manifest-declaration flag.
    pub fn is_declared_in_manifest(&self)->bool{unsafe{native_shortcut_info_sdk_manifest(self.0.as_reference())}}
    /// Reads this original shortcut's enabled state.
    pub fn is_enabled(&self)->bool{unsafe{native_shortcut_info_sdk_enabled(self.0.as_reference())}}
}
impl LauncherApps {
    /// Loads this same shortcut's nullable original icon at the requested density.
    pub fn shortcut_icon_drawable(&self,shortcut:Option<&ShortcutInfo>,density:i32)
        ->Result<Option<native_drawable_client::Drawable>,CallbackFailure>{
        let mut output=MaybeUninit::uninit();let mut present=false;
        complete(unsafe{native_context_sdk_launcher_apps_shortcut_icon(self.as_reference(),
            shortcut.map_or(std::ptr::null(),|shortcut|shortcut.as_reference()),density,output.as_mut_ptr(),&mut present)})?;
        Ok(if present{Some(unsafe{native_drawable_client::Drawable::from_value(output.assume_init())})}else{None})
    }
    /// Original default ShortcutQuery with only queryFlags changed. Other
    /// selector variants are not synthesized from this selected caller.
    pub fn shortcuts(&self,flags:i32,user:Option<i32>)->Result<Vec<ShortcutInfo>,CallbackFailure>{
        // API: M:android.content.pm.LauncherApps#getShortcuts(android.content.pm.LauncherApps.ShortcutQuery,android.os.UserHandle)
        unsafe extern "C" fn receive(context:*mut c_void,values:*const Reference,length:usize)->*mut c_void{
            let output=&mut *context.cast::<Vec<ShortcutInfo>>();
            if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            for value in std::slice::from_raw_parts(values,length){output.push(ShortcutInfo(unsafe { SharedReference::from_owned(value.clone()) }));}
            std::ptr::null_mut()
        }
        let mut output=Vec::new();
        complete(unsafe{native_context_sdk_launcher_apps_shortcuts(self.as_reference(),flags,user.unwrap_or(0),
            user.is_some(),(&mut output as *mut Vec<ShortcutInfo>).cast(),receive)})?;
        Ok(output)
    }
    /// Queries the original LauncherApps shortcut-host permission for this caller.
    pub fn has_shortcut_host_permission(&self)->Result<bool,CallbackFailure>{
        let mut value=MaybeUninit::uninit();
        complete(unsafe{native_context_sdk_launcher_apps_shortcut_host_permission(self.as_reference(),value.as_mut_ptr())})?;
        Ok(unsafe{value.assume_init()})
    }
}
extern "C" {
    fn native_context_sdk_launcher_apps_shortcut_icon(manager:*const Reference,shortcut:*const Reference,
        density:i32,output:*mut native_drawable_client::class_abi::DrawableValue,present:*mut bool)->*mut c_void;
    fn native_context_sdk_launcher_apps_shortcuts(manager:*const Reference,flags:i32,user:i32,present:bool,
        context:*mut c_void,receive:ListReceiver)->*mut c_void;
    fn native_context_sdk_launcher_apps_shortcut_host_permission(manager:*const Reference,output:*mut bool)->*mut c_void;
    fn native_shortcut_info_sdk_package(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void;
    fn native_shortcut_info_sdk_id(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void;
    fn native_shortcut_info_sdk_short_label(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void;
    fn native_shortcut_info_sdk_long_label(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void;
    fn native_shortcut_info_sdk_user(value:*const Reference)->i32;
    fn native_shortcut_info_sdk_activity(value:*const Reference,output:*mut Reference,present:*mut bool);
    fn native_shortcut_info_sdk_last_changed(value:*const Reference)->i64;
    fn native_shortcut_info_sdk_dynamic(value:*const Reference)->bool;
    fn native_shortcut_info_sdk_manifest(value:*const Reference)->bool;
    fn native_shortcut_info_sdk_enabled(value:*const Reference)->bool;
}
impl PackageManager {
    /// Same original cached PackageInstaller, never a second installer client.
    pub fn package_installer(&self) -> Result<PackageInstaller, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_context_sdk_pm_package_installer(self.as_reference(), output.as_mut_ptr()) })?;
        // The canonical cache emits its synchronized PackageInstaller Arc.
        Ok(PackageInstaller(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
}
impl PackageInstaller {
    /// Same original opaque API object for constructor fields/identity.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
impl LauncherApps {
    /// Original actual service bulk query. A restored empty list still executes
    /// this IPC; it is never replaced by an APP-side empty-data selector.
    pub fn all_package_installer_sessions(&self) -> Result<Vec<SessionInfo>, CallbackFailure> {
        let mut output = Vec::new();
        complete(unsafe { native_context_sdk_launcher_apps_all_sessions(self.as_reference(),
            (&mut output as *mut Vec<SessionInfo>).cast(), receive_sessions) })?;
        Ok(output)
    }
    /// Original nonnull activity list, preserving a nullable package argument.
    pub fn activity_list(&self, package: Option<&[u16]>, user: Option<i32>)
        -> Result<Vec<LauncherActivityInfo>, CallbackFailure> {
        self.read_activity_list(package, user, native_context_sdk_launcher_apps_activity_list)
    }
    /// Original shortcut-configuration query, not getActivityList with a filter.
    pub fn shortcut_config_activity_list(&self, package: Option<&[u16]>, user: Option<i32>)
        -> Result<Vec<LauncherActivityInfo>, CallbackFailure> {
        self.read_activity_list(package, user, native_context_sdk_launcher_apps_shortcut_config_activity_list)
    }
    fn read_activity_list(&self, package: Option<&[u16]>, user: Option<i32>,
        call: unsafe extern "C" fn(*const Reference, *const u16, usize, bool,
            i32, bool, *mut c_void, ListReceiver) -> *mut c_void)
        -> Result<Vec<LauncherActivityInfo>, CallbackFailure> {
        let mut result = Vec::new();
        complete(unsafe { call(self.as_reference(), package.map_or(std::ptr::null(), <[u16]>::as_ptr),
            package.map_or(0, <[u16]>::len), package.is_some(), user.unwrap_or(0), user.is_some(),
            (&mut result as *mut Vec<LauncherActivityInfo>).cast(), receive_list) })?;
        Ok(result)
    }
    /// Original resolveActivity on the SAME Intent object, including its null
    /// component and checked/unchecked failures. There is no APP URI parser.
    pub fn resolve_activity(&self, intent: Option<&native_intent_sdk::Intent>, user: Option<i32>)
        -> Result<Option<LauncherActivityInfo>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut found = false;
        complete(unsafe { native_context_sdk_launcher_apps_resolve_activity(self.as_reference(),
            intent.map_or(std::ptr::null(), |value| value.as_reference()), user.unwrap_or(0),
            user.is_some(), output.as_mut_ptr(), &mut found) })?;
        Ok(if found { Some(LauncherActivityInfo(unsafe { SharedReference::from_owned(output.assume_init()) })) } else { None })
    }
    /// Original package-enabled service read and profile warning semantics.
    pub fn is_package_enabled(&self, package: Option<&[u16]>, user: Option<i32>)
        -> Result<bool, CallbackFailure> {
        let mut result = false;
        complete(unsafe { native_context_sdk_launcher_apps_package_enabled(self.as_reference(),
            package.map_or(std::ptr::null(), <[u16]>::as_ptr), package.map_or(0, <[u16]>::len),
            package.is_some(), user.unwrap_or(0), user.is_some(), &mut result) })?;
        Ok(result)
    }
    /// Original component-enabled query on the same ComponentName instance.
    pub fn is_activity_enabled(&self, component: Option<&native_component_name_sdk::ComponentName>,
        user: Option<i32>) -> Result<bool, CallbackFailure> {
        let mut result = false;
        complete(unsafe { native_context_sdk_launcher_apps_activity_enabled(self.as_reference(),
            component.map_or(std::ptr::null(), |value| value.as_reference()), user.unwrap_or(0),
            user.is_some(), &mut result) })?;
        Ok(result)
    }
    /// Original requireNonNull then checked NameNotFound, not nullable success.
    pub fn application_info(&self, package: Option<&[u16]>, flags: i32, user: Option<i32>)
        -> Result<ApplicationInfo, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_context_sdk_launcher_apps_application_info(self.as_reference(),
            package.map_or(std::ptr::null(), <[u16]>::as_ptr), package.map_or(0, <[u16]>::len),
            package.is_some(), flags, user.unwrap_or(0), user.is_some(), output.as_mut_ptr()) })?;
        Ok(ApplicationInfo(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
}
impl SessionInfo {
    /// # Safety
    /// Same original canonical SessionInfo obtained from its API/map issuer.
    pub unsafe fn from_borrowed_reference(value:&Reference)->Self{Self(SharedReference::from_owned(value.clone()))}
    /// Same original session value for API identity and retention.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original session ID getter.
    pub fn session_id(&self) -> i32 { unsafe { native_installer_session_info_sdk_id(self.0.as_reference()) } }
    /// Original UserHandle identifier getter.
    pub fn user(&self) -> i32 { unsafe { native_installer_session_info_sdk_user(self.0.as_reference()) } }
    /// Original progress float stored in this same SessionInfo.
    pub fn progress(&self) -> f32 { unsafe { native_installer_session_info_sdk_progress(self.0.as_reference()) } }
    /// Original nullable installer package name.
    pub fn installer_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        read_text(self.as_reference(), native_installer_session_info_sdk_installer_package)
    }
    /// Original nullable application package name.
    pub fn app_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        read_text(self.as_reference(), native_installer_session_info_sdk_app_package)
    }
}
impl PackageManager {
    /// Original nullable CharSequence's selected UTF-16 value through the same
    /// cached APM/UserManager. No APP user-type or profile policy cache exists.
    pub fn user_badged_label(&self, label: Option<&[u16]>, user: Option<i32>)
        -> Result<Option<Vec<u16>>, CallbackFailure> {
        let mut result = None;
        complete(unsafe { native_context_sdk_pm_user_badged_label(self.as_reference(),
            label.map_or(std::ptr::null(), <[u16]>::as_ptr), label.map_or(0, <[u16]>::len),
            label.is_some(), user.unwrap_or(0), user.is_some(),
            (&mut result as *mut Option<Vec<u16>>).cast(), receive_text) })?;
        Ok(result)
    }
    /// Same original Drawable result. A profile requiring real policy badging
    /// is never silently treated as an unbadged full user.
    pub fn user_badged_icon(&self, icon: Option<&native_drawable_client::Drawable>,
        user: Option<i32>) -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut found = false;
        complete(unsafe { native_context_sdk_pm_user_badged_icon(self.as_reference(),
            icon.map_or(std::ptr::null(), |icon| icon.as_reference()), user.unwrap_or(0),
            user.is_some(), output.as_mut_ptr(), &mut found) })?;
        Ok(if found { Some(unsafe { native_drawable_client::Drawable::from_value(output.assume_init()) }) }
            else { None })
    }
}
impl LauncherActivityInfo {
    /// Same original API object identity for caches that retain a result.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Same original ComponentName allocation, not a String-based reconstitution.
    pub fn component_name(&self) -> native_component_name_sdk::ComponentName {
        let mut result = MaybeUninit::uninit();
        unsafe { native_launcher_activity_info_sdk_component(self.as_reference(), result.as_mut_ptr());
            native_component_name_sdk::ComponentName::from_owned_reference(result.assume_init()) }
    }
    /// Original UserHandle identifier.
    pub fn user(&self) -> i32 { self.user_result().1 }
    /// Same received Internal.mUser allocation on every repeated getUser call.
    pub fn user_object(&self) -> native_user_handle_sdk::UserHandle { self.user_result().0 }
    fn user_result(&self) -> (native_user_handle_sdk::UserHandle,i32) {
        let mut object=MaybeUninit::uninit();let mut identifier=0;
        unsafe{
            native_launcher_activity_info_sdk_user(self.as_reference(),object.as_mut_ptr(),&mut identifier);
            (native_user_handle_sdk::UserHandle::from_owned_reference(object.assume_init()),identifier)
        }
    }
    /// Original progress of this result's IncrementalStatesInfo.
    pub fn loading_progress(&self) -> f32 { unsafe { native_launcher_activity_info_sdk_progress(self.0.as_reference()) } }
    /// Same ActivityInfo object, including aliases from repeated getters.
    pub fn activity_info(&self) -> ActivityInfo {
        let mut result = MaybeUninit::uninit();
        unsafe { native_launcher_activity_info_sdk_activity_info(self.as_reference(), result.as_mut_ptr());
            ActivityInfo(SharedReference::from_owned(result.assume_init())) }
    }
    /// Same nested object as activity_info().application_info().
    pub fn application_info(&self) -> ApplicationInfo {
        let mut result = MaybeUninit::uninit();
        unsafe { native_launcher_activity_info_sdk_application_info(self.as_reference(), result.as_mut_ptr());
            ApplicationInfo(SharedReference::from_owned(result.assume_init())) }
    }
    /// Original nullable class-name String, kept as lossless UTF-16.
    pub fn name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        read_text(self.as_reference(), native_launcher_activity_info_sdk_name)
    }
    /// Original ActivityInfo.loadLabel on the constructor's same PackageManager.
    /// Current Resources SDK plain CharSequence transport is not a span claim.
    pub fn label(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        read_text(self.as_reference(), native_launcher_activity_info_sdk_label)
    }
    /// Original getIcon density path and loadIcon fallback, using the same
    /// received Info/resource fields rather than querying a package again.
    pub fn icon(&self, density: i32)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        let mut result = MaybeUninit::uninit();
        let mut found = false;
        complete(unsafe { native_launcher_activity_info_sdk_icon(self.as_reference(), density,
            result.as_mut_ptr(), &mut found) })?;
        Ok(if found { Some(unsafe { native_drawable_client::Drawable::from_value(result.assume_init()) }) }
            else { None })
    }
}
impl ApplicationInfo {
    /// Adopts the canonical owned ApplicationInfo reference returned by Frame.
    /// # Safety
    /// value is one live, unconsumed original ApplicationInfo API reference.
    pub unsafe fn from_owned_reference(value:Reference)->Self{Self(SharedReference::from_owned(value))}
    /// Same original API allocation for identity/argument retention.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original SystemApi, on this same generated value rather than a PM query.
    pub fn is_instant_app(&self) -> bool {
        unsafe { native_application_info_sdk_is_instant(self.0.as_reference()) }
    }
    /// Original public uid field.
    pub fn uid(&self) -> i32 { unsafe { native_application_info_sdk_uid(self.0.as_reference()) } }
    /// Original public flags field, including suspended/system flags.
    pub fn flags(&self) -> i32 { unsafe { native_application_info_sdk_flags(self.0.as_reference()) } }
    /// Original public enabled field.
    pub fn enabled(&self) -> bool { unsafe { native_application_info_sdk_enabled(self.0.as_reference()) } }
    /// Original public targetSdkVersion field.
    pub fn target_sdk_version(&self) -> i32 { unsafe { native_application_info_sdk_target_sdk(self.0.as_reference()) } }
    /// Original nullable inherited packageName field.
    pub fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        read_text(self.as_reference(), native_application_info_sdk_package_name)
    }
}
extern "C" {
    fn native_installer_session_info_sdk_progress(value: *const Reference) -> f32;
    fn native_context_sdk_pm_package_installer(manager: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_application_info_sdk_enabled(value: *const Reference) -> bool;
    fn native_application_info_sdk_is_instant(value: *const Reference) -> bool;
}
impl ActivityInfo {
    /// Original ComponentInfo.getIconResource, including the application fallback.
    pub fn icon_resource(&self) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_activity_info_sdk_icon_resource(self.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }

    /// Original ActivityInfo.loadLabel on the same PackageManager and received info.
    pub fn load_label(&self, manager: &PackageManager) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let mut text = None;
        complete(unsafe { native_activity_info_sdk_load_label(manager.0.as_ptr(), self.as_reference(),
            (&mut text as *mut Option<Vec<u16>>).cast(), receive_text) })?;
        Ok(text)
    }

    /// Original ComponentInfo.loadIcon, including the actual PM resource/default fallback.
    pub fn load_icon(&self, manager: &PackageManager)
        -> Result<Option<native_drawable_client::Drawable>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_activity_info_sdk_load_icon(manager.0.as_ptr(), self.as_reference(),
            output.as_mut_ptr(), &mut present) })?;
        Ok(present.then(|| unsafe { native_drawable_client::Drawable::from_value(output.assume_init()) }))
    }

    /// Same original API allocation.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Same original nested public ApplicationInfo field.
    pub fn application_info(&self) -> ApplicationInfo {
        let mut result = MaybeUninit::uninit();
        unsafe { native_activity_info_sdk_application_info(self.as_reference(), result.as_mut_ptr());
            ApplicationInfo(SharedReference::from_owned(result.assume_init())) }
    }
    /// Original nullable packageName field.
    pub fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        read_text(self.as_reference(), native_activity_info_sdk_package_name)
    }
    /// Original nullable class-name field.
    pub fn name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        read_text(self.as_reference(), native_activity_info_sdk_name)
    }
}

impl PackageManager {
    /// The original per-user IPackageManager.getActivityInfo(GET_META_DATA) used by Recents.
    pub fn task_activity_info(&self, component: Option<&native_component_name_sdk::ComponentName>,
        user: i32) -> Result<Option<ActivityInfo>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_context_sdk_package_manager_task_activity_info(self.0.as_ptr(),
            component.map_or(std::ptr::null(), |value| value.as_reference()), user,
            output.as_mut_ptr(), &mut present) })?;
        Ok(present.then(|| ActivityInfo(unsafe { SharedReference::from_owned(output.assume_init()) })))
    }
}

extern "C" {
    fn native_activity_info_sdk_icon_resource(info: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_activity_info_sdk_load_icon(manager: *const c_void, info: *const Reference,
        output: *mut native_drawable_client::class_abi::DrawableValue, present: *mut bool) -> *mut c_void;
    fn native_activity_info_sdk_load_label(manager: *const c_void, info: *const Reference,
        context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_context_sdk_package_manager_task_activity_info(manager: *const c_void,
        component: *const Reference, user: i32, output: *mut Reference, present: *mut bool) -> *mut c_void;
}
fn complete(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
fn read_text(value: &Reference, call: unsafe extern "C" fn(*const Reference, *mut c_void,
    TextReceiver) -> *mut c_void) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let mut output = None;
    complete(unsafe { call(value, (&mut output as *mut Option<Vec<u16>>).cast(), receive_text) })?;
    Ok(output)
}
// API: M:android.content.pm.LauncherApps#getActivityList(String,android.os.UserHandle)
unsafe extern "C" fn receive_list(context: *mut c_void, entries: *const Reference, length: usize)
    -> *mut c_void {
    let result = &mut *context.cast::<Vec<LauncherActivityInfo>>();
    if result.try_reserve(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
    if length != 0 {
        for entry in std::slice::from_raw_parts(entries, length) {
            result.push(LauncherActivityInfo(unsafe { SharedReference::from_owned(entry.clone()) }));
        }
    }
    std::ptr::null_mut()
}
// API: M:android.content.pm.LauncherApps#getAllPackageInstallerSessions()
unsafe extern "C" fn receive_sessions(context: *mut c_void, entries: *const Reference, length: usize)
    -> *mut c_void {
    let result = &mut *context.cast::<Vec<SessionInfo>>();
    if result.try_reserve(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
    if length != 0 {
        for entry in std::slice::from_raw_parts(entries, length) { result.push(SessionInfo(unsafe { SharedReference::from_owned(entry.clone()) })); }
    }
    std::ptr::null_mut()
}
// API: F:android.content.pm.PackageItemInfo#packageName
unsafe extern "C" fn receive_text(context: *mut c_void, value: *const u16, length: usize,
    present: bool) -> *mut c_void {
    if present {
        let mut output = Vec::new();
        if output.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
        if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(value, length)); }
        *context.cast::<Option<Vec<u16>>>() = Some(output);
    }
    std::ptr::null_mut()
}
extern "C" {
    fn native_context_sdk_launcher_apps_all_sessions(manager: *const Reference,
        context: *mut c_void, receive: ListReceiver) -> *mut c_void;
    fn native_installer_session_info_sdk_id(value: *const Reference) -> i32;
    fn native_installer_session_info_sdk_user(value: *const Reference) -> i32;
    fn native_installer_session_info_sdk_installer_package(value: *const Reference,
        context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_installer_session_info_sdk_app_package(value: *const Reference,
        context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_context_sdk_pm_user_badged_label(manager: *const Reference, label: *const u16,
        length: usize, present: bool, user: i32, user_present: bool,
        context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_context_sdk_pm_user_badged_icon(manager: *const Reference, icon: *const Reference,
        user: i32, user_present: bool, output: *mut native_drawable_client::class_abi::DrawableValue, found: *mut bool) -> *mut c_void;
    fn native_context_sdk_launcher_apps_activity_list(manager: *const Reference, package: *const u16,
        package_length: usize, present: bool, user: i32, user_present: bool,
        context: *mut c_void, receive: ListReceiver) -> *mut c_void;
    fn native_context_sdk_launcher_apps_shortcut_config_activity_list(manager: *const Reference,
        package: *const u16, length: usize, present: bool, user: i32, user_present: bool,
        context: *mut c_void, receive: ListReceiver) -> *mut c_void;
    fn native_context_sdk_launcher_apps_resolve_activity(manager: *const Reference, intent: *const Reference,
        user: i32, user_present: bool, output: *mut Reference, found: *mut bool) -> *mut c_void;
    fn native_context_sdk_launcher_apps_package_enabled(manager: *const Reference, package: *const u16,
        length: usize, present: bool, user: i32, user_present: bool, output: *mut bool) -> *mut c_void;
    fn native_context_sdk_launcher_apps_activity_enabled(manager: *const Reference, component: *const Reference,
        user: i32, user_present: bool, output: *mut bool) -> *mut c_void;
    fn native_context_sdk_launcher_apps_application_info(manager: *const Reference, package: *const u16,
        length: usize, present: bool, flags: i32, user: i32, user_present: bool, output: *mut Reference) -> *mut c_void;
    fn native_launcher_activity_info_sdk_component(value: *const Reference, output: *mut Reference);
    fn native_launcher_activity_info_sdk_user(value: *const Reference,output:*mut Reference,identifier:*mut i32);
    fn native_launcher_activity_info_sdk_progress(value: *const Reference) -> f32;
    fn native_launcher_activity_info_sdk_activity_info(value: *const Reference, output: *mut Reference);
    fn native_launcher_activity_info_sdk_application_info(value: *const Reference, output: *mut Reference);
    fn native_launcher_activity_info_sdk_name(value: *const Reference, context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_launcher_activity_info_sdk_label(value: *const Reference, context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_launcher_activity_info_sdk_icon(value: *const Reference, density: i32, output: *mut native_drawable_client::class_abi::DrawableValue,
        found: *mut bool) -> *mut c_void;
    fn native_application_info_sdk_uid(value: *const Reference) -> i32;
    fn native_application_info_sdk_flags(value: *const Reference) -> i32;
    fn native_application_info_sdk_target_sdk(value: *const Reference) -> i32;
    fn native_application_info_sdk_package_name(value: *const Reference, context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_activity_info_sdk_application_info(value: *const Reference, output: *mut Reference);
    fn native_activity_info_sdk_package_name(value: *const Reference, context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_activity_info_sdk_name(value: *const Reference, context: *mut c_void, receive: TextReceiver) -> *mut c_void;
}
