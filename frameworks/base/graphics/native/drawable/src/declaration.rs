// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Typed Drawable declarations over the original virtual-method transport.
use super::{class_abi as abi, Drawable, StateArray};
use native_application_abi::Reference;
use native_canvas_sdk::Canvas;
use native_color_state_list_client::ColorStateList;
use native_graphics_color_filter_client::ColorFilter;
use native_handler_runtime::CallbackFailure;
use native_outline_client::Outline;
use native_resources_read_abi::ResourcesSdkView;
use std::{ffi::c_void, marker::PhantomData, rc::Rc, sync::{atomic::AtomicU8, Arc}};

/// The exact fields of an original Drawable subclass in its declaring image.
pub struct DrawableClass<T> {
    identity: AtomicU8,
    name: &'static str,
    fields: PhantomData<fn(T) -> T>,
}

/// Fields and overrides issued together by this Drawable's original declaration.
pub struct DrawableDeclaration {
    name: &'static str,
    operations: abi::ClassOperations,
    _local: PhantomData<Rc<()>>,
}

/// The original factory state returned by a Drawable overriding getConstantState.
pub struct ConstantStateDeclaration(abi::DeclaredConstantState, PhantomData<Rc<()>>);

impl ConstantStateDeclaration {
    /// The allocating Looper owns this concrete factory and its captures.
    pub fn local<F>(factory: F) -> Self
    where
        F: Fn(Option<&ResourcesSdkView>) -> Result<Drawable, CallbackFailure> + 'static,
    {
        Self(abi::DeclaredConstantState {
            instance: local_reference(Rc::new(factory)),
            new_drawable: new_drawable::<F>,
            owner_local: true,
        }, PhantomData)
    }

    /// The actual state and captures permit callers to share the factory.
    pub fn shared<F>(factory: F) -> Self
    where
        F: Fn(Option<&ResourcesSdkView>) -> Result<Drawable, CallbackFailure> + Send + Sync + 'static,
    {
        Self(abi::DeclaredConstantState {
            instance: arc_reference(Arc::new(factory)),
            new_drawable: new_drawable::<F>,
            owner_local: false,
        }, PhantomData)
    }
}

impl<T: 'static> DrawableClass<T> {
    /// Defines a subclass inside its actual declaring image.
    pub const fn new(name: &'static str) -> Self {
        Self { identity: AtomicU8::new(0), name, fields: PhantomData }
    }

    fn identity(&'static self) -> usize {
        std::ptr::from_ref(&self.identity) as usize
    }

    /// Binds fields to the same prepared Looper that runs this constructor.
    pub fn local<S: DrawableOverrides<T>>(&'static self, fields: impl local_fields::Fields<T>) -> DrawableDeclaration {
        self.declaration::<S>(fields.into_reference(), true)
    }

    /// Binds fields whose actual original producers and consumers share them.
    pub fn shared<S: DrawableOverrides<T>>(&'static self, fields: Arc<T>) -> DrawableDeclaration
    where T: Send + Sync {
        self.declaration::<S>(arc_reference(fields), false)
    }

    fn declaration<S: DrawableOverrides<T>>(
        &'static self, instance: Reference, owner_local: bool,
    ) -> DrawableDeclaration {
        DrawableDeclaration {
            name: self.name,
            operations: abi::ClassOperations {
                struct_size: std::mem::size_of::<abi::ClassOperations>() as u32,
                version: abi::CLASS_OPERATIONS_VERSION,
                instance,
                sdk_class_identity: self.identity(),
                owner_local,
                overrides: install::<T, S>(),
            },
            _local: PhantomData,
        }
    }

    /// Projects the same fields after the original checkcast and owning Looper admission.
    pub fn with<R>(&'static self, drawable: &Drawable,
        body: impl FnOnce(Option<&T>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let instance = drawable.declaring_instance(self.name, self.identity())?;
        // The immutable class identity is set by this class at construction, and the
        // resident declaration acquired these fields on the permitted calling thread.
        body(instance.as_ref().map(|instance| unsafe { &*instance.as_ptr().cast::<T>() }))
    }
}

impl Drawable {
    /// Original Drawable superclass constructor and its declaring virtuals.
    pub fn new_subclass(declaration: DrawableDeclaration) -> Result<Self, CallbackFailure> {
        let name: Vec<u16> = declaration.name.encode_utf16().collect();
        unsafe { Self::new_declared(&declaration.operations, &name) }
    }

    /// Original ColorDrawable superclass constructor and its declaring virtuals.
    pub fn new_color_subclass(declaration: DrawableDeclaration) -> Result<Self, CallbackFailure> {
        let name: Vec<u16> = declaration.name.encode_utf16().collect();
        unsafe { Self::new_declared_color(&declaration.operations, &name) }
    }

    /// Original DrawableWrapper superclass constructor and its actual nullable child.
    pub fn new_wrapper_subclass(child: Option<&Drawable>, declaration: DrawableDeclaration)
        -> Result<Self, CallbackFailure> {
        let name: Vec<u16> = declaration.name.encode_utf16().collect();
        unsafe { Self::new_declared_wrapper(child, &declaration.operations, &name) }
    }
}

mod local_fields {
    use super::*;

    pub trait Fields<T> {
        fn into_reference(self) -> Reference;
    }

    impl<T: 'static> Fields<T> for Rc<T> {
        fn into_reference(self) -> Reference { local_reference(self) }
    }

    impl<T: 'static> Fields<T> for Arc<T> {
        fn into_reference(self) -> Reference { arc_reference(self) }
    }
}

fn local_reference<T: 'static>(fields: Rc<T>) -> Reference {
    unsafe { Reference::from_raw_parts(Rc::into_raw(fields).cast(), retain_local::<T>, release_local::<T>) }
}

// API: C:android.graphics.drawable.Drawable#<init>(), M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn retain_local<T>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.graphics.drawable.Drawable#<init>(), M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn release_local<T>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<T>()) });
}

fn arc_reference<T: 'static>(fields: Arc<T>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(fields).cast(), retain_shared::<T>, release_shared::<T>) }
}

// API: C:android.graphics.drawable.Drawable#<init>(), M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn retain_shared<T>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.graphics.drawable.Drawable#<init>(), M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn release_shared<T>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

// API: M:android.graphics.drawable.Drawable.ConstantState#newDrawable(android.content.res.Resources)
unsafe extern "C" fn new_drawable<F>(
    data: *const c_void, resources: *const ResourcesSdkView, output: *mut abi::DrawableValue,
) -> *mut c_void
where F: Fn(Option<&ResourcesSdkView>) -> Result<Drawable, CallbackFailure> {
    let factory = unsafe { &*data.cast::<F>() };
    let resources = unsafe { resources.as_ref() };
    complete(factory(resources), |drawable| unsafe { output.write(abi::DrawableValue(drawable.0)) })
}

fn complete<T>(result: Result<T, CallbackFailure>, success: impl FnOnce(T)) -> *mut c_void {
    match result {
        Ok(value) => {
            success(value);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

macro_rules! adapter {
    (direct $slot:ident ($($arg:ident : $kind:ty),*) -> $result:ty, $api:literal) => {
        // API: C:android.graphics.drawable.Drawable#<init>()
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue, $($arg: $kind),*
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(fields, &drawable, $($arg),*), |()| {})
        }
    };
    (output $slot:ident () -> $result:ty, $api:literal) => {
        // API: C:android.graphics.drawable.Drawable#<init>()
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue, output: *mut $result,
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(fields, &drawable),
                |value| unsafe { output.write(value) })
        }
    };
    (canvas $slot:ident ($arg:ident : $kind:ty) -> $result:ty, $api:literal) => {
        // API: C:android.graphics.drawable.Drawable#<init>()
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue, canvas: &native_canvas_sdk_abi::Canvas,
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(
                fields, &drawable, Canvas::from_borrowed_api(canvas)), |()| {})
        }
    };
    (borrow $slot:ident ($arg:ident : $kind:ty) -> $result:ty, $api:literal, $adopt:expr) => {
        // API: C:android.graphics.drawable.Drawable#<init>()
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue, argument: *const Reference,
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            let argument = unsafe { argument.as_ref() }.map(|reference| unsafe { ($adopt)(reference.clone()) });
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(
                fields, &drawable, argument.as_ref()), |()| {})
        }
    };
    (tint_list $slot:ident ($arg:ident : $kind:ty) -> $result:ty, $api:literal) => {
        // API: M:android.graphics.drawable.Drawable#setTintList(android.content.res.ColorStateList)
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue, tint: *const c_void,
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            let tint = std::ptr::NonNull::new(tint.cast_mut())
                .map(|handle| unsafe { ColorStateList::from_borrowed_handle(handle) });
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(
                fields, &drawable, tint.as_ref()), |()| {})
        }
    };
    (tint_mode $slot:ident ($arg:ident : $kind:ty) -> $result:ty, $api:literal) => {
        // API: M:android.graphics.drawable.Drawable#setTintMode(android.graphics.PorterDuff.Mode), M:android.graphics.drawable.Drawable#setTintBlendMode(android.graphics.BlendMode)
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue, present: bool, mode: i32,
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(
                fields, &drawable, present.then_some(mode)), |()| {})
        }
    };
    (state $slot:ident ($arg:ident : $kind:ty) -> $result:ty, $api:literal) => {
        // API: C:android.graphics.drawable.Drawable#<init>()
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue,
            state: *const abi::StateArray, output: *mut bool,
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            let state = unsafe { state.as_ref() }.map(StateArray::from_borrowed);
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(
                fields, &drawable, state.as_ref()), |value| unsafe { output.write(value) })
        }
    };
    (nullable $slot:ident () -> $result:ty, $api:literal, $raw:ty, $take:expr) => {
        // API: C:android.graphics.drawable.Drawable#<init>()
        pub(super) unsafe extern "C" fn invoke<T, S: DrawableOverrides<T>>(
            data: *const c_void, value: &abi::DrawableValue, present: *mut bool, output: *mut $raw,
        ) -> *mut c_void {
            let fields = unsafe { &*data.cast::<T>() };
            let drawable = Drawable::from_callback(value);
            complete(S::CALLBACKS.$slot.expect("selected Drawable override")(fields, &drawable),
                |value| unsafe {
                    present.write(value.is_some());
                    if let Some(value) = value {
                        output.write(($take)(value));
                    }
                })
        }
    };
}

macro_rules! drawable_callbacks {
    ($( $kind:ident $slot:ident ($($arg:ident : $arg_type:ty),*) -> $result:ty
        = $api:literal $( [$($extra:tt)*] )?; )*) => {
        /// Typed overrides of the original Drawable virtuals.
        #[allow(clippy::type_complexity)]
        pub struct DrawableCallbacks<T> {
            $(#[doc = $api]
            pub $slot: Option<fn(&T, &Drawable, $($arg_type),*) -> Result<$result, CallbackFailure>>,)*
        }

        impl<T> DrawableCallbacks<T> {
            /// Every virtual inherits its original superclass implementation.
            pub const INHERITED: Self = Self { $($slot: None,)* };
        }

        /// The actual override set of this Drawable subclass.
        pub trait DrawableOverrides<T> {
            /// Original virtuals implemented by this subclass.
            const CALLBACKS: DrawableCallbacks<T>;
        }

        fn install<T, S: DrawableOverrides<T>>() -> abi::OverrideTable {
            abi::OverrideTable {
                $($slot: S::CALLBACKS.$slot.map(|_| $slot::invoke::<T, S> as _),)*
            }
        }

        $(mod $slot {
            use super::*;
            adapter!($kind $slot($($arg : $arg_type),*) -> $result, $api $(, $($extra)*)?);
        })*
    };
}

drawable_callbacks! {
    canvas draw(canvas: &Canvas) -> () = "M:android.graphics.drawable.Drawable#draw(android.graphics.Canvas)";
    direct on_bounds_change(left: i32, top: i32, right: i32, bottom: i32) -> () = "M:android.graphics.drawable.Drawable#onBoundsChange(android.graphics.Rect)";
    direct set_alpha(alpha: i32) -> () = "M:android.graphics.drawable.Drawable#setAlpha(int)";
    output get_alpha() -> i32 = "M:android.graphics.drawable.Drawable#getAlpha()";
    borrow set_color_filter(filter: Option<&ColorFilter>) -> () = "M:android.graphics.drawable.Drawable#setColorFilter(android.graphics.ColorFilter)" [ColorFilter::from_owned_reference];
    nullable get_color_filter() -> Option<ColorFilter> = "M:android.graphics.drawable.Drawable#getColorFilter()" [Reference, |value: ColorFilter| value.as_reference().clone()];
    direct set_filter_bitmap(enabled: bool) -> () = "M:android.graphics.drawable.Drawable#setFilterBitmap(boolean)";
    output get_opacity() -> i32 = "M:android.graphics.drawable.Drawable#getOpacity()";
    output is_stateful() -> bool = "M:android.graphics.drawable.Drawable#isStateful()";
    state on_state_change(state: Option<&StateArray>) -> bool = "M:android.graphics.drawable.Drawable#onStateChange(int[])";
    output intrinsic_width() -> i32 = "M:android.graphics.drawable.Drawable#getIntrinsicWidth()";
    output intrinsic_height() -> i32 = "M:android.graphics.drawable.Drawable#getIntrinsicHeight()";
    output minimum_width() -> i32 = "M:android.graphics.drawable.Drawable#getMinimumWidth()";
    output minimum_height() -> i32 = "M:android.graphics.drawable.Drawable#getMinimumHeight()";
    nullable get_constant_state() -> Option<ConstantStateDeclaration> = "M:android.graphics.drawable.Drawable#getConstantState()" [abi::DeclaredConstantState, |value: ConstantStateDeclaration| value.0];
    direct inflate_with_theme() -> () = "M:android.graphics.drawable.Drawable#inflate(android.content.res.Resources,org.xmlpull.v1.XmlPullParser,android.util.AttributeSet,android.content.res.Resources.Theme)";
    borrow get_outline(outline: Option<&Outline>) -> () = "M:android.graphics.drawable.Drawable#getOutline(android.graphics.Outline)" [Outline::from_reference];
    output is_projected() -> bool = "M:android.graphics.drawable.Drawable#isProjected()";
    tint_list set_tint_list(tint: Option<&ColorStateList>) -> () = "M:android.graphics.drawable.Drawable#setTintList(android.content.res.ColorStateList)";
    tint_mode set_tint_mode(mode: Option<i32>) -> () = "M:android.graphics.drawable.Drawable#setTintMode(android.graphics.PorterDuff.Mode)";
    tint_mode set_tint_blend_mode(mode: Option<i32>) -> () = "M:android.graphics.drawable.Drawable#setTintBlendMode(android.graphics.BlendMode)";
}
