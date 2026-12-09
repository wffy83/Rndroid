// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewStub.java
// Copyright (C) 2008 The Android Open Source Project

//! Original android.view.ViewStub construction used by the decor's compiled XML.
//! A stub is its actual View allocation, not an inflated replacement or fake child.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::styleables as r;
use crate::native_layout_inflater::{LayoutInflater, LayoutInflaterReference};
use crate::native_view::{ConstructorResources, View, ViewContext, ViewObject, ViewReference};
use std::sync::{Arc, Mutex, Weak};

struct Fields {
    inflated_id: i32,
    layout_resource: u32,
    inflated_view: Option<Weak<dyn ViewObject>>,
    inflater: Option<Arc<LayoutInflater>>,
}

/// One original ViewStub, retaining its inherited View and real inflater field.
pub struct ViewStub { view: Arc<View>, fields: Mutex<Fields> }
impl ViewObject for ViewStub {
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.view.ViewStub"))
    }
    unsafe fn on_measure(&self, _width_spec: i32, _height_spec: i32) -> Result<(), CallbackFailure> {
        self.view.set_measured_dimension(self, 0, 0)
    }
    fn inherited_view(&self) -> Arc<View> { self.view.clone() }
    fn inherited_group(&self) -> Option<Arc<crate::native_view::ViewGroup>> { None }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { None }
    fn view_stub(&self) -> Option<&Self> { Some(self) }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        // ViewStub inherits the original empty View.onFinishInflate body.
        Ok(())
    }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.view.resolve_layout_params_super()
    }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn has_transient_state(&self) -> bool { self.view.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void)
        -> Result<(), CallbackFailure> { self.view.invalidate_drawable_super(who) }
}
impl ViewStub {
    fn fields(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Replaces this actual stub at the same position with the inflated layout.
    /// # Safety
    /// All hierarchy edits and inflater callbacks run on this View's owner.
    pub(crate) unsafe fn inflate(&self) -> Result<ViewReference, CallbackFailure> {
        let parent = self.view.parent()?.and_then(|parent| parent.inherited_group()).ok_or_else(|| {
            native_throwable_sdk::illegal_state_message(Some(crate::native_view::declaration_name!(
                "ViewStub must have a non-null ViewGroup viewParent")))
        })?;
        let (resource, inflated_id, inflater) = {
            let fields = self.fields();
            (fields.layout_resource, fields.inflated_id, fields.inflater.clone())
        };
        if resource == 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(crate::native_view::declaration_name!(
                "ViewStub must have a valid layoutResource"))));
        }
        let stub = self.view.reference()?;
        let parent_source = parent.view().reference()?;
        let ids = ConstructorResources::framework();
        let inflated = if let Some(inflater) = inflater {
            inflater.inflate_for_stub(resource, &parent_source, &ids)?
        } else {
            let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let original = context.layout_inflater_reference()?;
            let inflater = LayoutInflaterReference::from_borrowed_reference(&original)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            inflater.inflate(resource, Some(parent_source.clone()), false, &ids)?
        };
        if inflated_id != -1 { inflated.view().set_id(inflated_id); }
        let child = inflated.allocation()?;
        let old = stub.allocation()?;
        let index = parent.index_of_child(&old);
        parent.remove_view_in_layout(Some(old), Some(&parent_source), Some(&stub))?;
        match self.view.layout_params() {
            Some(crate::native_view::ViewLayoutParamsReference::Group(params)) =>
                parent.add_view_in_source(Some(child.clone()), index, params, Some(&inflated), Some(&parent_source))?,
            _ => parent.add_view_at_in_source(Some(child.clone()), index, Some(&inflated), Some(&parent_source))?,
        }
        self.fields().inflated_view = Some(Arc::downgrade(&child));
        Ok(inflated)
    }

    pub(crate) unsafe fn set_visibility(&self, visibility: i32) -> Result<(), CallbackFailure> {
        let inflated = self.fields().inflated_view.clone();
        if let Some(inflated) = inflated {
            let allocation = inflated.upgrade().ok_or_else(|| native_throwable_sdk::illegal_state_message(
                Some(crate::native_view::declaration_name!("setVisibility called on un-referenced view"))))?;
            return allocation.inherited_view().set_visibility(visibility);
        }
        self.view.set_flags(visibility, 0x0c)?;
        if matches!(visibility, 0 | 4) { self.inflate()?; }
        Ok(())
    }

    /// ViewStub(Context, AttributeSet) calls the one-argument View superclass,
    /// then its own styled attrs; it does not apply the ordinary View XML suffix.
    /// # Safety
    /// This Context, current START_TAG and component/image remain on the original
    /// inflater owner throughout construction and all partial failure paths.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, resources: &ConstructorResources,
        parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<Self>, CallbackFailure> {
        let view = View::new_context(Some(context.clone()),
            &"android.view.ViewStub".to_utf16_vec(), resources)?;
        let stub = Arc::new(Self { view, fields: Mutex::new(Fields {
            inflated_id: 0, layout_resource: 0, inflated_view: None, inflater: None }) });
        let allocation: Arc<dyn ViewObject> = stub.clone();
        stub.view.bind_allocation(&allocation);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml(parser, &r::VIEWSTUB, 0, 0)
            .map_err(read_diagnostic)?;
        stub.view.save_attribute_data_for_styleable()?;
        stub.fields.lock().unwrap_or_else(|error| error.into_inner()).inflated_id =
            attributes.get_resource_id(r::VIEWSTUB_INFLATEDID, -1).map_err(read_diagnostic)?;
        stub.fields.lock().unwrap_or_else(|error| error.into_inner()).layout_resource =
            attributes.get_resource_id(r::VIEWSTUB_LAYOUT, 0).map_err(read_diagnostic)? as u32;
        stub.view.set_id(attributes.get_resource_id(r::VIEWSTUB_ID, -1).map_err(read_diagnostic)?);
        attributes.recycle().map_err(read_diagnostic)?;
        // This constructor's real mInflatedViewRef is null and GONE does not
        // enter ViewStub.inflate; the inherited setter still executes normally.
        stub.view.set_visibility(8)?;
        stub.view.set_will_not_draw(true)?;
        Ok(stub)
    }

    /// LayoutInflater's original ViewStub.setLayoutInflater assignment. The
    /// inward member keeps the same inflater, but no outward Activity root.
    pub(crate) fn set_layout_inflater(&self, inflater: Arc<LayoutInflater>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(|error| error.into_inner()).inflater, Some(inflater));
        drop(previous);
    }
}

fn read_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(native_resources_read_abi::ResourceReadError {
        not_found: false, message, original: None })
}
