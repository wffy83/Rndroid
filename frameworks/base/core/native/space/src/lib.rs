// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Space.java
// Copyright (C) 2011 The Android Open Source Project

//! Original final android.widget.Space, with its one inherited View.
//! Context/attributes/styles, background and field-source ownership stay in View.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use crate::native_view::{ConstructorResources, DrawingCanvas, MeasureSpec, View, ViewContext, ViewObject};
use std::sync::Arc;
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original programmatic Space constructor on the paired Context.
/// # Safety
/// Valid original Context and writable result, rooted through construction.
// API: C:android.widget.Space#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_space_sdk_new(
    context: *const crate::native_view::object_abi::ConstructorContext,
    output: *mut crate::native_view::object_abi::Object,
) -> *mut std::ffi::c_void {
    let value = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let space = Space::new(arguments.context, &ConstructorResources::framework())?;
        output.write(crate::native_view::object_owner::result(space.view().reference()?));
        Ok::<_, CallbackFailure>(())
    })();
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The original final Space allocation; it adds no state to its inherited View.
pub struct Space { view: Arc<View> }
impl Space {
    /// Original Space(Context) -> Space(Context, null).
    /// # Safety
    /// Same original constructor caller, live Context/component and resources;
    /// preserve their sources through superclass construction, failure and release RETURN.
    pub unsafe fn new(context: Arc<dyn ViewContext>, ids: &ConstructorResources) -> Result<Arc<Self>> {
        Self::new_with_attributes(context, ids, None, 0)
    }
    /// Original Space(Context, AttributeSet) -> three-argument constructor with zero style.
    /// # Safety
    /// Optional attributes are the actual live START_TAG cursor; None is the original
    /// null AttributeSet. Source is that cursor's resource ID, zero for null attributes.
    /// Retain the original Context/component through every callback and failure release.
    pub unsafe fn new_with_attributes(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        attributes: Option<&mut XmlResourceParser>, source: u32) -> Result<Arc<Self>> {
        Self::new_with_style(context, ids, attributes, source, 0)
    }
    /// Original Space(Context, AttributeSet, defStyleAttr) -> four-argument constructor.
    /// # Safety
    /// Same serialized constructor, actual Context/nullable cursor and component/source
    /// through superclass callbacks and final failure release; style keeps its Java int bits.
    pub unsafe fn new_with_style(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        attributes: Option<&mut XmlResourceParser>, source: u32, def_style_attribute: i32)
        -> Result<Arc<Self>> {
        Self::new_with_style_resource(context, ids, attributes, source, def_style_attribute, 0)
    }
    /// Original four-argument constructor: complete View super, then conditional visibility.
    /// # Safety
    /// Same actual constructor/Context/nullable XML cursor, retaining complete component
    /// and source through callbacks and failure/release RETURN. Both style operands are
    /// the original Java int resource bits, not re-resolved or replaced defaults.
    pub unsafe fn new_with_style_resource(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        attributes: Option<&mut XmlResourceParser>, source: u32,
        def_style_attribute: i32, def_style_resource: i32) -> Result<Arc<Self>> {
        let view = View::new_styled_with_style(context,
            &"android.widget.Space".to_utf16_vec(), ids, attributes, source,
            [def_style_attribute as u32, def_style_resource as u32])?;
        let space = Arc::new(Self { view });
        let allocation: Arc<dyn ViewObject> = space.clone();
        space.view.bind_allocation(&allocation);
        if space.view.visibility() == 0 { space.view.set_visibility(4)?; }
        Ok(space)
    }
    /// LayoutInflater's two-argument constructor call with this same XML AttributeSet.
    /// # Safety
    /// Same original inflater/component, Context and START_TAG parser through the complete
    /// constructor, including original failure propagation and final source release RETURN.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        attributes: &mut XmlResourceParser, source: u32) -> Result<Arc<Self>> {
        Self::new_with_attributes(context, ids, Some(attributes), source)
    }
    /// The same inherited View, retaining its original flags, background and minimum sizes.
    pub fn view(&self) -> &Arc<View> { &self.view }
    /// Original public draw(Canvas) is empty, including a null/unused Canvas argument.
    pub fn draw(&self, _canvas: Option<&DrawingCanvas<'_>>) {}
}
impl ViewObject for Space {
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.Space"))
    }
    unsafe fn draw_super_in_read(&self, canvas: &DrawingCanvas<'_>, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<()> {
        Space::draw(self, Some(canvas));
        Ok(())
    }
    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<()> {
        let width = default_size2(self.view.suggested_minimum_width()?, width_spec);
        let height = default_size2(self.view.suggested_minimum_height()?, height_spec);
        self.view.set_measured_dimension(self, width, height)
    }
    fn inherited_view(&self) -> Arc<View> { self.view.clone() }
    fn inherited_group(&self) -> Option<Arc<crate::native_view::ViewGroup>> { None }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { None }
    fn on_finish_inflate(&self) -> Result<()> { Ok(()) }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool> { Ok(false) }
    fn resolve_layout_params(&self) -> Result<()> { self.view.resolve_layout_params_super() }
    fn has_transient_state(&self) -> bool { self.view.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void) -> Result<()> {
        self.view.invalidate_drawable_super(who)
    }
}
// Space's private getDefaultSize2 differs from View.getDefaultSize at AT_MOST.
fn default_size2(size: i32, spec: i32) -> i32 {
    let mode = MeasureSpec::mode(spec);
    let spec_size = MeasureSpec::size(spec);
    match mode {
        MeasureSpec::UNSPECIFIED => size,
        MeasureSpec::AT_MOST => size.min(spec_size),
        MeasureSpec::EXACTLY => spec_size,
        _ => size,
    }
}
