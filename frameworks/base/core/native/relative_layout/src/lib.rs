// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original android.widget.RelativeLayout, in the Framework product.
//! Its ViewGroup, child array, parameter objects and dependency graph remain
//! this same allocation. Declared APP callbacks use the existing View class API.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_view::{ApplicationClass, ConstructorResources, DrawableReference, LayoutParamsObject,
    RelativeLayoutParams, View, ViewBinding, ViewConstructorOverrides, ViewContext, ViewGroup,
    ViewObject, ViewReference};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI32, Ordering}};
mod dependency_graph;
mod layout_params;
mod measure_specs;
mod measurement;
pub mod rules;
pub mod sdk;
pub use layout_params::LayoutParams;
mod r { include!(concat!(env!("OUT_DIR"), "/native_relative_layout_styleable.rs")); }

struct Fields {
    baseline: Option<ViewBinding>, sorted_horizontal: Option<Arc<crate::native_view::ViewArray>>,
    sorted_vertical: Option<Arc<crate::native_view::ViewArray>>,
}
/// Original RelativeLayout with its same inherited ViewGroup, mutable child
/// layout fields, dependency graph and original compatibility state.
pub struct RelativeLayout {
    group: Arc<ViewGroup>, fields: Mutex<Fields>, graph: dependency_graph::Graph,
    dirty: AtomicBool, gravity: AtomicI32, ignore_gravity: AtomicI32,
    allow_broken: AtomicBool, measure_vertical_with_padding_margin: AtomicBool,
}
struct ConstructorMethods { class: Option<Arc<ApplicationClass>> }
impl ViewConstructorOverrides for ConstructorMethods {
    fn application_class(&self) -> Option<Arc<ApplicationClass>> { self.class.clone() }
    fn is_frame_layout(&self) -> bool { false }
    unsafe fn set_background(&self, view: &Arc<View>, background: Option<DrawableReference>)
        -> Result<(), CallbackFailure> { view.set_background_drawable(background) }
    unsafe fn set_foreground_gravity(&self, view: &Arc<View>, gravity: i32)
        -> Result<(), CallbackFailure> { view.set_foreground_gravity(gravity) }
}
impl RelativeLayout {
    /// Original three-argument constructor delegates to the four-argument one.
    /// # Safety
    /// Same inflater owner, actual Context, parser and declaring code until return.
    pub unsafe fn new_styled_with_class(context: Arc<dyn ViewContext>, name: &[u16],
        resources: &ConstructorResources,
        mut parser: Option<&mut native_system_resources_client::XmlResourceParser>, source_id: u32,
        style: u32, class: Option<Arc<ApplicationClass>>) -> Result<Arc<Self>, CallbackFailure> {
        let methods = ConstructorMethods { class };
        let group = ViewGroup::new_styled_with_style_and_overrides(context.clone(), name, resources,
            parser.as_deref_mut(), source_id, [style, 0], &methods)?;
        // Original explicit field initializers execute after the superclass.
        let relative = Arc::new(Self { group, fields: Mutex::new(Fields {
            baseline: None, sorted_horizontal: None, sorted_vertical: None,
        }), graph: dependency_graph::Graph::new(), dirty: AtomicBool::new(false),
            gravity: AtomicI32::new(0x0080_0033), ignore_gravity: AtomicI32::new(0),
            allow_broken: AtomicBool::new(false),
            measure_vertical_with_padding_margin: AtomicBool::new(false) });
        let allocation: Arc<dyn ViewObject> = relative.clone();
        relative.view().bind_allocation(&allocation);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::RELATIVELAYOUT, style, 0)?,
            None => theme.obtain_styled_attributes_null_classified(&r::RELATIVELAYOUT, style, 0)?,
        };
        relative.view().save_attribute_data_for_styleable()?;
        let ignore_gravity = attributes.get_resource_id_classified(r::RELATIVELAYOUT_IGNOREGRAVITY, -1)?;
        relative.ignore_gravity.store(ignore_gravity, Ordering::Relaxed);
        let gravity = attributes.get_int(r::RELATIVELAYOUT_GRAVITY, 0x0080_0033)?;
        relative.gravity.store(gravity, Ordering::Relaxed);
        attributes.recycle_classified()?;
        // queryCompatibilityModes is a separate Context.getApplicationInfo read.
        let target = context.application_target_sdk()?;
        relative.allow_broken.store(target <= 17, Ordering::Relaxed);
        relative.measure_vertical_with_padding_margin.store(target >= 18, Ordering::Relaxed);
        Ok(relative)
    }
    /// Borrows this same RelativeLayout's actual inherited ViewGroup allocation.
    pub fn group(&self) -> &Arc<ViewGroup> { &self.group }
    /// Borrows its same original View/Context fields, without another allocation.
    pub fn view(&self) -> &Arc<View> { self.group.view() }
    fn sorted(&self, horizontal: bool) -> Result<crate::native_view::ViewArrayLease, CallbackFailure> {
        let array = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if horizontal { fields.sorted_horizontal.clone() } else { fields.sorted_vertical.clone() }
        };
        array.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()
    }
    /// Original sortChildren: vertical array allocation precedes horizontal,
    /// then clear/add graph, then vertical and horizontal dependency sorts.
    unsafe fn sort_children(&self) -> Result<(), CallbackFailure> {
        let count = self.group.child_count();
        for horizontal in [false, true] {
            let needs = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let array = if horizontal { &fields.sorted_horizontal } else { &fields.sorted_vertical };
                array.as_ref().map_or(true, |array| array.size() != count)
            };
            if needs {
                let mut replacement = Vec::new();
                replacement.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                replacement.resize_with(count, || None);
                let replacement = crate::native_view::ViewArray::new(replacement);
                let old = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    std::mem::replace(if horizontal { &mut fields.sorted_horizontal } else { &mut fields.sorted_vertical }, Some(replacement))
                };
                drop(old);
            }
        }
        self.graph.clear()?;
        for index in 0..count {
            self.group.with_child_at(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let id = child.get_id()?;
                let binding = ViewBinding::from_allocation(child);
                // A key-only Node remains if ArrayList.add failed after put.
                self.graph.add(binding, id)
            })?;
        }
        for (horizontal, filter) in [(false, rules::VERTICAL.as_slice()), (true, rules::HORIZONTAL.as_slice())] {
            let sorted = self.sorted(horizontal)?;
            let mut current_rules = Vec::new();
            for binding in self.graph.bindings() {
                let child = binding.rooted()?;
                current_rules.push(params(&child)?.relative_layout().expect("typed params checked").rules(None));
            }
            self.graph.find_roots(filter, &current_rules)?;
            let mut index = 0;
            while let Some(node) = self.graph.poll_last_root() {
                let binding = node.view().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let child = binding.rooted()?;
                let id = child.allocation()?.get_id()?;
                sorted.set(index, Some(child.allocation()?))?;
                index += 1;
                self.graph.visit_dependents(&node, id);
            }
            if index < count { return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Circular dependencies cannot exist in RelativeLayout".to_utf16_vec()))); }
        }
        Ok(())
    }
    /// Current original RelativeLayout.mGravity bits.
    pub fn gravity(&self) -> i32 { self.gravity.load(Ordering::Relaxed) }
    /// Original incoming-bit check, axis defaults and mGravity store before the
    /// same View's requestLayout; a later failure does not roll back the store.
    pub fn set_gravity(&self, mut gravity: i32) -> Result<(), CallbackFailure> {
        if self.gravity() != gravity {
            if gravity & 0x0080_0007 == 0 { gravity |= 0x0080_0003; }
            if gravity & 0x70 == 0 { gravity |= 0x30; }
            self.gravity.store(gravity, Ordering::Relaxed); self.view().request_layout()?;
        }
        Ok(())
    }
}

fn params(child: &ViewReference) -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
    let value = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let params = value.group_parameters().cloned().ok_or_else(|| cast("android.view.WindowManager$LayoutParams"))?;
    if params.relative_layout().is_none() { return Err(cast(params.class_name())); }
    Ok(params)
}
fn cast(name: &str) -> CallbackFailure { native_throwable_sdk::class_cast_message(Some(
    &format!("{name} cannot be cast to android.widget.RelativeLayout$LayoutParams").to_utf16_vec())) }

impl crate::native_view::RelativeLayoutSuperclass for RelativeLayout {
    fn relative_gravity(&self) -> i32 { self.gravity() }
    fn set_relative_gravity(&self, gravity: i32) -> Result<(), CallbackFailure> {
        self.set_gravity(gravity)
    }
    unsafe fn measure_relative_super(&self, receiver: &dyn ViewObject, width: i32, height: i32)
        -> Result<(), CallbackFailure> { self.measure_super(receiver, width, height) }
    unsafe fn layout_relative_super(&self) -> Result<(), CallbackFailure> {
        let count = self.group.child_count();
        for index in 0..count {
            self.group.with_child_at(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if child.inherited_view().visibility() != 8 {
                    let reference = child.inherited_view().reference()?;
                    let params = params(&reference)?;
                    let [left, top, right, bottom] = params.relative_layout().expect("typed params checked").position();
                    reference.layout(left, top, right, bottom)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
impl ViewObject for RelativeLayout {
    fn request_layout_override(&self, view: &View) -> Result<(), CallbackFailure> {
        view.request_layout_super()?;
        self.dirty.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.RelativeLayout")
    }
    fn should_delay_child_pressed_state_super(&self)->bool{false}
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.RelativeLayout"))
    }
    fn relative_layout_superclass(&self) -> Option<&dyn crate::native_view::RelativeLayoutSuperclass> { Some(self) }
    fn inherited_view(&self) -> Arc<View> { self.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.group.clone()) }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { Some(self) }
    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        if let Some(result) = self.view().application_class().and_then(|class| class.on_measure(self.view(), width, height)) {
            return result;
        }
        self.measure_super(self, width, height)
    }
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        if let Some(result) = self.view().application_class().and_then(|class| class.on_layout(self.view(), changed, [left, top, right, bottom])) {
            return result;
        }
        crate::native_view::RelativeLayoutSuperclass::layout_relative_super(self)
    }
    fn get_baseline(&self) -> Result<i32, CallbackFailure> {
        let baseline = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).baseline.clone();
        match baseline { Some(baseline) => baseline.rooted()?.view().get_baseline(), None => Ok(-1) }
    }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        match self.view().application_class() {
            Some(class) => unsafe { class.on_finish_inflate(self.view()).unwrap_or(Ok(())) },
            None => Ok(()),
        }
    }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> { self.group.resolve_layout_params_super() }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.group.resolve_layout_params_super_in_read(Some(read))
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> {
        unsafe { self.view().application_class().and_then(|class| class.on_set_alpha(self.view(), alpha)).unwrap_or(Ok(false)) }
    }
    fn has_transient_state(&self) -> bool { self.group.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<(), CallbackFailure> {
        self.view().invalidate_drawable_super(who)
    }
}
impl crate::native_view::ViewGroupLayout for RelativeLayout {
    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>, CallbackFailure> {
        Ok(Some(LayoutParams::new(-2, -2)))
    }
    fn on_view_added(&self, child: &Arc<dyn ViewObject>, source:Option<&crate::native_view::ViewReference>, child_source:Option<&crate::native_view::ViewReference>) -> Result<(), CallbackFailure> {
        unsafe { self.view().application_class().and_then(|class| class.on_view_added(self.view(), child,source,child_source)).unwrap_or(Ok(())) }
    }
    fn on_view_removed(&self, child: &Arc<dyn ViewObject>, source:Option<&crate::native_view::ViewReference>, child_source:Option<&crate::native_view::ViewReference>) -> Result<(), CallbackFailure> {
        unsafe { self.view().application_class().and_then(|class| class.on_view_removed(self.view(), child,source,child_source)).unwrap_or(Ok(())) }
    }
    unsafe fn generate_layout_params(&self, parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
        if let Some(result) = self.view().application_class().and_then(|class| class.generate_layout_params(self.view(), parser)) {
            return result;
        }
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(LayoutParams::new_xml(context.as_ref(), parser)?)
    }
    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool, CallbackFailure> {
        if let Some(result) = unsafe { self.view().application_class().and_then(|class| class.check_layout_params(self.view(), params.clone())) } {
            return result;
        }
        Ok(params.relative_layout().is_some())
    }
    fn copy_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
        if let Some(result) = unsafe { self.view().application_class().and_then(|class| class.copy_layout_params(self.view(), params.clone())) } {
            return result;
        }
        let preserve = View::preserve_margin_params_in_layout_param_conversion();
        let margins = if preserve {
            match params.margin_fields() { Some(margins) => crate::native_view::MarginLayoutParams::copy_of(margins),
                None => crate::native_view::MarginLayoutParams::from_base(params.base()) }
        } else { crate::native_view::MarginLayoutParams::from_base(params.base()) };
        let rules = if preserve { params.relative_layout().map(RelativeLayoutParams::copy_rules) } else { None };
        Ok(LayoutParams::with_margins(margins, rules))
    }
}
