// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless TaskOrganizer and the original TaskAppearedInfo / TaskInfo API loans.
//! All objects remain in the allocating Framework image; no Binder/task engine is
//! linked into the APP. Constructor callbacks perform the supplied original Executor.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_task_organizer_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_point_sdk;

use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::SurfaceControl;
use std::ffi::c_void;

/// Same-version original TaskOrganizer subclass overrides and Executor binding.
#[repr(C)]
#[derive(Clone)]
pub struct Callbacks {
    /// Inward subclass object, not a permanent strong enclosing Application edge.
    pub object: SharedReference,
    /// Outward invocation/registration lease of that same whole component graph.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// mExecutor.execute, capturing the same nullable callback arguments.
    pub appeared: unsafe extern "C" fn(*const c_void, *const TaskInfoLoan, *const Reference) -> *mut c_void,
    /// mExecutor.execute for the original vanished override.
    pub vanished: unsafe extern "C" fn(*const c_void, *const TaskInfoLoan) -> *mut c_void,
    /// mExecutor.execute for the original info-changed override.
    pub info_changed: unsafe extern "C" fn(*const c_void, *const TaskInfoLoan) -> *mut c_void,
    /// mExecutor.execute for the original root-back override.
    pub root_back_pressed: unsafe extern "C" fn(*const c_void, *const TaskInfoLoan) -> *mut c_void,
    /// mExecutor.execute for the original addStartingWindow override; the nullable
    /// StartingWindowInfo is borrowed and must be cloned to escape.
    pub add_starting_window: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
    /// mExecutor.execute for the original removeStartingWindow override.
    pub remove_starting_window: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
}

/// Original public scalar fields of a received StartingWindowInfo.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct StartingWindowInfoFields {
    /// Original startingWindowTypeParameter.
    pub starting_window_type_parameter: i32,
    /// Original splashScreenThemeResId.
    pub splash_screen_theme_res_id: i32,
    /// Original isKeyguardOccluded.
    pub is_keyguard_occluded: bool,
    /// Original requestedVisibleTypes.
    pub requested_visible_types: i32,
    /// Original nullable taskSnapshot presence.
    pub task_snapshot_present: bool,
}

/// Original ActivityInfo reads used by Shell's splash screen.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ActivityInfoFields {
    /// Original getThemeResource().
    pub theme_resource: i32,
    /// Original getIconResource().
    pub icon_resource: i32,
}

/// Same received Framework StartingWindowInfo, never an APP copy.
#[derive(Clone)]
pub struct StartingWindowInfo(SharedReference);
impl StartingWindowInfo {
    /// Retains the borrowed callback argument.
    /// # Safety
    /// value is the live Reference passed to `Callbacks::add_starting_window`.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self { Self(SharedReference::from_owned(value.clone())) }
    /// Original scalar fields.
    pub fn fields(&self) -> Result<StartingWindowInfoFields, CallbackFailure> {
        extern "C" { fn native_starting_window_info_sdk_fields(value: *const Reference,
            output: *mut StartingWindowInfoFields) -> *mut c_void; }
        let mut output = StartingWindowInfoFields::default();
        complete(unsafe { native_starting_window_info_sdk_fields(self.0.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original allowHandleSolidColorSplashScreen().
    pub fn allow_handle_solid_color_splash_screen(&self) -> Result<bool, CallbackFailure> {
        Ok(self.fields()?.starting_window_type_parameter & 0x80 != 0)
    }
    /// Original taskInfo field.
    pub fn task_info(&self) -> Result<Option<TaskInfo>, CallbackFailure> {
        extern "C" { fn native_starting_window_info_sdk_task_info(value: *const Reference,
            output: *mut TaskInfoLoan, present: *mut bool) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_starting_window_info_sdk_task_info(self.0.as_reference(), output.as_mut_ptr(), &mut present) })?;
        Ok(present.then(|| TaskInfo(unsafe { output.assume_init() })))
    }
    /// Original targetActivityInfo field.
    pub fn target_activity_info(&self) -> Result<Option<ActivityInfo>, CallbackFailure> {
        extern "C" { fn native_starting_window_info_sdk_target_activity_info(value: *const Reference,
            output: *mut Reference, present: *mut bool) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_starting_window_info_sdk_target_activity_info(self.0.as_reference(),
            output.as_mut_ptr(), &mut present) })?;
        Ok(present.then(|| ActivityInfo(unsafe { output.assume_init() })))
    }
    /// Original appToken field.
    pub fn app_token(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        extern "C" { fn native_starting_window_info_sdk_app_token(value: *const Reference,
            output: *mut *mut c_void) -> *mut c_void; }
        let mut output = std::ptr::null_mut();
        complete(unsafe { native_starting_window_info_sdk_app_token(self.0.as_reference(), &mut output) })?;
        Ok(unsafe { binder::unstable_api::new_spibinder(output.cast()) })
    }
}

/// Same received Framework StartingWindowRemovalInfo.
#[derive(Clone)]
pub struct StartingWindowRemovalInfo(SharedReference);
/// Original public fields of a StartingWindowRemovalInfo, in one snapshot.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RemovalFields {
    /// Original taskId.
    pub task_id: i32,
    /// Original playRevealAnimation.
    pub play_reveal_animation: bool,
    /// Original deferRemoveForImeMode.
    pub defer_remove_for_ime_mode: i32,
    /// Original roundedCornerRadius.
    pub rounded_corner_radius: f32,
    /// Original windowlessSurface.
    pub windowless_surface: bool,
    /// Original removeImmediately.
    pub remove_immediately: bool,
}
impl StartingWindowRemovalInfo {
    /// Retains the borrowed callback argument or a Frame-issued temporary.
    /// # Safety
    /// value is a live Frame-issued StartingWindowRemovalInfo Reference.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self { Self(SharedReference::from_owned(value.clone())) }
    /// Same Frame allocation.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original public fields.
    pub fn fields(&self) -> Result<RemovalFields, CallbackFailure> {
        extern "C" { fn native_starting_window_removal_info_sdk_fields(value: *const Reference,
            output: *mut RemovalFields) -> bool; }
        let mut output = RemovalFields::default();
        if unsafe { native_starting_window_removal_info_sdk_fields(self.0.as_reference(), &mut output) } { Ok(output) }
        else { Err(native_throwable_sdk::class_cast_message(None)) }
    }
    /// Original taskId assignment on the record manager's reused temporary.
    pub fn set_task_id(&self, task_id: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_starting_window_removal_info_sdk_set_task_id(value: *const Reference,
            task_id: i32) -> bool; }
        if unsafe { native_starting_window_removal_info_sdk_set_task_id(self.0.as_reference(), task_id) } { Ok(()) }
        else { Err(native_throwable_sdk::class_cast_message(None)) }
    }
}

/// Same Framework ActivityInfo member of a received TaskInfo/StartingWindowInfo.
#[derive(Clone)]
pub struct ActivityInfo(Reference);
impl ActivityInfo {
    /// Original packageName, getThemeResource() and getIconResource().
    pub fn fields(&self) -> Result<(Vec<u16>, ActivityInfoFields), CallbackFailure> {
        // API: F:android.content.pm.PackageItemInfo#packageName, M:android.content.pm.ActivityInfo#getThemeResource(), M:android.content.pm.ComponentInfo#getIconResource()
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) {
            *context.cast::<Vec<u16>>() = if length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(text, length).to_vec() };
        }
        extern "C" { fn native_task_activity_info_sdk_fields(value: *const Reference,
            package: unsafe extern "C" fn(*mut c_void, *const u16, usize), context: *mut c_void,
            output: *mut ActivityInfoFields) -> *mut c_void; }
        let mut package = Vec::new();
        let mut output = ActivityInfoFields::default();
        complete(unsafe { native_task_activity_info_sdk_fields(&self.0, receive,
            (&mut package as *mut Vec<u16>).cast(), &mut output) })?;
        Ok((package, output))
    }
    /// Original applicationInfo member, as the same Framework ApplicationInfo API object.
    pub fn application_info(&self) -> Result<Reference, CallbackFailure> {
        extern "C" { fn native_task_activity_info_sdk_application_info(value: *const Reference,
            output: *mut Reference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_task_activity_info_sdk_application_info(&self.0, output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
}
// The original constructor's immutable operations are protected by object/source.
unsafe impl Send for Callbacks {}
unsafe impl Sync for Callbacks {}

/// Same original TaskInfo object and reached field/API operations, not a DTO.
#[repr(C)]
#[derive(Clone)]
pub struct TaskInfoLoan {
    /// Same allocating Framework snapshot retained across accepted callbacks.
    pub object: SharedReference,
    /// Original taskId field read.
    pub task_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original displayId field read.
    pub display_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original parentTaskId field read.
    pub parent_task_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original getWindowingMode, reading this same Configuration.
    pub windowing_mode: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original topActivityType field read.
    pub top_activity_type: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original isVisible field read.
    pub is_visible: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original requested visibility, before the committed Surface change.
    pub is_visible_requested: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original multi-window capability of the task.
    pub supports_multi_window: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original isFocused field read.
    pub is_focused: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original isRunning field at a reached dump call.
    pub is_running: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original hasCompatUI on the actual represented snapshot.
    pub has_compat_ui: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original equalsForCompatUi, preserving its gated field-read order.
    pub equals_compat_ui: unsafe extern "C" fn(*const c_void, *const Reference, *mut bool) -> *mut c_void,
    /// Original nullable immutable LocusId contents at this field read.
    pub locus: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void),
    /// Same launchCookies list's current size, not a copied cookie count.
    pub cookie_count: unsafe extern "C" fn(*const c_void) -> usize,
    /// Same launchCookies list's reached element and actual Binder identity.
    pub cookie: unsafe extern "C" fn(*const c_void, usize, *mut CookieLoan) -> *mut c_void,
    /// Original baseIntent.toString at a reached logging call.
    pub base_intent_string: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void),
    /// Original nullable baseActivity.getPackageName at a reached dump call.
    pub base_package: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void),
    /// Original same Configuration final bounds member's Rect.toString.
    pub bounds_string: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void),
    /// Same original mutable positionInParent Point field, retained rather than copied.
    pub position_in_parent: unsafe extern "C" fn(*const c_void, *mut crate::native_graphics_point_sdk::PointLoan),
    /// Original realActivity null test; no ComponentName fields are projected/copied.
    pub real_activity_present: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original TaskInfo.getActivityType from this same Configuration, not topActivityType.
    pub activity_type: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original this Configuration's getDisplayWindowingMode at the reached predicate.
    pub display_windowing_mode: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original same snapshot's topActivityInSizeCompat field, including removal paths.
    pub top_activity_in_size_compat: unsafe extern "C" fn(*const c_void) -> bool,
    /// Same original TaskInfo.token wrapper, retained without an early Binder lookup.
    pub token: unsafe extern "C" fn(*const c_void, *mut Reference),
    /// Same final TaskInfo Configuration object, not a field copy.
    pub configuration: unsafe extern "C" fn(*const c_void, *mut native_configuration_client::Configuration),
    /// Original TaskInfo.userId.
    pub user_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original TaskInfo.lastActiveTime for the Task.TaskKey cache key.
    pub last_active_time: unsafe extern "C" fn(*const c_void) -> i64,
    /// Original TaskDescription.getBackgroundColor on TaskInfo.taskDescription.
    pub background_color: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original TaskDescription.getPrimaryColor on TaskInfo.taskDescription.
    pub primary_color: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original nullable TaskDescription.getLabel on TaskInfo.taskDescription.
    pub description_label: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void),
    /// Original nullable TaskDescription.getIconFilename on the same task.
    pub description_icon_filename: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void),
    /// Original nullable TaskDescription.getInMemoryIcon on the same task.
    pub description_memory_icon: unsafe extern "C" fn(*const c_void, *mut Reference, *mut bool) -> *mut c_void,
    /// Nullable original component retained from the TaskInfo's base Intent.
    pub base_component: unsafe extern "C" fn(*const c_void, *mut Reference) -> bool,
    /// Original base Intent's component package or explicit package.
    pub base_intent_package: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void),
    /// This same original snapshot's once-issued ObjectToken.as_raw(). The
    /// retained object above covers all identity uses, not the loan's address.
    pub object_token: u64,
}
/// Synchronous nullable UTF-16 result, preserving null independently of empty.
pub type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool);
/// Read taskId on the same original TaskInfo received in Message.obj.
pub fn task_id_from_reference(value:&Reference)->Result<i32,CallbackFailure>{
    extern "C"{fn native_task_info_sdk_task_id(value:*const Reference,out:*mut i32)->*mut c_void;}
    let mut out=0;let failure=unsafe{native_task_info_sdk_task_id(value,&mut out)};
    if failure.is_null(){Ok(out)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
/// The actual Binder cookie, opaque to APP code; equals uses its original identity.
#[repr(C)]
#[derive(Clone)]
pub struct CookieLoan {
    /// Same retained Binder identity, not a synthesized numeric token.
    pub object: SharedReference,
    /// Binder equals for the original launch-cookie ArrayMap lookup.
    pub equals: unsafe extern "C" fn(*const c_void, *const Reference, *mut bool) -> *mut c_void,
    /// Original signed Binder Reference.hashCode used by ArrayMap order.
    pub hash_code: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original virtual Binder Reference.toString for a reached dump call.
    pub object_string: unsafe extern "C" fn(*const c_void, TextReceiver, *mut c_void) -> *mut c_void,
}
/// Same immutable LocusId value read from a retained TaskInfo.
pub type Locus = Vec<u16>;
/// Same Framework TaskInfo, with no APP access to private Rust layout.
#[derive(Clone)]
pub struct TaskInfo(TaskInfoLoan);

extern "C" {
    fn native_running_task_info_sdk_read_typed(parcel: *const c_void, output: *mut TaskInfoLoan,
        present: *mut bool) -> *mut c_void;
    fn native_running_task_info_sdk_write(value: *const Reference, parcel: *mut c_void,
        flags: i32) -> *mut c_void;
}

impl TaskInfo {
    /// Adopts the same task from an allocating-owner readout.
    /// # Safety
    /// The complete loan is issued by the original Frame TaskInfo owner.
    pub unsafe fn from_owned_loan(loan: TaskInfoLoan) -> Self {
        Self(loan)
    }

    /// Read a nullable typed RunningTaskInfo using the Framework Parcel and CREATOR.
    pub fn read_typed_running_task(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        let mut loan = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_running_task_info_sdk_read_typed(parcel.as_native().cast(),
            loan.as_mut_ptr(), &mut present) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(present.then(|| Self(unsafe { loan.assume_init() })))
    }

    /// Write the RunningTaskInfo body after the caller's typed-object marker.
    pub fn write_running_task(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        let failure = unsafe { native_running_task_info_sdk_write(self.as_reference(),
            parcel.as_native_mut().cast(), flags) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
/// Original WindowContainerToken wrapper; Binder/container state stays in Frame.
/// Holding table: Reference / member / same allocating wrapper and owning hold / final SDK alias.
#[derive(Clone)]
pub struct WindowContainerToken(SharedReference);
impl WindowContainerToken {
    /// Adopts the SAME token emitted by this version's Frame field issuer.
    /// # Safety
    /// object transfers one actual WindowContainerToken lease and its original owning hold.
    pub unsafe fn from_owned_reference(object: Reference) -> Self { Self(SharedReference::from_owned(object)) }
    /// The same retained wrapper for another actual WindowContainerTransaction API.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Retains the same actual token field loan.
    /// # Safety
    /// Reference is issued by a real Native WindowContainerToken producer.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self {
        Self::from_owned_reference(value.clone())
    }
    /// Original Binder-backed equality, with nullable foreign evaluated first.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut out = false;
        complete(unsafe {
            native_window_container_token_sdk_equals(
                self.0.as_reference(),
                other.map_or(std::ptr::null(), |other| other.as_reference()),
                &mut out,
            )
        })?;
        Ok(out)
    }
    /// Actual wrapper formatter; the Native SDK does not synthesize its fields.
    pub fn to_string_units(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:android.window.WindowContainerToken#toString()
        unsafe extern "C" fn receive(
            context: *mut c_void,
            data: *const u16,
            length: usize,
        ) -> *mut c_void {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if length != 0 {
                output.extend_from_slice(std::slice::from_raw_parts(data, length));
            }
            std::ptr::null_mut()
        }
        let mut output = Vec::new();
        complete(unsafe {
            native_window_container_token_sdk_to_string(
                self.0.as_reference(),
                (&mut output as *mut Vec<u16>).cast(),
                receive,
            )
        })?;
        Ok(output)
    }
    /// Original mRealToken.asBinder().hashCode; evaluates the actual nullable
    /// receiver before a reached HashMap.remove even if that map's table is empty.
    pub fn hash_code(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_window_container_token_sdk_hash_code(value: *const Reference,
            output: *mut i32) -> *mut c_void; }
        let mut output = 0;
        let failure = unsafe { native_window_container_token_sdk_hash_code(self.as_reference(), &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
impl TaskInfo {
    /// Original dynamic TaskInfo.toString including actual token/cookie/info
    /// owner diagnostics and the original final camera-state AssertionError.
    pub fn java_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut failure = std::ptr::null_mut();
        let result = text(|receive, output| unsafe {
            failure = native_task_info_sdk_to_string(self.0.object.as_reference(), receive, output);
        });
        complete(failure)?;
        Ok(result.expect("original TaskInfo.toString returns nonnull String"))
    }
    /// Same original TaskInfo.token field at this read.
    pub fn token(&self) -> WindowContainerToken {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { (self.0.token)(self.0.object.as_ptr(), output.as_mut_ptr()); }
        unsafe { WindowContainerToken::from_owned_reference(output.assume_init()) }
    }
    /// Same final Configuration field at this read.
    pub fn configuration(&self) -> native_configuration_client::Configuration {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { (self.0.configuration)(self.0.object.as_ptr(), output.as_mut_ptr()); }
        unsafe { output.assume_init() }
    }
    /// Retain the original callback/constructor loan without reading any fields.
    /// # Safety
    /// The supplied loan and operations are live and from this same product version.
    pub unsafe fn from_borrowed_loan(value: &TaskInfoLoan) -> Self { Self(value.clone()) }
    /// Same original reference for another actual API consumer.
    pub fn as_reference(&self) -> &Reference { self.0.object.as_reference() }
    /// Original taskId.
    pub fn task_id(&self) -> i32 { unsafe { (self.0.task_id)(self.0.object.as_ptr()) } }
    /// Original displayId.
    pub fn display_id(&self) -> i32 { unsafe { (self.0.display_id)(self.0.object.as_ptr()) } }
    /// Original parentTaskId.
    pub fn parent_task_id(&self) -> i32 { unsafe { (self.0.parent_task_id)(self.0.object.as_ptr()) } }
    /// Original hasParentTask.
    pub fn has_parent_task(&self) -> bool { self.parent_task_id() != -1 }
    /// Original Configuration.windowConfiguration.getWindowingMode.
    pub fn windowing_mode(&self) -> i32 { unsafe { (self.0.windowing_mode)(self.0.object.as_ptr()) } }
    /// Original TaskInfo.getActivityType, distinct from topActivityType.
    pub fn activity_type(&self) -> i32 { unsafe { (self.0.activity_type)(self.0.object.as_ptr()) } }
    /// Original same Configuration.windowConfiguration.getDisplayWindowingMode.
    pub fn display_windowing_mode(&self) -> i32 { unsafe { (self.0.display_windowing_mode)(self.0.object.as_ptr()) } }
    /// Original topActivityType.
    pub fn top_activity_type(&self) -> i32 { unsafe { (self.0.top_activity_type)(self.0.object.as_ptr()) } }
    /// Original isVisible, distinct from requested visibility.
    pub fn is_visible(&self) -> bool { unsafe { (self.0.is_visible)(self.0.object.as_ptr()) } }
    /// Original isVisibleRequested.
    pub fn is_visible_requested(&self) -> bool {
        unsafe { (self.0.is_visible_requested)(self.0.object.as_ptr()) }
    }
    /// Original supportsMultiWindow.
    pub fn supports_multi_window(&self) -> bool {
        unsafe { (self.0.supports_multi_window)(self.0.object.as_ptr()) }
    }
    /// Read the same represented nonnull Point field, not a coordinates snapshot.
    pub fn position_in_parent(&self) -> crate::native_graphics_point_sdk::Point {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { (self.0.position_in_parent)(self.0.object.as_ptr(), output.as_mut_ptr()); }
        unsafe { crate::native_graphics_point_sdk::Point::from_owned_loan(output.assume_init()) }
    }
    /// Only the original realActivity != null read used by RecentTasksController.
    pub fn real_activity_present(&self) -> bool { unsafe { (self.0.real_activity_present)(self.0.object.as_ptr()) } }
    /// Original isFocused.
    pub fn is_focused(&self) -> bool { unsafe { (self.0.is_focused)(self.0.object.as_ptr()) } }
    /// Original isRunning, not task-list presence inferred by the client.
    pub fn is_running(&self) -> bool { unsafe { (self.0.is_running)(self.0.object.as_ptr()) } }
    /// Original hasCompatUI.
    pub fn has_compat_ui(&self) -> bool { unsafe { (self.0.has_compat_ui)(self.0.object.as_ptr()) } }
    /// Original size-compat field, not inferred from hasCompatUI's broader OR.
    pub fn top_activity_in_size_compat(&self) -> bool {
        unsafe { (self.0.top_activity_in_size_compat)(self.0.object.as_ptr()) }
    }
    /// Original equalsForCompatUi on these same snapshots.
    pub fn equals_for_compat_ui(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut output = false;
        complete(unsafe { (self.0.equals_compat_ui)(self.0.object.as_ptr(),
            other.map_or(std::ptr::null(), |other| other.as_reference() as *const Reference), &mut output) })?;
        Ok(output)
    }
    /// Original nullable LocusId value, including isolated UTF-16 code units.
    pub fn locus(&self) -> Option<Locus> { text(|receive, output| unsafe { (self.0.locus)(self.0.object.as_ptr(), receive, output) }) }
    /// Original launchCookies.size at this access.
    pub fn cookie_count(&self) -> usize { unsafe { (self.0.cookie_count)(self.0.object.as_ptr()) } }
    /// Original launchCookies.get, retaining this actual Binder identity.
    pub fn cookie(&self, index: usize) -> Result<Cookie, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.0.cookie)(self.0.object.as_ptr(), index, value.as_mut_ptr()) })?;
        Ok(Cookie(unsafe { value.assume_init() }))
    }
    /// Original Intent.toString for a reached ProtoLog argument.
    pub fn base_intent_string(&self) -> Vec<u16> {
        text(|receive, output| unsafe { (self.0.base_intent_string)(self.0.object.as_ptr(), receive, output) })
            .expect("original represented TaskInfo.baseIntent is non-null")
    }
    /// The actual owning user in this same task snapshot.
    pub fn user_id(&self) -> i32 {
        unsafe { (self.0.user_id)(self.0.object.as_ptr()) }
    }

    /// Last-active time from the same original TaskInfo object.
    pub fn last_active_time(&self) -> i64 {
        unsafe { (self.0.last_active_time)(self.0.object.as_ptr()) }
    }

    /// Original task description's background color, including its default zero.
    pub fn background_color(&self) -> i32 {
        unsafe { (self.0.background_color)(self.0.object.as_ptr()) }
    }

    /// Original task description's primary color, including its default zero.
    pub fn primary_color(&self) -> i32 {
        unsafe { (self.0.primary_color)(self.0.object.as_ptr()) }
    }

    /// Original nullable persisted icon filename in this task snapshot.
    pub fn description_icon_filename(&self) -> Option<Vec<u16>> {
        text(|receive, output| unsafe {
            (self.0.description_icon_filename)(self.0.object.as_ptr(), receive, output)
        })
    }

    /// Retain the same original in-memory Bitmap, if present on this snapshot.
    pub fn description_memory_icon(&self) -> Result<Option<native_bitmap_client::Bitmap>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        unsafe {
            complete((self.0.description_memory_icon)(self.0.object.as_ptr(), output.as_mut_ptr(), &mut present))?;
            Ok(present.then(|| native_bitmap_client::Bitmap::from_owned_reference(output.assume_init())))
        }
    }

    /// Retains the original nullable ComponentName of the task's base Intent.
    pub fn base_component(&self) -> Option<native_component_name_sdk::ComponentName> {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            (self.0.base_component)(self.0.object.as_ptr(), output.as_mut_ptr()).then(|| {
                native_component_name_sdk::ComponentName::from_owned_reference(output.assume_init())
            })
        }
    }

    /// Original nullable topActivityInfo field of this same TaskInfo.
    pub fn top_activity_info(&self) -> Result<Option<ActivityInfo>, CallbackFailure> {
        extern "C" { fn native_task_info_sdk_top_activity_info(value: *const Reference,
            output: *mut Reference, present: *mut bool) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_task_info_sdk_top_activity_info(self.0.object.as_reference(), output.as_mut_ptr(),
            &mut present) })?;
        Ok(present.then(|| ActivityInfo(unsafe { output.assume_init() })))
    }

    /// Original nullable task description label.
    pub fn description_label(&self) -> Option<Vec<u16>> {
        text(|receive, output| unsafe {
            (self.0.description_label)(self.0.object.as_ptr(), receive, output)
        })
    }

    /// Original baseActivity nullable package name, not another Package query.
    pub fn base_package(&self) -> Option<Vec<u16>> {
        text(|receive, output| unsafe { (self.0.base_package)(self.0.object.as_ptr(), receive, output) })
    }
    /// Original base Intent component's package, falling back to its explicit package.
    pub fn base_intent_package(&self) -> Option<Vec<u16>> {
        text(|receive, output| unsafe { (self.0.base_intent_package)(self.0.object.as_ptr(), receive, output) })
    }
    /// Original getConfiguration().windowConfiguration.getBounds().toString.
    pub fn bounds_string(&self) -> Vec<u16> {
        text(|receive, output| unsafe { (self.0.bounds_string)(self.0.object.as_ptr(), receive, output) })
            .expect("original final bounds object is non-null")
    }
}
/// Same actual launch cookie for the original Shell ArrayMap.
#[derive(Clone)]
pub struct Cookie(CookieLoan);
impl Cookie {
    /// Original new Binder() launch cookie; this SDK owns only its API loan.
    pub fn new_plain() -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_task_organizer_sdk_launch_cookie_new(output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original stable signed Binder hash, not this loan allocation address.
    pub fn hash_code(&self) -> i32 { unsafe { (self.0.hash_code)(self.0.object.as_ptr()) } }
    /// Actual reached virtual Reference.toString on this retained Binder cookie.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut failure = std::ptr::null_mut();
        let output = text(|receive, output| { failure = unsafe { (self.0.object_string)(self.0.object.as_ptr(), receive, output) }; });
        complete(failure)?; Ok(output.expect("non-null Binder.toString result"))
    }
    /// Original Binder identity equality, not API-loan allocation identity.
    pub fn same_object(&self, other: &Self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        complete(unsafe { (self.0.equals)(self.0.object.as_ptr(), other.0.object.as_reference(), &mut output) })?;
        Ok(output)
    }
}
/// Original TaskAppearedInfo allocation and getter operations.
#[repr(C)]
#[derive(Clone)]
pub struct AppearedLoan {
    /// Same Framework allocation.
    pub object: SharedReference,
    /// Original getTaskInfo, retaining the same nullable object.
    pub info: unsafe extern "C" fn(*const c_void, *mut TaskInfoLoan, *mut bool),
    /// Original getLeash, retaining the same nullable wrapper.
    pub leash: unsafe extern "C" fn(*const c_void, *mut Reference, *mut bool),
}
/// Same original TaskAppearedInfo, including null fields until original dereference.
#[derive(Clone)]
pub struct TaskAppearedInfo(AppearedLoan);
impl TaskAppearedInfo {
    /// Original constructor; no copy of its TaskInfo or leash.
    pub fn new(info: Option<&TaskInfo>, leash: Option<&SurfaceControl>) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_task_organizer_sdk_appeared_new(
            info.map_or(std::ptr::null(), |value| value.as_reference()),
            leash.map_or(std::ptr::null(), |value| value.as_reference()), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original getTaskInfo, not a consumer-local snapshot.
    pub fn info(&self) -> Option<TaskInfo> {
        let mut value = std::mem::MaybeUninit::uninit(); let mut present = false;
        unsafe { (self.0.info)(self.0.object.as_ptr(), value.as_mut_ptr(), &mut present) };
        if present { Some(TaskInfo(unsafe { value.assume_init() })) } else { None }
    }
    /// Original getLeash, not another SurfaceControl copy constructor.
    pub fn leash(&self) -> Option<SurfaceControl> {
        let mut value = std::mem::MaybeUninit::uninit(); let mut present = false;
        unsafe { (self.0.leash)(self.0.object.as_ptr(), value.as_mut_ptr(), &mut present) };
        if present { Some(unsafe { SurfaceControl::from_owned_reference(value.assume_init()) }) } else { None }
    }
}
/// Original registerOrganizer result list and reached reads.
#[repr(C)]
#[derive(Clone)]
pub struct ListLoan {
    /// Same returned ArrayList allocation, distinct from organizer task state.
    pub object: Reference,
    /// Its current size.
    pub length: unsafe extern "C" fn(*const c_void) -> usize,
    /// Its reached element, retaining the same TaskAppearedInfo.
    pub element: unsafe extern "C" fn(*const c_void, usize, *mut AppearedLoan) -> *mut c_void,
}
/// Actual list returned by registerOrganizer; no fake default empty constructor.
#[derive(Clone)]
pub struct TaskList(ListLoan);
impl TaskList {
    /// Original list size.
    pub fn len(&self) -> usize { unsafe { (self.0.length)(self.0.object.as_ptr()) } }
    /// Original empty test.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    /// Original list get at this iteration's access point.
    pub fn get(&self, index: usize) -> Result<TaskAppearedInfo, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.0.element)(self.0.object.as_ptr(), index, output.as_mut_ptr()) })?;
        Ok(TaskAppearedInfo(unsafe { output.assume_init() }))
    }
}
/// Original TaskOrganizer instance; its Stub/controller live in shared Framework.
#[derive(Clone)]
pub struct TaskOrganizer(SharedReference);
impl TaskOrganizer {
    /// Original production constructor's null controller and supplied Executor.
    /// # Safety
    /// Callbacks implement the actual same-version Executor/overrides and source
    /// protects every accepted invocation and final foreign release.
    pub unsafe fn new(callbacks: Callbacks, source: &SourceBinding) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_task_organizer_sdk_new(&callbacks, source, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original registerOrganizer and actual server task list.
    pub fn register(&self) -> Result<TaskList, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_task_organizer_sdk_register(self.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(TaskList(unsafe { output.assume_init() }))
    }
    /// Original createRootTask, preserving this nullable Binder cookie and failure.
    pub fn create_root_task(&self, display_id: i32, mode: i32, cookie: Option<&Cookie>,
        remove_with_organizer: bool) -> Result<(), CallbackFailure> {
        complete(unsafe { native_task_organizer_sdk_create_root_task(self.0.as_reference(), display_id, mode,
            cookie.map_or(std::ptr::null(), |cookie| cookie.0.object.as_reference()), remove_with_organizer) })
    }
    /// Original unregisterOrganizer with the same registered Binder identity.
    pub fn unregister(&self) -> Result<(), CallbackFailure> {
        complete(unsafe { native_task_organizer_sdk_unregister(self.0.as_reference()) })
    }
}
fn text(call: impl FnOnce(TextReceiver, *mut c_void)) -> Option<Vec<u16>> {
    // API: M:java.lang.Object#toString()
    unsafe extern "C" fn receive(output: *mut c_void, data: *const u16, length: usize, present: bool) {
        *output.cast::<Option<Vec<u16>>>() = if !present { None } else {
            Some(if length == 0 { Vec::new() } else { std::slice::from_raw_parts(data, length).to_vec() })
        };
    }
    let mut output = None; call(receive, (&mut output as *mut Option<Vec<u16>>).cast()); output
}
/// Original TaskDescription.loadTaskDescriptionIcon using the shared Framework ATMS client.
pub fn load_task_description_icon(path: Option<&[u16]>, user: i32)
    -> Result<Option<native_bitmap_client::Bitmap>, CallbackFailure> {
    extern "C" {
        fn native_task_description_sdk_load_icon(path: *const u16, length: usize, user: i32,
            output: *mut Reference, present: *mut bool) -> *mut c_void;
    }
    let (path, length) = path.map_or((std::ptr::null(), 0), |path| (path.as_ptr(), path.len()));
    let mut output = std::mem::MaybeUninit::uninit();
    let mut present = false;
    unsafe {
        complete(native_task_description_sdk_load_icon(path, length, user, output.as_mut_ptr(), &mut present))?;
        Ok(present.then(|| native_bitmap_client::Bitmap::from_owned_reference(output.assume_init())))
    }
}

fn complete(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
extern "C" {
    fn native_task_info_sdk_to_string(value: *const Reference, receive: TextReceiver,
        output: *mut c_void) -> *mut c_void;
    fn native_task_organizer_sdk_launch_cookie_new(output: *mut CookieLoan) -> *mut c_void;
    fn native_task_organizer_sdk_create_root_task(value: *const Reference, display_id: i32,
        mode: i32, cookie: *const Reference, remove_with_organizer: bool) -> *mut c_void;
    fn native_task_organizer_sdk_new(callbacks: *const Callbacks, source: *const SourceBinding, output: *mut SharedReference) -> *mut c_void;
    fn native_task_organizer_sdk_register(value: *const Reference, output: *mut ListLoan) -> *mut c_void;
    fn native_task_organizer_sdk_unregister(value: *const Reference) -> *mut c_void;
    fn native_task_organizer_sdk_appeared_new(info: *const Reference, leash: *const Reference, output: *mut AppearedLoan) -> *mut c_void;
}

mod task_organizer_map_data;

extern "C" {
    fn native_window_container_token_sdk_equals(
        left: *const Reference,
        right: *const Reference,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_window_container_token_sdk_to_string(
        value: *const Reference,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void,
    ) -> *mut c_void;
}
