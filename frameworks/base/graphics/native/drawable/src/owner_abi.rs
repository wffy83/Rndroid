// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Drawable ConstantState lifetime boundary. Cache policy remains in ResourcesImpl.
use super::{DrawableConstantState, DrawableInstance, DrawableResourceAuthority};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(not(native_framework_libcore))]
use native_framework_resources::{SystemResourceAssets, SystemResourceSource, SystemResourceValue};
#[cfg(not(native_framework_libcore))]
use super::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use std::{ffi::c_char, ptr::NonNull};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

const BASE_SET_TINT_MODE_INVOKED: u8 = 1;
const BASE_SET_BLEND_MODE_INVOKED: u8 = 2;
const DEFAULT_TINT_MODE: i32 = 5; // SRC_IN

/// One strong lease on the original Drawable allocation.
#[cfg(native_framework_libcore)]
#[derive(Debug)]
pub struct DrawableInstanceHandle {
    instance: Arc<Instance>,
    // The existing serialized graphics caller can move a lease but cannot share its use.
    serialized: std::marker::PhantomData<std::cell::Cell<()>>,
}

#[cfg(native_framework_libcore)]
impl DrawableInstanceHandle {
    /// Address of this retained instance for existing internal graphics operations.
    pub(crate) fn as_native_handle(&self) -> *const c_void {
        Arc::as_ptr(&self.instance).cast()
    }

    pub(crate) fn into_native_handle(self) -> *mut c_void {
        Arc::into_raw(self.instance).cast_mut().cast()
    }

    // Native Resources transfers a strong reference to this exact Drawable allocation.
    pub(crate) unsafe fn from_native_handle(handle: std::ptr::NonNull<c_void>) -> Self {
        from_instance(unsafe { Arc::from_raw(handle.as_ptr().cast::<Instance>()) })
    }
}

/// Inflates the exact TypedValue after its original ResourcesImpl cache miss.
pub fn inflate_value_for_resources(value: &native_framework_resources::ResolvedResourceValue,
    resources: native_framework_resources::ResourceAssets,
    colors: super::DrawableResources, density: i32, uptime: u64)
    -> Result<DrawableInstanceHandle, super::DrawableError> {
    let authority = Arc::new(DrawableResourceAuthority::for_platform_resources(resources, colors));
    let instance = super::inflate::inflate_uncached_resolved(&authority, value.clone(), density,
        &mut Vec::new(), uptime)?;
    Ok(own_instance(instance))
}

/// Original ConstantState.newDrawable(Resources), with the actual Resources wrapper.
pub fn new_instance_for_resources(factory: &OriginalConstantState,
    resources: native_framework_resources::ResourceAssets,
    colors: super::DrawableResources, uptime: u64)
    -> Result<DrawableInstanceHandle, super::DrawableError> {
    let authority = Arc::new(DrawableResourceAuthority::for_platform_resources(resources, colors));
    let instance = DrawableInstance::from_constant_state(factory.0.clone(), authority, uptime)?;
    Ok(own_instance(instance))
}

/// Original ColorStateListDrawable constructor retaining the same color object.
pub fn color_instance_for_resources(color: native_color_state_list_client::ColorStateList,
    resources: native_framework_resources::ResourceAssets,
    colors: super::DrawableResources, uptime: u64)
    -> Result<DrawableInstanceHandle, super::DrawableError> {
    let authority = Arc::new(DrawableResourceAuthority::for_platform_resources(resources, colors));
    let instance = DrawableInstance::from_color_state_list(color, authority, uptime)?;
    Ok(own_instance(instance))
}

/// Original mutate/applyTheme/clearMutated suffix; errors retain the applied prefix.
pub fn apply_theme_borrowed(
    instance: &DrawableInstanceHandle, theme: super::DrawableThemeRef<'_>, mutate: bool,
) -> Result<(), super::DrawableError> {
    let borrowed = borrow_owned_instance(instance);
    if mutate {
        borrowed.mutate().map_err(super::DrawableError::Original)?;
    }
    borrowed.apply_theme(theme).map_err(super::DrawableError::Original)?;
    if mutate {
        borrowed.instance().lock().unwrap().clear_mutated();
    }
    Ok(())
}

/// Queries original DrawableContainer membership and canApplyTheme.
pub fn cache_properties_borrowed(
    instance: &DrawableInstanceHandle,
) -> Result<(bool, bool), super::DrawableError> {
    let borrowed = borrow_owned_instance(instance);
    let instance = borrowed.instance().lock().unwrap();
    Ok((instance.is_drawable_container(), instance.can_apply_theme()?))
}

/// Retains the actual ConstantState, including adaptive icon state preparation.
pub fn constant_state_borrowed(
    instance: &DrawableInstanceHandle,
) -> Result<Option<OriginalConstantState>, super::DrawableError> {
    let borrowed = borrow_owned_instance(instance);
    if borrowed.is_adaptive() {
        return borrowed.adaptive_constant_state().map_err(super::DrawableError::Original);
    }
    let instance = borrowed.instance().lock().unwrap();
    instance.constant_state().map(|state| state.map(OriginalConstantState))
}

/// Assigns the base Drawable configuration mask before cache insertion.
pub fn set_instance_configurations(instance: &mut DrawableInstanceHandle, configurations: u32) {
    borrow_owned_instance(instance).instance().lock().unwrap()
        .set_changing_configurations(configurations);
}

// One SDK handle owns one strong reference to its original Drawable allocation. Children and
// synchronous callback promotions retain that same allocation, never a second instance. The
// opaque API address still points to Mutex<DrawableInstance>; no client knows its storage form.
#[cfg(not(native_framework_libcore))]
type Factory = Arc<DrawableConstantState>;
type Instance = Mutex<DrawableInstance>;

/// Same original native ConstantState used by ApplicationPackageManager's
/// weak icon cache. Neither Resources nor a Drawable instance is cached here.
#[derive(Clone, Debug)]
pub struct OriginalConstantState(pub(crate) Arc<DrawableConstantState>);
/// Original weak ConstantState entry; expiration never creates a replacement state.
#[derive(Clone, Debug)]
pub struct WeakOriginalConstantState(Weak<DrawableConstantState>);
impl OriginalConstantState{
    /// Original weak cache reference to this same factory allocation.
    pub fn downgrade(&self)->WeakOriginalConstantState{WeakOriginalConstantState(Arc::downgrade(&self.0))}
    /// Configuration mask used by ResourcesImpl preload and cache invalidation.
    pub fn changing_configurations(&self) -> u32 {
        self.0.changing_configurations()
    }
    /// Original no-Resources overload, not newDrawable(the cached Resources).
    pub fn new_drawable(&self)->Result<DrawableInstanceHandle,
        native_handler_runtime::CallbackFailure>{
        let instance=DrawableInstance::from_constant_state_without_resources(self.0.clone())
            .map_err(property_failure)?;
        Ok(own_instance(instance))
    }
}
impl WeakOriginalConstantState{
    /// Original Reference.get of this same factory, with no Resources lookup.
    pub fn upgrade(&self)->Option<OriginalConstantState>{self.0.upgrade().map(OriginalConstantState)}
}

pub(crate) mod progress;
pub(crate) mod container_fade;
mod recording;
mod animated_vector;
mod outline;
mod optical;
mod wrapper;
mod adaptive;
mod layer_constructor;
mod transition;
mod scrollbar;
#[cfg(native_framework_libcore)]
pub(crate) use scrollbar::scrollbar_thumb_geometry;

pub(crate) fn own_instance(instance: DrawableInstance) -> DrawableInstanceHandle {
    let instance = super::model::share_instance(instance);
    progress::bind_children(&instance);
    from_instance(instance)
}

pub(super) fn from_instance(instance: Arc<Instance>) -> DrawableInstanceHandle {
    #[cfg(native_framework_libcore)]
    {
        DrawableInstanceHandle { instance, serialized: std::marker::PhantomData }
    }
    #[cfg(not(native_framework_libcore))]
    unsafe {
        DrawableInstanceHandle::from_native_handle(
            NonNull::new_unchecked(Arc::into_raw(instance).cast_mut().cast()),
        )
    }
}

pub(super) fn retain_instance(handle: &DrawableInstanceHandle) -> Arc<Instance> {
    #[cfg(native_framework_libcore)]
    {
        Arc::clone(&handle.instance)
    }
    #[cfg(not(native_framework_libcore))]
    unsafe {
        let ptr = handle.as_native_handle().cast::<Instance>();
        Arc::increment_strong_count(ptr);
        Arc::from_raw(ptr)
    }
}

pub(crate) fn borrow_owned_instance(instance: &DrawableInstanceHandle) -> DrawableBorrow<'_> {
    #[cfg(native_framework_libcore)]
    {
        DrawableBorrow { handle: Arc::as_ptr(&instance.instance), lease: std::marker::PhantomData }
    }
    #[cfg(not(native_framework_libcore))]
    unsafe {
        borrow_instance(instance.as_native_handle())
    }
}

/// Issues the canonical Drawable API reference for the SAME retained instance.
/// The original owner retains its allocation; no Drawable state or issuer is copied.
/// # Safety
/// handle is a live non-null instance allocated by this Drawable owner, used on
/// its original serialized graphics caller. Retain its complete object and
/// declaring/source lease through issuance, use and foreign release RETURN.
pub unsafe fn sdk_reference_for_instance(handle:*const c_void)->native_application_abi::Reference{
    Arc::increment_strong_count(handle.cast::<Instance>());
    let instance = Arc::from_raw(handle.cast::<Instance>());
    super::sdk::reference_from_retained(instance)
}

/// The same live child retained by its original parent, not a new SDK-owned instance.
/// Its local lease covers a synchronous operation even if a reentrant parent callback
/// replaces or drops the parent's child field.
pub struct DrawableChild {
    object: Arc<Instance>,
    thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl DrawableChild {
    /// Retains this same existing child through the shared Framework owner representation.
    pub(crate) fn into_drawable_reference(self) -> super::sdk::DrawableReference {
        Arc::new(Mutex::new(from_instance(self.object)))
    }

    /// Issues the standard Drawable API reference for this same retained child allocation.
    /// It neither reconstructs the child nor changes its parent callback or owner.
    pub fn sdk_reference(&self) -> native_application_abi::Reference {
        super::sdk::reference_from_retained(self.object.clone())
    }
    /// Borrows the original child allocation for no longer than this actual child lease.
    pub fn borrowed(&self) -> DrawableBorrow<'_> {
        DrawableBorrow { handle: Arc::as_ptr(&self.object), lease: std::marker::PhantomData }
    }
}

/// Synchronous same-platform view of one retained unique Drawable. This is not a new
/// instance, APP layout, cross-thread capability, or permanently locked model borrow.
pub struct DrawableBorrow<'a> {
    handle: *const Instance,
    lease: std::marker::PhantomData<&'a DrawableInstance>,
}

/// Borrows this owner's actual instance without moving or copying its unique allocation.
/// # Safety
/// handle belongs to the current platform owner. The caller retains its real object/image
/// lease for 'a, confines access to its owning consumer thread, and drops View field guards
/// before methods that synchronously invoke the original weak callback.
pub unsafe fn borrow_instance<'a>(handle: *const c_void) -> DrawableBorrow<'a> {
    DrawableBorrow { handle: handle.cast(), lease: std::marker::PhantomData }
}

/// Original ColorDrawable(int), with its own Paint and no invented Resources dependency.
/// The returned SDK owns one unique instance in this same resident Framework owner.
#[allow(clippy::result_large_err)]
pub fn new_color_instance(color: u32)
    -> Result<DrawableInstanceHandle, native_handler_runtime::CallbackFailure> {
    let instance = DrawableInstance::new_color_without_resources(color).map_err(property_failure)?;
    Ok(own_instance(instance))
}

#[cfg(native_framework_libcore)]
pub(crate) fn new_action_bar_background(
    owner: Weak<crate::native_toolbar::action_bar_container::ActionBarContainer>,
) -> Result<DrawableInstanceHandle, native_handler_runtime::CallbackFailure> {
    DrawableInstance::new_action_bar_background(owner).map(own_instance).map_err(property_failure)
}

/// Original InsetDrawable(Drawable, left, top, right, bottom) with the same child instance.
/// # Safety
/// The child and its original graphics owner live on the same serialized caller.
pub unsafe fn new_inset_instance(child: &DrawableInstanceHandle,
    edges: [i32; 4]) -> Result<DrawableInstanceHandle,
        native_handler_runtime::CallbackFailure> {
    let instance = DrawableInstance::new_inset_without_resources(edges).map_err(property_failure)?;
    let drawable = own_instance(instance);
    let child = retain_instance(child);
    borrow_owned_instance(&drawable).set_wrapped_drawable(Some(child))?;
    Ok(drawable)
}

/// Original LayerDrawable(Drawable[]) with existing live child instances in array order.
/// # Safety
/// All children and their original graphics owner live on the same serialized caller.
pub unsafe fn new_layer_instance(children: &[&DrawableInstanceHandle])
    -> Result<DrawableInstanceHandle, native_handler_runtime::CallbackFailure> {
    let instance = DrawableInstance::new_layer_without_resources(false).map_err(property_failure)?;
    let drawable = own_instance(instance);
    let mut layers = Vec::new();
    layers.try_reserve_exact(children.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    layers.extend(children.iter().map(|child| Some(retain_instance(child))));
    borrow_owned_instance(&drawable).construct_layers(layers)?;
    Ok(drawable)
}

impl DrawableBorrow<'_> {
    pub(crate) fn is_nine_patch(&self) -> bool {
        use super::model::DrawableKind;
        let drawable = self.instance().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &drawable.constant.kind {
            DrawableKind::NinePatch(_) => true,
            DrawableKind::NativeImage(state) => state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_patch,
            _ => false,
        }
    }

    /// Same live child of LayerDrawable.getDrawable, under a temporary retained original lease.
    pub fn layer_drawable_at(&self, index: usize) -> Option<DrawableChild> {
        let state = match &self.instance().lock().unwrap().constant.kind {
            super::model::DrawableKind::Layer(state) => state.clone(),
            _ => return None,
        };
        let drawable = state.lock().unwrap().children.get(index)?.drawable.clone()?;
        Some(DrawableChild { object: drawable, thread: std::marker::PhantomData })
    }

    /// Same live child of this InsetDrawable's inherited getDrawable.
    pub fn inset_drawable(&self) -> Option<DrawableChild> {
        let state = self.wrapper_state()?;
        if !matches!(state.lock().unwrap().kind, super::model::WrapperKind::Inset(_)) { return None; }
        self.plain_child()
    }
}

/// Original ScrollBarDrawable constructor on this owner's standard Drawable allocation.
/// Its mutable children and parameters belong only to this instance; ConstantState is null.
pub fn new_scrollbar_instance()
    -> Result<DrawableInstanceHandle, native_handler_runtime::CallbackFailure> {
    let instance = DrawableInstance::new_scrollbar().map_err(property_failure)?;
    Ok(own_instance(instance))
}

/// Original ImageDecoder's final BitmapDrawable/NinePatchDrawable constructor.
/// It runs before that decoder/source closes, with the SAME decoded Bitmap.
pub fn decoded_image_for_resources(bitmap:Arc<crate::native_bitmap::Bitmap>,padding:Option<[i32;4]>,
    resources:native_framework_resources::ResourceAssets,colors:super::DrawableResources)
    ->Result<DrawableInstanceHandle,native_handler_runtime::CallbackFailure> {
    let state=super::model::decoded_image::State::new(bitmap,padding).map_err(property_failure)?;
    let constant=Arc::new(super::inflate::simple_constant(super::model::DrawableKind::NativeImage(
        Arc::new(Mutex::new(state))),-1,-1));
    let authority=Arc::new(DrawableResourceAuthority::for_platform_resources(resources,colors));
    let instance=DrawableInstance::from_constant_state(constant,authority,0).map_err(property_failure)?;
    Ok(own_instance(instance))
}

/// Original BitmapDrawable(Resources,Bitmap): same nullable Bitmap, fresh
/// BitmapState/Paint, then the supplied Resources' current density.
/// # Safety
/// Resources is its paired retained SDK view (null argument means no Resources,
/// whereas a present view with null handle is the original system Resources).
pub unsafe fn bitmap_instance(resources:Option<&native_resources_read_abi::ResourcesSdkView>,
    bitmap:Option<Arc<crate::native_bitmap::Bitmap>>)
    ->Result<DrawableInstanceHandle,native_handler_runtime::CallbackFailure>{
    let resources = resources.cloned().map(native_system_resources_client::Resources::from_sdk_view);
    bitmap_instance_for_resources(resources.as_ref(), bitmap)
}

/// Same BitmapDrawable(Resources, Bitmap) constructor for callers inside Framework.
pub fn bitmap_instance_for_resources(resources: Option<&native_system_resources_client::Resources>,
    bitmap: Option<Arc<crate::native_bitmap::Bitmap>>)
    -> Result<DrawableInstanceHandle, native_handler_runtime::CallbackFailure> {
    let state=super::model::decoded_image::State::bitmap(bitmap).map_err(property_failure)?;
    let constant=Arc::new(super::inflate::simple_constant(super::model::DrawableKind::NativeImage(
        Arc::new(Mutex::new(state))),-1,-1));
    let density=match resources{
        Some(resources)=>Some(resources.display_metrics()?.density_dpi()),
        None=>None,
    };
    let instance=DrawableInstance::from_constant_state_with_target_density(constant,density).map_err(property_failure)?;
    Ok(own_instance(instance))
}

pub(crate) fn property_failure(error: super::DrawableError) -> native_handler_runtime::CallbackFailure {
    match error {
        super::DrawableError::Parser(original) | super::DrawableError::Original(original) => original,
        super::DrawableError::Resource(native_framework_resources::PackageResourcesError::Original {
            failure, .. }) => failure,
        error => native_handler_runtime::CallbackFailure::new(error),
    }
}

// The original owned CallbackFailure/Throwable must not be boxed or flattened for this lint.
#[allow(clippy::result_large_err)]
impl DrawableBorrow<'_> {
    pub(crate) fn is_auto_mirrored(&self) -> bool {
        use super::model::DrawableKind;
        match &self.instance().lock().unwrap().constant.kind {
            DrawableKind::NativeVector(state) => state.lock().unwrap().as_ref()
                .is_some_and(|state| state.properties.auto_mirrored),
            DrawableKind::LiveContainer(state) => state.lock().unwrap().auto_mirrored,
            DrawableKind::Layer(state) | DrawableKind::Ripple(state) => state.lock().unwrap().auto_mirrored,
            DrawableKind::LiveAdaptive(state) => state.lock().unwrap()._auto_mirrored,
            DrawableKind::NativeImage(state) => state.lock().unwrap().auto_mirrored,
            _ => false,
        }
    }

    /// Same actual BitmapDrawable class's nullable mBitmap field. Other
    /// classes do not masquerade as a BitmapDrawable through a rendered image.
    pub(crate) fn animation_drawable_frames(&self) -> Result<Option<Vec<(DrawableInstanceHandle, u32)>>, super::DrawableError> {
        let (frames, authority) = {
            let instance = self.instance().lock().unwrap();
            let super::model::DrawableKind::AnimationList { frames, .. } = &instance.constant.kind else {
                return Ok(None);
            };
            (frames.clone(), instance.authority.clone())
        };
        frames.into_iter().map(|(frame, duration)| {
            let instance = match &authority {
                Some(authority) => DrawableInstance::from_constant_state(frame, authority.clone(), 0)?,
                None => DrawableInstance::from_constant_state_without_resources(frame)?,
            };
            Ok((own_instance(instance), duration))
        }).collect::<Result<Vec<_>, _>>().map(Some)
    }

    /// The original BitmapDrawable bitmap, shared with its constant state.
    pub fn bitmap_drawable_bitmap(&self)->Option<Arc<crate::native_bitmap::Bitmap>>{
        match &self.instance().lock().unwrap().constant.kind{
            super::model::DrawableKind::NativeImage(state)=>{
                let state=state.lock().unwrap();
                if !state.is_patch{state.bitmap.clone()}else{None}
            },_=>None,
        }
    }
    /// Original BitmapDrawable.setTargetDensity(int). Compare the raw argument
    /// before mapping zero to 160; width and height publish in original order.
    pub fn set_bitmap_target_density(&self,density:i32)->Result<(),native_handler_runtime::CallbackFailure>{
        let bitmap={
            let instance=self.instance().lock().unwrap();
            let super::model::DrawableKind::NativeImage(state)=&instance.constant.kind else{
                return Err(property_failure(super::DrawableError::Invalid(
                    "setTargetDensity receiver is not the original BitmapDrawable".to_owned())));
            };
            let state=state.lock().unwrap();
            if state.is_patch{return Err(property_failure(super::DrawableError::Invalid(
                "setTargetDensity receiver is not the original BitmapDrawable".to_owned())));}
            state.bitmap.clone()
        };
        let target=if density==0{160}else{density};
        {
            let mut instance=self.instance().lock().unwrap();
            let local=instance.image_local.as_mut().expect("BitmapDrawable instance fields");
            if local.density==density{return Ok(());}
            local.density=target;
        }
        if let Some(bitmap)=bitmap{
            let width=bitmap.scaled_width(target)?;
            self.instance().lock().unwrap().image_local.as_mut().unwrap().width=width;
            let height=bitmap.scaled_height(target)?;
            self.instance().lock().unwrap().image_local.as_mut().unwrap().height=height;
        }
        self.invalidate_self()
    }
    /// Original native concrete getConstantState for the actual PM cache source.
    /// Declaring APP ConstantState requires its own actual weak capability;
    /// an unpaired positive one is not silently turned into a cache miss.
    pub fn original_constant_state(&self)->Result<Option<OriginalConstantState>,native_handler_runtime::CallbackFailure>{
        if self.is_adaptive(){return self.adaptive_constant_state();}
        if let Some(class)=self.application_class().filter(|class|
            class.operations().get_constant_state.is_some()||self.is_declared_base()||self.is_plain_wrapper()){
            drop(class);
            if self.declared_constant_state()?.is_none(){return Ok(None);}
            return Err(property_failure(super::DrawableError::Invalid(
                "declaring-class ConstantState weak cache capability is not paired".to_owned())));
        }
        if self.wrapper_state().is_some(){return self.wrapper_constant_state();}
        self.instance().lock().unwrap().constant_state().map(|value|value.map(OriginalConstantState))
            .map_err(property_failure)
    }
    pub(crate) fn application_class(&self)->Option<Arc<super::application_class::ApplicationClass>>{
        self.instance().lock().unwrap().application_class.clone()
    }
    pub(super) fn is_declared_base(&self)->bool{
        matches!(self.instance().lock().unwrap().constant.kind,super::model::DrawableKind::DeclaredBase)
    }
    pub(crate) fn is_native_vector(&self) -> bool {
        matches!(self.instance().lock().unwrap().constant.kind, super::model::DrawableKind::NativeVector(_))
    }
    /// Original reached BitmapDrawable/NinePatchDrawable setAlpha. The original
    /// int is passed to Paint intact, including its fast-path predicate before
    /// lazy Paint creation; callbacks run after the actual field guard ends.
    pub fn set_alpha(&self,alpha:i32)->Result<(),native_handler_runtime::CallbackFailure>{
        #[cfg(native_framework_libcore)]
        if matches!(self.instance().lock().unwrap().constant.kind, super::model::DrawableKind::ActionBarBackground(_)) {
            return Ok(());
        }
        if self.is_scrollbar(){return self.scrollbar_set_alpha(alpha);}
        if self.is_adaptive(){return self.adaptive_set_alpha(alpha);}
        if let Some(class)=self.application_class(){if class.operations().set_alpha.is_some(){
            return class.set_alpha(self.handle.cast(),alpha);}}
        let local=self.instance().lock().unwrap().container_local.clone();
        if local.is_some(){return self.container_set_alpha(alpha);}
        let kind=self.instance().lock().unwrap().constant.kind.clone();
        if let super::model::DrawableKind::Layer(state)|super::model::DrawableKind::Ripple(state)=kind{
            let count=state.lock().unwrap().children.len();
            for index in 0..count{let child=state.lock().unwrap().children[index].drawable.clone();
                if let Some(child)=child{unsafe{borrow_instance(Arc::as_ptr(&child).cast())}.set_alpha(alpha)?;}}
            return Ok(());
        }
        if self.is_wrapper(){
            if let Some(child)=self.plain_child(){child.borrowed().set_alpha(alpha)?;}
            return Ok(());
        }
        let callback={
            let mut instance=self.instance().lock().unwrap();
            let changed=if let super::model::DrawableKind::NativeImage(state)=&instance.constant.kind{
                let patch=state.lock().unwrap().is_patch;
                instance.image_local.as_mut().expect("decoded class local fields").set_alpha(alpha,patch)
                    .map_err(property_failure)?
            }else if (0..=255).contains(&alpha){instance.set_alpha(alpha as u8).map_err(property_failure)?}
            else{return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,"this non-image Drawable's full int-alpha override is not paired")));};
            if changed{instance.background_callback()}else{None}
        };
        if let Some(callback)=callback{unsafe{callback.invalidate(self.handle.cast())?;}}
        Ok(())
    }
    /// Original reached image setDither; Color/Vector/base inherit the real
    /// no-op. No arbitrary numeric-FD/resource or other Drawable is substituted.
    pub fn set_dither(&self,dither:bool)->Result<(),native_handler_runtime::CallbackFailure>{
        if self.is_adaptive(){for index in 0..3{if let Some(child)=self.adaptive_child(index){child.borrowed().set_dither(dither)?;}}return Ok(());}
        let kind=self.instance().lock().unwrap().constant.kind.clone();
        #[cfg(native_framework_libcore)]
        if matches!(kind, super::model::DrawableKind::ActionBarBackground(_)) { return Ok(()); }
        if let super::model::DrawableKind::LiveContainer(state)=&kind{
            let changed={let mut state=state.lock().unwrap();let changed=state.dither!=dither;if changed{state.dither=dither;}changed};
            if changed{if let Some(child)=self.container_current()?{unsafe{borrow_instance(Arc::as_ptr(&child).cast())}.set_dither(dither)?;}}return Ok(());
        }
        if let super::model::DrawableKind::Layer(state)|super::model::DrawableKind::Ripple(state)=kind{
            let count=state.lock().unwrap().children.len();
            for index in 0..count{let child=state.lock().unwrap().children[index].drawable.clone();
                if let Some(child)=child{unsafe{borrow_instance(Arc::as_ptr(&child).cast())}.set_dither(dither)?;}}return Ok(());
        }
        let callback={
            let mut instance=self.instance().lock().unwrap();
            let changed=match &instance.constant.kind{
                super::model::DrawableKind::NativeImage(_)=>instance.image_local.as_mut()
                    .expect("decoded class local fields").set_dither(dither).map_err(property_failure)?,
                super::model::DrawableKind::Gradient(state)=>{
                    let changed=state.lock().unwrap().dither!=dither;
                    instance.set_dither(dither).map_err(property_failure)?;changed
                },
                super::model::DrawableKind::DeclaredBase|super::model::DrawableKind::ScrollBar|super::model::DrawableKind::Color(_)|super::model::DrawableKind::ColorStateList(_)
                    |super::model::DrawableKind::NativeVector(_)|super::model::DrawableKind::Wrapper{..}
                    |super::model::DrawableKind::NativeAnimatedVector(_)=>false,
                _=>return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,"this composite Drawable setDither is outside the selected image receiver"))),
            };
            if changed{instance.background_callback()}else{None}
        };
        if let Some(callback)=callback{unsafe{callback.invalidate(self.handle.cast())?;}}
        Ok(())
    }
    /// Actual ColorDrawable class facet and its current mUseColor. None is
    /// declaration metadata, not a successful ColorDrawable call on another class.
    pub fn color_drawable_color(&self) -> Option<u32> {
        let state = match &self.instance().lock().unwrap().constant.kind {
            super::model::DrawableKind::Color(state) => state.clone(), _ => return None,
        };
        let value = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).use_color;
        Some(value)
    }
    /// Original ColorDrawable.setColor, committing before invalidateSelf and
    /// invoking the real weak parent/View callback outside this same data guard.
    pub fn set_color(&self, color: u32) -> Result<(), native_handler_runtime::CallbackFailure> {
        let callback = {
            let mut instance = self.instance().lock().unwrap();
            let changed = instance.set_color(color).map_err(property_failure)?;
            if changed { instance.background_callback() } else { None }
        };
        if let Some(callback) = callback { unsafe { callback.invalidate(self.handle.cast())?; } }
        Ok(())
    }
    fn instance(&self) -> &Instance {
        // SAFETY: Only borrow_instance constructs this owner-specific retained view.
        unsafe { &*self.handle }
    }
    /// Queries this same subclass's actual stateful source.
    pub fn is_stateful(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        if self.is_scrollbar(){return self.scrollbar_stateful();}
        if self.is_adaptive(){return self.adaptive_stateful();}
        if let Some(class)=self.application_class(){if class.operations().is_stateful.is_some()||self.is_declared_base(){
            return class.is_stateful(self.handle.cast());}}
        if self.is_wrapper(){return self.plain_child().map_or(Ok(false),|child|child.borrowed().is_stateful());}
        self.instance().lock().unwrap().is_stateful().map_err(property_failure)
    }
    /// Queries this same subclass's original focus-state specification.
    pub fn has_focus_state_specified(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let container_local=self.instance().lock().unwrap().container_local.clone();
        if let Some(local)=container_local{
            let state=self.instance().lock().unwrap().selector_state();
            let state_list=matches!(state.lock().unwrap().selection,super::model::container::ContainerSelection::StateList(_));
            if state_list{let result=self.instance().lock().unwrap().has_focus_state_specified();return result.map_err(property_failure);}
            let last=local.lock().unwrap().last.clone();let child=match last{Some(last)=>Some(last),None=>local.lock().unwrap().current.clone()};
            return match child{Some(child)=>unsafe{borrow_instance(Arc::as_ptr(&child).cast())}.has_focus_state_specified(),None=>Ok(false)};
        }
        if self.is_scrollbar(){return Ok(false);}
        if self.is_adaptive(){return self.adaptive_focus_state();}
        if self.is_wrapper(){return self.plain_child().map_or(Ok(false),|child|child.borrowed().has_focus_state_specified());}
        if self.is_declared_base(){return Ok(false);}
        self.instance().lock().unwrap().has_focus_state_specified().map_err(property_failure)
    }
    /// Reads original padding into the caller's reusable rectangle.
    pub fn get_padding(&self, padding: &mut super::Insets)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if self.is_adaptive(){*padding=super::Insets::default();return Ok(false);}
        if self.is_wrapper(){return self.wrapper_padding(padding);}
        if let Some(result)=self.layer_padding_borrowed(padding)?{return Ok(result);}
        self.instance().lock().unwrap().get_padding(padding).map_err(property_failure)
    }
    /// Reads the real intrinsic-width minimum, not a background metadata size.
    pub fn minimum_width(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        if self.is_adaptive(){return self.adaptive_intrinsic(true).map(|value|value.max(0));}
        if let Some(class)=self.application_class(){if class.operations().minimum_width.is_some()||!self.is_plain_wrapper(){
            return class.minimum(self.handle.cast(),true);}}
        if self.is_wrapper(){return self.intrinsic_width().map(|value|value.max(0));}
        if let Some(value)=self.layer_intrinsic_borrowed(true)?{return Ok(value.max(0));}
        self.instance().lock().unwrap().minimum_width().map_err(property_failure)
    }
    /// Reads the real intrinsic-height minimum.
    pub fn minimum_height(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        if self.is_adaptive(){return self.adaptive_intrinsic(false).map(|value|value.max(0));}
        if let Some(class)=self.application_class(){if class.operations().minimum_height.is_some()||!self.is_plain_wrapper(){
            return class.minimum(self.handle.cast(),false);}}
        if self.is_wrapper(){return self.intrinsic_height().map(|value|value.max(0));}
        if let Some(value)=self.layer_intrinsic_borrowed(false)?{return Ok(value.max(0));}
        self.instance().lock().unwrap().minimum_height().map_err(property_failure)
    }
    /// Reads the original selected subclass opacity and the actual retained Paint state.
    pub fn opacity(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        #[cfg(native_framework_libcore)]
        use super::model::DrawableKind;
        #[cfg(native_framework_libcore)]
        let action_bar = {
            let instance = self.instance().lock().unwrap();
            match &instance.constant.kind {
                DrawableKind::ScrollBar | DrawableKind::LiveAdaptive(_) => return Ok(-3),
                DrawableKind::ActionBarBackground(owner) => Some(owner.clone()),
                _ => None,
            }
        };
        #[cfg(native_framework_libcore)]
        if let Some(owner) = action_bar {
            return owner.upgrade().map_or(Ok(0), |owner| owner.background_opacity());
        }
        #[cfg(not(native_framework_libcore))]
        if self.is_scrollbar() || self.is_adaptive() { return Ok(-3); }
        if let Some(class)=self.application_class(){if class.operations().get_opacity.is_some(){
            return class.opacity(self.handle.cast());}}
        if self.is_plain_wrapper(){return self.plain_child().map_or(Ok(-2),|child|child.borrowed().opacity());}
        if let Some(result) = self.composite_opacity() { return result; }
        self.instance().lock().unwrap().opacity().map_err(property_failure)
    }
    /// The concrete receiver's original getDirtyBounds dispatch, including
    /// Ripple's override. View copies these same four coordinates immediately.
    pub fn dirty_bounds(&self) -> Result<super::Rect, native_handler_runtime::CallbackFailure> {
        let result = { self.instance().lock().unwrap().dirty_bounds() };
        result.map_err(property_failure)
    }
    /// Sets the original weak callback; no field guard spans an external callback or root drop.
    pub fn set_callback(&self, callback: Option<Arc<dyn super::BackgroundDrawableCallback>>) {
        {
            // The temporary strong clone cannot be the last callback root under this guard.
            self.instance().lock().unwrap().set_background_callback(callback.as_ref());
        }
        drop(callback);
    }
    /// Applies resolved LTR/RTL to the original base field and subclass on-change result.
    pub fn set_layout_direction(&self, rtl: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if let Some(result) = self.composite_set_layout(rtl) { return result; }
        self.instance().lock().unwrap().background_set_layout_rtl(rtl).map_err(property_failure)
    }
    /// Reads the direction actually stored on this same Drawable, after its setter.
    pub fn get_layout_direction(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        Ok(self.instance().lock().unwrap().layout_rtl)
    }
    /// Original Drawable.setHotspotBounds on the current drawable owner.
    pub(crate) fn set_hotspot_bounds(&self, bounds: super::Rect)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.instance().lock().unwrap().set_hotspot_bounds(bounds).map_err(property_failure)
    }
    /// Original getState returns the same nullable int[] object, not state values.
    pub fn state(&self) -> Option<crate::native_state_set::DrawableState> {
        self.instance().lock().unwrap().state.clone()
    }
    /// Preserves the nullable same original int[], commits state/Paint/filter
    /// changes, then invokes invalidateSelf at its original
    /// point outside the data guard, so View can re-enter getDirtyBounds on this same object.
    pub fn set_state(&self, state: Option<crate::native_state_set::DrawableState>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if let Some(class)=self.application_class().filter(|class|class.operations().on_state_change.is_some()||self.is_declared_base()){
            let previous={
                let mut instance=self.instance().lock().unwrap();
                if instance.has_state(state.as_ref()){return Ok(false);}
                std::mem::replace(&mut instance.state,state.clone())
            };
            drop(previous);
            return class.state(self.handle.cast(),state);
        }
        if self.is_scrollbar(){return self.scrollbar_set_state(state);}
        if let Some(result) = self.composite_set_state(state.clone()) { return result; }
        let (changed, callback) = {
            let mut instance = self.instance().lock().unwrap();
            let (changed, invalidate) = instance.background_set_state(state).map_err(property_failure)?;
            (changed, if invalidate { instance.background_callback() } else { None })
        };
        if let Some(callback) = callback { unsafe { callback.invalidate(self.handle.cast())?; } }
        Ok(changed)
    }
    /// Original base visibility change, including synchronous invalidate after assignment.
    /// restart has no effect for the selected non-animating background classes.
    pub fn set_visible(&self, visible: bool, restart: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        if let Some(result) = self.composite_set_visible(visible, restart) { return result; }
        let (changed, callback) = {
            let mut instance = self.instance().lock().unwrap();
            let changed = instance.background_set_visible(visible).map_err(property_failure)?;
            (changed, if changed { instance.background_callback() } else { None })
        };
        if let Some(callback) = callback { unsafe { callback.invalidate(self.handle.cast())?; } }
        Ok(changed)
    }
    /// Retains the exact ColorStateList object and updates the original filter before callback.
    pub fn set_tint_list(&self, tint: Option<native_color_state_list_client::ColorStateList>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.apply_tint_list(tint, false)
    }

    pub(crate) fn set_tint_list_super(&self, tint: Option<native_color_state_list_client::ColorStateList>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.apply_tint_list(tint, true)
    }

    fn apply_tint_list(&self, tint: Option<native_color_state_list_client::ColorStateList>, call_super: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if let Some(class) = self.application_class() {
            if !call_super {
                if let Some(result) = class.set_tint_list(self.handle.cast(), tint.as_ref()) {
                    return result;
                }
            }
            class.ensure_current_owner()?;
        }
        if self.is_scrollbar(){return Ok(());}
        if self.is_plain_wrapper(){if let Some(child)=self.plain_child(){child.borrowed().set_tint_list(tint)?;}return Ok(());}
        if self.is_declared_base(){return Ok(());}
        if let Some(result) = self.composite_set_tint(tint.clone()) { return result; }
        let callback = {
            let mut instance = self.instance().lock().unwrap();
            instance.background_set_tint(tint).map_err(property_failure)?;
            instance.background_callback()
        };
        if let Some(callback) = callback { unsafe { callback.invalidate(self.handle.cast())?; } }
        Ok(())
    }
    /// Applies the original nullable mode to the SAME Drawable allocation.
    /// Null clears filters; an annotation is not a new rejection guard.
    pub fn set_tint_blend_mode(&self, mode: Option<i32>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.apply_tint_blend_mode(mode, false)
    }

    pub(crate) fn apply_tint_blend_mode(&self, mode: Option<i32>, call_super: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if let Some(class) = self.application_class() {
            if let Some(method) = class.operations().set_tint_blend_mode.filter(|_| !call_super) {
                return class.set_tint_mode(self.handle.cast(), method, mode);
            }
            class.ensure_current_owner()?;
        }
        if self.is_declared_base() {
            // BlendMode 0..=17 are exactly the original PorterDuff equivalents.
            let legacy = mode.filter(|mode| (0..=17).contains(mode)).unwrap_or(DEFAULT_TINT_MODE);
            return self.forward_tint_mode(BASE_SET_BLEND_MODE_INVOKED, || self.set_tint_mode(Some(legacy), false));
        }
        if self.is_scrollbar(){return Ok(());}
        if self.is_plain_wrapper(){if let Some(child)=self.plain_child(){child.borrowed().set_tint_blend_mode(mode)?;}return Ok(());}
        if let Some(result) = self.composite_set_tint_mode(mode) { return result; }
        let callback = {
            let mut instance = self.instance().lock().unwrap();
            instance.background_set_tint_mode(mode).map_err(property_failure)?;
            instance.background_callback()
        };
        if let Some(callback) = callback { unsafe { callback.invalidate(self.handle.cast())?; } }
        Ok(())
    }

    pub(crate) fn set_tint_mode(&self, mode: Option<i32>, call_super: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if let Some(class) = self.application_class() {
            if let Some(method) = class.operations().set_tint_mode.filter(|_| !call_super) {
                return class.set_tint_mode(self.handle.cast(), method, mode);
            }
            class.ensure_current_owner()?;
        }
        self.forward_tint_mode(BASE_SET_TINT_MODE_INVOKED, || {
            self.set_tint_blend_mode(Some(mode.unwrap_or(DEFAULT_TINT_MODE)))
        })
    }

    fn forward_tint_mode(&self, flag: u8, forward: impl FnOnce() -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        {
            let mut instance = self.instance().lock().unwrap();
            if instance.tint_mode_calls & flag != 0 { return Ok(()); }
            instance.tint_mode_calls |= flag;
        }
        // The original superclass clears its own guard only on normal return.
        forward()?;
        self.instance().lock().unwrap().tint_mode_calls &= !flag;
        Ok(())
    }
    /// Original selected non-animating subclasses inherit Drawable's empty jump body.
    pub fn jump_to_current_state(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        if let Some(result) = self.composite_jump() { return result; }
        self.instance().lock().unwrap().background_jump_to_current_state().map_err(property_failure)
    }
    /// Original intrinsic width, including the selected subclasses' -1 sentinel.
    pub fn intrinsic_width(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        if self.is_adaptive(){return self.adaptive_intrinsic(true);}
        if let Some(class)=self.application_class(){if class.operations().intrinsic_width.is_some()||self.is_declared_base(){
            return class.intrinsic(self.handle.cast(),true);}}
        if self.is_wrapper(){return self.wrapper_intrinsic(true);}
        if let Some(value)=self.layer_intrinsic_borrowed(true)?{return Ok(value);}
        self.instance().lock().unwrap().intrinsic_width().map_err(property_failure)
    }
    /// Original intrinsic height.
    pub fn intrinsic_height(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        if self.is_adaptive(){return self.adaptive_intrinsic(false);}
        if let Some(class)=self.application_class(){if class.operations().intrinsic_height.is_some()||self.is_declared_base(){
            return class.intrinsic(self.handle.cast(),false);}}
        if self.is_wrapper(){return self.wrapper_intrinsic(false);}
        if let Some(value)=self.layer_intrinsic_borrowed(false)?{return Ok(value);}
        self.instance().lock().unwrap().intrinsic_height().map_err(property_failure)
    }
    /// Original built-in projection overrides and actual Drawable inheritance.
    /// Wrappers/containers do not forward this property to their child.
    pub fn is_projected(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        use super::model::DrawableKind;
        if let Some(class) = self.application_class() {
            if let Some(result) = class.projected(self.handle.cast()) { return result; }
            // The paired class table explicitly declares no override. Continue
            // on this SAME allocation's real superclass, not a blanket false.
        }
        let kind = self.instance().lock().unwrap().constant.kind.clone();
        match kind {
            DrawableKind::Layer(state) => {
                // The original count bounds the loop. Capture each SAME child
                // and release the state guard before
                // recursive virtual dispatch or failure retirement.
                let count = state.lock().unwrap().children.len();
                for index in 0..count {
                    let child = state.lock().unwrap().children[index].drawable.clone();
                    if let Some(child) = child {
                        if Self::child_is_projected(child)? { return Ok(true); }
                    }
                }
                Ok(false)
            }
            DrawableKind::LiveAdaptive(state) => {
                for index in 0..3 {
                    let child = state.lock().unwrap().children[index].drawable.clone();
                    if let Some(child) = child {
                        if Self::child_is_projected(child)? { return Ok(true); }
                    }
                }
                Ok(false)
            }
            DrawableKind::Ripple(state) => {
                // Ripple overrides LayerDrawable; bounded ripples do not inspect
                // child projection, including nullable slots and the mask layer.
                if !state.lock().unwrap().children.is_empty() { return Ok(false); }
                let radius = state.lock().unwrap().ripple.as_ref()
                    .expect("completed RippleDrawable state").radius;
                let (bounds, hotspot) = {
                    let instance = self.instance().lock().unwrap();
                    // None is the original constructor's empty mHotspotBounds;
                    // onBoundsChange/setHotspotBounds already store that field.
                    (instance.bounds, instance.hotspot_bounds.unwrap_or_default())
                };
                Ok(!(radius != -1 && radius <= hotspot.width() / 2
                    && radius <= hotspot.height() / 2
                    && (bounds == hotspot || bounds.contains(hotspot))))
            }
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(_) => Ok(false),
            DrawableKind::DeclaredBase | DrawableKind::PlainWrapper | DrawableKind::ScrollBar
                | DrawableKind::NativeImage(_) | DrawableKind::NativeShape(_)
                | DrawableKind::ColorStateList(_) | DrawableKind::NativeAnimatedVector(_)
                | DrawableKind::NativeVector(_) | DrawableKind::LiveContainer(_)
                | DrawableKind::Color(_) | DrawableKind::Gradient(_) | DrawableKind::Wrapper { .. } => Ok(false),
            // Excluded legacy snapshot rows are not live built-in receivers.
            _ => Err(property_failure(super::DrawableError::Invalid(
                "this subclass isProjected receiver is not migrated".to_owned()))),
        }
    }
    fn child_is_projected(child: Arc<Instance>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let borrowed = DrawableBorrow { handle: Arc::as_ptr(&child), lease: std::marker::PhantomData };
        // The captured child's resident lifetime glue and original declaring
        // source remain valid through a recursive failure's final release.
        borrowed.is_projected()
    }
    /// DecorView's conditional ColorDrawable ConstantState.newDrawable()->mutate()->setColor
    /// suffix. Non-Color and already opaque Color objects do not allocate a replacement.
    pub fn non_translucent_color_copy(&self)
        -> Result<Option<DrawableInstanceHandle>, native_handler_runtime::CallbackFailure> {
        let selected = {
            let instance = self.instance().lock().unwrap();
            let super::model::DrawableKind::Color(state) = &instance.constant.kind else { return Ok(None) };
            let color = state.lock().unwrap_or_else(|p| p.into_inner()).use_color;
            if color >> 24 == 255 { return Ok(None); }
            (instance.constant.clone(), color)
        };
        // Constructors/Paint calls and temporary-factory destruction never hold the source
        // instance field guard. The original null-Resources overload shares then mutates.
        let mut copy = DrawableInstance::color_copy_without_resources(selected.0).map_err(property_failure)?;
        copy.mutate().map_err(property_failure)?;
        copy.set_color(selected.1 | 0xff00_0000).map_err(property_failure)?;
        Ok(Some(own_instance(copy)))
    }
}

// Resources has just transferred a freshly constructed built-in instance before publication.
pub(crate) fn into_instance(handle: DrawableInstanceHandle) -> DrawableInstance {
    Arc::try_unwrap(into_shared_instance(handle))
        .expect("fresh ResourcesImpl Drawable callback has unique strong ownership")
        .into_inner().unwrap()
}

pub(crate) fn into_shared_instance(handle: DrawableInstanceHandle) -> Arc<Instance> {
    #[cfg(native_framework_libcore)]
    {
        handle.instance
    }
    #[cfg(not(native_framework_libcore))]
    unsafe {
        Arc::from_raw(handle.into_native_handle().cast::<Instance>())
    }
}

#[cfg(not(native_framework_libcore))]
pub(crate) unsafe fn adopt_resource_result(handle: std::ptr::NonNull<c_void>) -> DrawableInstanceHandle {
    unsafe { DrawableInstanceHandle::from_native_handle(handle) }
}

/// Constructs ColorStateListDrawable with its real ColorStateList and distinct ColorDrawable.
///
/// # Safety
/// Color is a unique ColorStateList owner handle consumed even on failure. Source is borrowed
/// synchronously and its callbacks outlive the result; writable error storage spans capacity.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_from_color_state_list(
    color: *mut c_void,
    source: *const SystemResourceSource,
    uptime: u64,
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    let Some(color) = std::ptr::NonNull::new(color) else {
        report(error, capacity, "null ColorStateList handle");
        return std::ptr::null_mut();
    };
    let color = super::model::ColorStateList::from_native_handle(color);
    let result = (|| {
        let assets = SystemResourceAssets::from_native_source(source).map_err(|e| e.to_string())?;
        let authority = Arc::new(DrawableResourceAuthority::for_system_resources(assets));
        DrawableInstance::from_color_state_list(color, authority, uptime).map_err(|e| e.to_string())
    })();
    match result {
        Ok(instance) => own_instance(instance).into_native_handle(),
        Err(cause) => {
            report(error, capacity, &cause);
            std::ptr::null_mut()
        }
    }
}

/// Queries original DrawableContainer membership and unresolved theme dependencies in order.
///
/// # Safety
/// Instance must be retained from this image; all output storage is writable synchronously.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_instance_cache_properties(
    instance: *const c_void,
    container: *mut bool,
    can_apply_theme: *mut bool,
    error: *mut c_char,
    capacity: usize,
) -> bool {
    let instance = (*instance.cast::<Instance>()).lock().unwrap();
    *container = instance.is_drawable_container();
    match instance.can_apply_theme() {
        Ok(value) => {
            *can_apply_theme = value;
            true
        }
        Err(cause) => {
            report(error, capacity, &cause.to_string());
            false
        }
    }
}

/// Assigns the instance base mask without querying or replacing its factory.
///
/// # Safety
/// Instance must be a retained live handle from this image, borrowed for this call.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_instance_set_configurations(
    instance: *mut c_void,
    configurations: u32,
) {
    (*instance.cast::<Instance>())
        .lock()
        .unwrap()
        .set_changing_configurations(configurations);
}

/// Inflates the exact selected value after ResourcesImpl's cache lookup, without resolving ID.
/// This is not Resources.getDrawable: cache policy and final instance configuration assignment
/// belong to the calling ResourcesImpl. Unmigrated image/legacy XML owners fail explicitly.
///
/// # Safety
/// Source and value must be live C descriptors from the same original system ResourcesImpl.
/// Strings are borrowed for this call; source callbacks must outlive the resulting instance.
/// Error storage must be writable. Returned instance must be released through this owner.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_inflate_value(
    source: *const SystemResourceSource,
    value: *const SystemResourceValue,
    density_override: u16,
    uptime: u64,
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    if value.is_null() {
        report(error, capacity, "null drawable TypedValue");
        return std::ptr::null_mut();
    }
    let result = (|| {
        let assets = SystemResourceAssets::from_native_source(source).map_err(|e| e.to_string())?;
        let value = assets
            .borrow_resource_value(&*value)
            .map_err(|e| e.to_string())?;
        let authority = Arc::new(DrawableResourceAuthority::for_system_resources(assets));
        super::inflate::inflate_uncached_resolved(
            &authority,
            value,
            i32::from(density_override),
            &mut Vec::new(),
            uptime,
        )
        .map_err(|e| e.to_string())
    })();
    match result {
        Ok(instance) => own_instance(instance).into_native_handle(),
        Err(cause) => {
            report(error, capacity, &cause);
            std::ptr::null_mut()
        }
    }
}

/// Creates an independent drawable using the caller's real unthemed system Resources.
/// This entry corresponds to ConstantState.newDrawable(Resources), not resource ID lookup.
///
/// # Safety
/// Factory must be retained by this image. Source must be a live borrowed C source descriptor;
/// its callbacks must remain loaded for the resulting instance. Error storage is borrowed.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_factory_new_instance(
    factory: *const c_void,
    source: *const SystemResourceSource,
    uptime: u64,
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    if factory.is_null() {
        report(error, capacity, "null drawable factory");
        return std::ptr::null_mut();
    }
    let result = (|| {
        let assets = SystemResourceAssets::from_native_source(source).map_err(|e| e.to_string())?;
        let authority = Arc::new(DrawableResourceAuthority::for_system_resources(assets));
        DrawableInstance::from_constant_state(
            Arc::clone(&*factory.cast::<Factory>()),
            authority,
            uptime,
        )
        .map_err(|e| e.to_string())
    })();
    match result {
        Ok(instance) => own_instance(instance).into_native_handle(),
        Err(cause) => {
            report(error, capacity, &cause);
            std::ptr::null_mut()
        }
    }
}

/// Releases an independent instance and its resources through its allocating Drawable owner.
///
/// # Safety
/// Instance must be a live handle returned by this image, exclusively consumed once.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_instance_release(instance: *mut c_void) {
    // Consume the one strong reference transferred by the actual constructor/newDrawable.
    // An active original child/callback lease may keep this same object alive until return.
    drop(Arc::from_raw(instance.cast::<Instance>()));
}

#[cfg(not(native_framework_libcore))]
unsafe fn report(error: *mut c_char, capacity: usize, message: &str) {
    if error.is_null() || capacity == 0 {
        return;
    }
    let count = message.len().min(capacity - 1);
    std::ptr::copy_nonoverlapping(message.as_ptr(), error.cast(), count);
    *error.add(count) = 0;
}

/// Obtains the original instance's ConstantState, including child-future realization.
/// A null output on success means the original drawable has no ConstantState.
///
/// # Safety
/// Instance must be a live owner-allocated Mutex<DrawableInstance>, exclusively retained by
/// its caller during this call. Output and optional error storage must be writable. No Rust
/// object allocated in another image may be passed as an instance. Loader entry is separate.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_instance_constant_state(
    instance: *const c_void,
    output: *mut *mut c_void,
    error: *mut c_char,
    capacity: usize,
) -> bool {
    if instance.is_null() || output.is_null() {
        report(error, capacity, "null drawable instance or factory output");
        return false;
    }
    *output = std::ptr::null_mut();
    match (*instance.cast::<Instance>())
        .lock()
        .unwrap()
        .constant_state()
    {
        Ok(Some(state)) => {
            *output = Box::into_raw(Box::new(state)).cast();
            true
        }
        Ok(None) => true,
        Err(cause) => {
            report(error, capacity, &cause.to_string());
            false
        }
    }
}

/// Retains the same factory identity; does not copy state or instantiate a drawable.
///
/// # Safety
/// Factory must be a live owned handle returned by this image, borrowed for this call.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_factory_retain(factory: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(Arc::clone(&*factory.cast::<Factory>()))).cast()
}

/// Releases one independently owned factory handle.
///
/// # Safety
/// Factory must be a live handle returned by this image, consumed exactly once.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_factory_release(factory: *mut c_void) {
    drop(Box::from_raw(factory.cast::<Factory>()));
}

/// Reads the original factory configuration mask used by ResourcesImpl invalidation.
///
/// # Safety
/// Factory must be a live retained handle borrowed for this call.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_factory_configurations(factory: *const c_void) -> u32 {
    (*factory.cast::<Factory>()).changing_configurations()
}

/// Creates a weak factory handle without retaining the drawable or its children.
///
/// # Safety
/// Factory must be a live retained handle borrowed for this call.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_factory_downgrade(factory: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(Arc::downgrade(&*factory.cast::<Factory>()))).cast()
}

/// Upgrades a weak factory, or returns null when its original state has expired.
///
/// # Safety
/// Weak must be a live weak handle returned by this image, borrowed for this call.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_factory_upgrade(weak: *const c_void) -> *mut c_void {
    (*weak.cast::<Weak<DrawableConstantState>>())
        .upgrade()
        .map_or(std::ptr::null_mut(), |state| {
            Box::into_raw(Box::new(state)).cast()
        })
}

/// Releases one weak factory handle; never runs a newDrawable operation.
///
/// # Safety
/// Weak must be a live weak handle returned by this image, consumed exactly once.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_drawable_factory_weak_release(weak: *mut c_void) {
    drop(Box::from_raw(weak.cast::<Weak<DrawableConstantState>>()));
}
