// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Android Display/WindowMetrics SDK. No Global, listener registry, Context
//! state or Framework layout is copied into an APP.
use super::{copied_error, receive_reference, Context, Error};
use native_application_abi::SharedReference;
use native_context_sdk_abi::{Complete, DisplayListenerDispatch, Reference, ReferenceResult};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, mem::{size_of, MaybeUninit}, sync::Arc};

/// Original DisplayManager.DisplayListener, delivered on its selected Handler.
pub trait DisplayListener: Send + Sync + 'static {
    /// Original onDisplayAdded callback.
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure>;
    /// Original onDisplayChanged callback.
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure>;
    /// Original onDisplayRemoved callback.
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure>;
}

/// The same Context-selected Framework DisplayManager facade.
#[derive(Clone)]
pub struct DisplayManager(SharedReference);
impl DisplayManager {
    /// Original getDisplays(null) and this Context's per-display objects.
    pub fn get_displays(&self) -> Result<Vec<native_display_client::Display>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_display_get_displays(owner: *const c_void, output: *mut c_void,
                receive: unsafe extern "C" fn(*mut c_void, native_display_client::Display) -> *mut c_void) -> *mut c_void;
        }
        // API: M:android.hardware.display.DisplayManager#getDisplays()
        unsafe extern "C" fn receive(output: *mut c_void, display: native_display_client::Display) -> *mut c_void {
            let output = &mut *output.cast::<Vec<native_display_client::Display>>();
            if output.try_reserve(1).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            output.push(display);
            std::ptr::null_mut()
        }
        let mut displays = Vec::<native_display_client::Display>::new();
        let failure = unsafe {
            native_context_sdk_display_get_displays(self.0.as_ptr(), (&mut displays as *mut Vec<_>).cast(), receive)
        };
        if failure.is_null() { Ok(displays) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original per-Context cached getDisplay, including a legal absent Display.
    pub fn get_display(&self, id: i32) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_context_sdk_display_get(self.0.as_ptr(), id, &mut present, output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(present.then(|| unsafe { output.assume_init() }))
        } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original registerDisplayListener with null choosing the calling Looper.
    /// source roots the listener's complete component before any acceptance.
    pub fn register_listener<T: DisplayListener>(&self, listener: Arc<T>, handler: Option<&Handler>,
        source: &Reference) -> Result<(), CallbackFailure> {
        // API: M:android.hardware.display.DisplayManager#registerDisplayListener(android.hardware.display.DisplayManager.DisplayListener,android.os.Handler)
        unsafe extern "C" fn retain<T: DisplayListener>(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<T>());
        }
        // API: M:android.hardware.display.DisplayManager#registerDisplayListener(android.hardware.display.DisplayManager.DisplayListener,android.os.Handler)
        unsafe extern "C" fn release<T: DisplayListener>(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<T>()));
        }
        // API: M:android.hardware.display.DisplayManager.DisplayListener#onDisplayAdded(int)
        unsafe extern "C" fn added<T: DisplayListener>(data: *const c_void, id: i32) -> *mut c_void {
            (*data.cast::<T>()).on_display_added(id).err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.hardware.display.DisplayManager.DisplayListener#onDisplayChanged(int)
        unsafe extern "C" fn changed<T: DisplayListener>(data: *const c_void, id: i32) -> *mut c_void {
            (*data.cast::<T>()).on_display_changed(id).err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.hardware.display.DisplayManager.DisplayListener#onDisplayRemoved(int)
        unsafe extern "C" fn removed<T: DisplayListener>(data: *const c_void, id: i32) -> *mut c_void {
            (*data.cast::<T>()).on_display_removed(id).err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        let source = source.clone();
        let dispatch = DisplayListenerDispatch { struct_size: size_of::<DisplayListenerDispatch>() as u32,
            reserved: 0, object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(listener).cast(), retain::<T>, release::<T>,
            )) }, added: added::<T>,
            changed: changed::<T>, removed: removed::<T> };
        let failure = unsafe { native_context_sdk_display_register(self.0.as_ptr(), &dispatch,
            handler.map_or(std::ptr::null(), |handler| handler.clone().into_owned_native_handle()), &source) };
        // source remains live beyond the local dispatch's foreign release.
        drop(dispatch);
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original same-allocation identity removal; this does not construct a fake listener.
    pub fn unregister_listener<T: DisplayListener>(&self, listener: &Arc<T>) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_context_sdk_display_unregister(self.0.as_ptr(),
            Arc::as_ptr(listener) as usize) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

/// The original controller-created WindowMetrics, retaining its lazy Context supplier.
#[derive(Clone)]
pub struct WindowMetrics(Reference);
/// Same immutable WindowInsets returned by the real lazy supplier/cache.
#[derive(Clone)]
#[repr(transparent)]
pub struct WindowInsets(Reference);
/// Same original WindowInsets.Builder state, held only by its original owner.
#[derive(Clone)]
pub struct WindowInsetsBuilder(Reference);
/// Same original nullable getDisplayCutout result, never an APP geometry copy.
#[derive(Clone)]
pub struct DisplayCutout(Reference);
/// Original returned immutable Insets, including the shared NONE identity.
#[derive(Clone)]
pub struct Insets { object: SharedReference, values: [i32; 4] }
/// Original same mutable Rect from getBounds; width/height are live owner reads.
#[derive(Clone)]
pub struct WindowBounds(Reference);
/// Same Context fetcher's original WindowManager and its allocating Context lease.
#[derive(Clone)]
pub struct WindowManager(SharedReference);
impl WindowManager {
    /// Adopts the same process-shareable manager returned by the Activity SDK.
    /// # Safety
    /// `reference` must be the original, owned result of Activity.getWindowManager.
    #[doc(hidden)]
    pub unsafe fn from_activity_reference(reference: Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(reference) })
    }

    /// Original addView on the View's Looper, retaining its original source through callbacks.
    pub fn add_view(&self, view: Option<&native_view_client::View<'_>>,
        params: &native_window_layout_params_sdk::LayoutParams) -> Result<(), CallbackFailure> {
        extern "C" { fn native_context_sdk_window_manager_add_view(manager: *const c_void,
            view: *const Reference, params: *const Reference) -> *mut c_void; }
        window_call(unsafe { native_context_sdk_window_manager_add_view(self.0.as_ptr(),
            view.map_or(std::ptr::null(), |value| value.as_reference()), params.as_reference()) })
    }
    /// Original updateViewLayout on the View's Looper, with the same manager and attributes.
    pub fn update_view_layout(&self, view: &native_view_client::View<'_>,
        params: &native_window_layout_params_sdk::LayoutParams) -> Result<(), CallbackFailure> {
        extern "C" { fn native_context_sdk_window_manager_update_view(manager: *const c_void,
            view: *const Reference, params: *const Reference) -> *mut c_void; }
        window_call(unsafe { native_context_sdk_window_manager_update_view(
            self.0.as_ptr(), view.as_reference(), params.as_reference()) })
    }
    /// Original immediate removal on the View's Looper, including detach and source retirement.
    pub fn remove_view_immediate(&self, view: &native_view_client::View<'_>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_context_sdk_window_manager_remove_view_immediate(manager: *const c_void,
            view: *const Reference) -> *mut c_void; }
        window_call(unsafe { native_context_sdk_window_manager_remove_view_immediate(self.0.as_ptr(), view.as_reference()) })
    }
    /// Original eager metrics set, retaining the same objects in the Core Set's bucket order.
    pub fn possible_maximum_window_metrics(&self, display_id: i32) -> Result<Vec<WindowMetrics>, Error> {
        // API: M:android.view.WindowManager#getPossibleMaximumWindowMetrics(int)
        unsafe extern "C" fn receive(output: *mut c_void, objects: *const Reference, len: usize) -> *mut c_void {
            let values = &mut *output.cast::<Vec<WindowMetrics>>();
            if values.try_reserve_exact(len).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if len != 0 {
                values.extend(std::slice::from_raw_parts(objects, len).iter().cloned().map(WindowMetrics));
            }
            std::ptr::null_mut()
        }
        let mut values = Vec::new();
        let failure = unsafe { native_context_sdk_window_manager_possible_metrics(self.0.as_ptr(), display_id,
            receive, (&mut values as *mut Vec<WindowMetrics>).cast()) };
        if failure.is_null() { Ok(values) }
        else { Err(Error::Original(unsafe { CallbackFailure::from_owned_handle(failure) })) }
    }
    /// Original lazy metrics construction on this same cached manager/controller.
    pub fn current_window_metrics(&self) -> Result<WindowMetrics, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_window_manager_current_metrics(self.0.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous original WindowManager metrics")?.map(WindowMetrics)
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))
    }
    /// Same manager/Context owner lease, not a reconstructed Windowless manager.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}

fn window_call(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
impl WindowMetrics {
    /// Original Object.toString without forcing the lazy WindowInsets supplier.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, len: usize) -> *mut c_void {
            let value = &mut *output.cast::<Vec<u16>>();
            if value.try_reserve_exact(len).is_err() {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if len != 0 { value.extend_from_slice(std::slice::from_raw_parts(text, len)); }
            std::ptr::null_mut()
        }
        let mut text = Vec::new();
        let failure = unsafe { native_context_sdk_window_metrics_text(self.0.as_ptr(), receive,
            (&mut text as *mut Vec<u16>).cast()) };
        if failure.is_null() { Ok(text) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original lazy getWindowInsets, preserving provider failure and same cache.
    pub fn window_insets(&self) -> Result<WindowInsets, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_window_metrics_insets(self.0.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous WindowMetrics.getWindowInsets")?.map(WindowInsets)
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))
    }
    /// Original getBounds, not a reconstructed rectangle for each invocation.
    pub fn bounds(&self) -> Result<WindowBounds, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_window_metrics_bounds(self.0.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous WindowMetrics.getBounds")?.map(WindowBounds)
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))
    }
}
impl WindowInsets {
    /// Original canonical WindowInsets.CONSUMED singleton.
    pub fn consumed() -> Self {
        extern "C" { fn native_window_insets_sdk_consumed(output: *mut Reference); }
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_window_insets_sdk_consumed(output.as_mut_ptr());
            Self(output.assume_init())
        }
    }
    /// Reads this SAME owner's original visibility array and mask semantics.
    pub fn is_visible(&self,types:i32)->Result<bool,Error>{
        extern "C"{fn native_context_sdk_window_insets_visible(insets:*const c_void,types:i32,output:*mut bool);}
        let mut visible=false;
        unsafe{native_context_sdk_window_insets_visible(self.0.as_ptr(),types,&mut visible);}Ok(visible)
    }
    /// Original compatibility-system Insets bottom, including the original
    /// compat type and visibility policy; not a hard-coded getInsets mask.
    pub fn system_window_inset_bottom(&self)->Result<i32,Error>{
        extern "C"{fn native_context_sdk_window_insets_system_bottom(insets:*const c_void,output:*mut i32);}
        let mut output=0;unsafe{native_context_sdk_window_insets_system_bottom(self.0.as_ptr(),&mut output);}Ok(output)
    }
    /// Same opaque Android API value retained for a View callback return.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Original nullable View.getRootWindowInsets on the View's current UI thread.
    pub fn from_root_view(view: &native_view_client::View<'_>) -> Result<Option<Self>, CallbackFailure> {
        view.root_window_insets().map(|insets| insets.map(|value| Self(value.into_reference())))
    }
    /// Borrows the same immutable WindowInsets passed to a View callback.
    pub fn borrowed(value: &native_view_client::object_abi::WindowInsetsValue) -> &Self {
        // Both types are transparent over the issuer's retained Reference.
        unsafe { &*std::ptr::from_ref(value.as_reference()).cast::<Self>() }
    }

    /// Transfers the same WindowInsets as a typed View callback result.
    pub fn into_value(self) -> native_view_client::object_abi::WindowInsetsValue {
        unsafe { native_view_client::object_abi::WindowInsetsValue::from_owner(self.0) }
    }

    /// Original getInsets(typeMask), retaining the actual shared Insets/NONE.
    pub fn get_insets(&self, types: i32) -> Result<Insets, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        let mut values = MaybeUninit::<[i32; 4]>::uninit();
        unsafe { native_context_sdk_window_insets_get(self.0.as_ptr(), types,
            values.as_mut_ptr().cast(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let object = result.expect("synchronous WindowInsets.getInsets")?
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))?;
        Ok(Insets { object: unsafe { SharedReference::from_owned(object) }, values: unsafe { values.assume_init() } })
    }
    /// Original nullable getDisplayCutout on this same WindowInsets.
    pub fn display_cutout(&self) -> Result<Option<DisplayCutout>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_window_insets_cutout(self.0.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        Ok(result.expect("synchronous WindowInsets.getDisplayCutout")?.map(DisplayCutout))
    }
    /// Original getInsetsIgnoringVisibility and its actual IME rejection.
    pub fn insets_ignoring_visibility(&self, types: i32) -> Result<Insets, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        let mut values = MaybeUninit::<[i32; 4]>::uninit();
        unsafe { native_context_sdk_window_insets_ignoring_visibility(self.0.as_ptr(), types,
            values.as_mut_ptr().cast(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        let object = result.expect("synchronous WindowInsets.getInsetsIgnoringVisibility")?
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))?;
        Ok(Insets { object: unsafe { SharedReference::from_owned(object) }, values: unsafe { values.assume_init() } })
    }
}
impl DisplayCutout {
    /// Original getBoundingRectTop snapshot from this same immutable geometry.
    pub fn bounding_rect_top(&self) -> [i32; 4] {
        extern "C" {
            fn native_context_sdk_display_cutout_bounding_rect_top(cutout: *const c_void, output: *mut [i32; 4]);
        }
        let mut result = [0; 4];
        unsafe { native_context_sdk_display_cutout_bounding_rect_top(self.0.as_ptr(), &mut result); }
        result
    }
    /// Original DisplayCutout.equals, including the same parser information.
    pub fn value_equals(&self, other: &Self) -> bool {
        extern "C" {
            fn native_context_sdk_display_cutout_equals(cutout: *const c_void, other: *const c_void) -> bool;
        }
        unsafe { native_context_sdk_display_cutout_equals(self.0.as_ptr(), other.0.as_ptr()) }
    }
    /// Original isEmpty compares this cutout's safe insets with zero.
    pub fn is_empty(&self) -> Result<bool, Error> {
        Ok(self.safe_insets()? == [0; 4])
    }
    /// Original immutable waterfall Insets values from the same geometry owner.
    pub fn waterfall_insets(&self) -> [i32; 4] {
        extern "C" { fn native_context_sdk_display_cutout_waterfall_insets(cutout: *const c_void, values: *mut i32); }
        let mut output = [0; 4];
        unsafe { native_context_sdk_display_cutout_waterfall_insets(self.0.as_ptr(), output.as_mut_ptr()); }
        output
    }
    /// Original safe-inset public getter values. This does not parse the path or
    /// manufacture an empty cutout when the actual WindowInsets result is null.
    pub fn safe_insets(&self) -> Result<[i32; 4], Error> {
        let mut values = MaybeUninit::<[i32; 4]>::uninit();
        unsafe { native_context_sdk_display_cutout_safe_insets(self.0.as_ptr(),
            values.as_mut_ptr().cast()); Ok(values.assume_init()) }
    }
}
impl Insets {
    /// Original immutable Insets.of, including its canonical all-zero NONE.
    pub fn of(left:i32,top:i32,right:i32,bottom:i32)->Self {
        let mut output=MaybeUninit::uninit();
        unsafe { native_graphics_insets_of_sdk(left,top,right,bottom,output.as_mut_ptr());
            Self { object:SharedReference::from_owned(output.assume_init()),values:[left,top,right,bottom] } }
    }
    /// Public immutable left/top/right/bottom fields returned by their same owner.
    pub fn values(&self) -> [i32; 4] { self.values }
    /// Same original Insets/NONE allocation, not a copied object or APP singleton.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
}
impl WindowInsetsBuilder {
    /// Original copy constructor. None means its original null argument, not
    /// the distinct default Builder() constructor or a fabricated empty Insets.
    pub fn new(source:Option<&WindowInsets>)->Result<Self,CallbackFailure> {
        let mut output=MaybeUninit::uninit();
        let failure=unsafe { native_window_insets_builder_sdk_new(source.map_or(
            std::ptr::null(),|source|source.as_reference()),output.as_mut_ptr()) };
        if failure.is_null(){Ok(Self(unsafe{output.assume_init()}))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original setInsets on this SAME Builder and same immutable Insets object.
    pub fn set_insets(&self,types:i32,insets:Option<&Insets>)->Result<&Self,CallbackFailure> {
        let failure=unsafe { native_window_insets_builder_sdk_set(self.0.as_ptr(),types,
            insets.map_or(std::ptr::null(),|insets|insets.as_reference())) };
        if failure.is_null(){Ok(self)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original exact-IME/null validation and maximum-insets mutation.
    pub fn set_insets_ignoring_visibility(&self,types:i32,insets:Option<&Insets>)
        ->Result<&Self,CallbackFailure> {
        let failure=unsafe { native_window_insets_builder_sdk_set_ignoring_visibility(self.0.as_ptr(),
            types,insets.map_or(std::ptr::null(),|insets|insets.as_reference())) };
        if failure.is_null(){Ok(self)}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original build issues a new WindowInsets with the owner's original array
    /// copy/sharing semantics, never an APP geometry snapshot or second cache.
    pub fn build(&self)->WindowInsets {
        let mut output=MaybeUninit::uninit();
        unsafe{native_window_insets_builder_sdk_build(self.0.as_ptr(),output.as_mut_ptr());
            WindowInsets(output.assume_init())}
    }
}
impl WindowBounds {
    /// Original Rect copy-constructor inputs, read from this same live bounds Rect.
    /// The caller creates its own two original Rects; no origin or size is inferred.
    pub fn copy_coordinates(&self) -> [i32; 4] {
        let mut output = MaybeUninit::<[i32; 4]>::uninit();
        unsafe { native_context_sdk_window_bounds_coordinates(self.0.as_ptr(),
            output.as_mut_ptr().cast()); output.assume_init() }
    }
    /// Same Rect.width with original signed overflow.
    pub fn width(&self) -> i32 { unsafe { native_context_sdk_window_bounds_width(self.0.as_ptr()) } }
    /// Same Rect.height with original signed overflow.
    pub fn height(&self) -> i32 { unsafe { native_context_sdk_window_bounds_height(self.0.as_ptr()) } }
}
impl Context {
    /// Original WindowManager getter, preserving the same Context/cache/manager identity.
    pub fn window_manager(&self) -> Result<WindowManager, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_window_manager(self.base.object.as_reference(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous Context WindowManager")?.map(|reference|
            WindowManager(unsafe { SharedReference::from_owned(reference) }))
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))
    }
    /// Original Context.getDisplay on the same ContextImpl, including its UI-context check.
    pub fn display(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_context_sdk_context_display(self.base.object.as_ptr(), &mut present, output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(present.then(|| unsafe { output.assume_init() }))
        } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original same-cache getSystemService(DisplayManager.class).
    pub fn display_manager(&self) -> Result<Option<DisplayManager>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_display_manager(self.base.object.as_ptr(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        // This Context issuer returns the same synchronized manager/cache with an owned Arc.
        Ok(result.expect("synchronous Context DisplayManager")?.map(|reference|
            DisplayManager(unsafe { SharedReference::from_owned(reference) })))
    }
    /// Original getCurrentWindowMetrics after this Context's same WindowManager fetcher.
    pub fn current_window_metrics(&self) -> Result<WindowMetrics, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_current_window_metrics(self.base.object.as_reference(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous current WindowMetrics")?.map(WindowMetrics)
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))
    }
    /// Original same-manager getMaximumWindowMetrics; Insets remains unevaluated.
    pub fn maximum_window_metrics(&self) -> Result<WindowMetrics, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_maximum_window_metrics(self.base.object.as_reference(), receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous maximum WindowMetrics")?.map(WindowMetrics)
            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))
    }
    /// Original Context.getDisplayId, not an assumed default display.
    pub fn display_id(&self) -> Result<i32, Error> {
        // API: M:android.content.Context#getDisplayId()
        unsafe extern "C" fn receive(out: *mut c_void, status: native_context_sdk_abi::StatusRef,
            failure: *mut c_void) {
            *out.cast::<Option<Result<(), Error>>>() = Some(copied_error(status, failure));
        }
        let mut value = MaybeUninit::uninit();
        let mut result: Option<Result<(), Error>> = None;
        unsafe { native_context_sdk_display_id(self.base.object.as_ptr(), value.as_mut_ptr(), receive,
            (&mut result as *mut Option<Result<(), Error>>).cast()); }
        result.expect("synchronous Context.getDisplayId")?;
        Ok(unsafe { value.assume_init() })
    }
}
extern "C" {
    fn native_context_sdk_window_manager_possible_metrics(manager: *const c_void, display_id: i32,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void,
        output: *mut c_void) -> *mut c_void;
    fn native_context_sdk_window_metrics_text(metrics: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void,
        output: *mut c_void) -> *mut c_void;
    fn native_graphics_insets_of_sdk(left:i32,top:i32,right:i32,bottom:i32,output:*mut Reference);
    fn native_window_insets_builder_sdk_new(source:*const Reference,output:*mut Reference)->*mut c_void;
    fn native_window_insets_builder_sdk_set(builder:*const c_void,types:i32,insets:*const Reference)->*mut c_void;
    fn native_window_insets_builder_sdk_set_ignoring_visibility(builder:*const c_void,
        types:i32,insets:*const Reference)->*mut c_void;
    fn native_window_insets_builder_sdk_build(builder:*const c_void,output:*mut Reference);
    fn native_context_sdk_window_insets_get(insets: *const c_void, types: i32,
        values: *mut i32, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_window_insets_cutout(insets: *const c_void,
        receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_display_cutout_safe_insets(cutout: *const c_void, values: *mut i32);
    fn native_context_sdk_window_bounds_coordinates(bounds: *const c_void, values: *mut i32);
    fn native_context_sdk_window_manager(context: *const Reference, receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_window_manager_current_metrics(manager: *const c_void,
        receive: ReferenceResult, output: *mut c_void);
    fn native_context_sdk_context_display(context: *const c_void, present: *mut bool,
        output: *mut native_display_client::Display) -> *mut c_void;
    fn native_context_sdk_display_get(owner: *const c_void, id: i32, present: *mut bool,
        output: *mut native_display_client::Display) -> *mut c_void;
    fn native_context_sdk_display_manager(context: *const c_void, receive: ReferenceResult, out: *mut c_void);
    fn native_context_sdk_display_register(owner: *const c_void, dispatch: *const DisplayListenerDispatch,
        handler: *const c_void, source: *const Reference) -> *mut c_void;
    fn native_context_sdk_display_unregister(owner: *const c_void, identity: usize) -> *mut c_void;
    fn native_context_sdk_display_id(context: *const c_void, value: *mut i32,
        receive: Complete, out: *mut c_void);
    fn native_context_sdk_current_window_metrics(context: *const Reference, receive: ReferenceResult, out: *mut c_void);
    fn native_context_sdk_maximum_window_metrics(context: *const Reference, receive: ReferenceResult, out: *mut c_void);
    fn native_context_sdk_window_metrics_insets(metrics: *const c_void, receive: ReferenceResult, out: *mut c_void);
    fn native_context_sdk_window_insets_ignoring_visibility(insets: *const c_void, types: i32,
        values: *mut i32, receive: ReferenceResult, out: *mut c_void);
    fn native_context_sdk_window_metrics_bounds(metrics: *const c_void, receive: ReferenceResult, out: *mut c_void);
    fn native_context_sdk_window_bounds_width(bounds: *const c_void) -> i32;
    fn native_context_sdk_window_bounds_height(bounds: *const c_void) -> i32;
}
