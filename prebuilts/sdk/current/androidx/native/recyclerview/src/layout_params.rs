// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecyclerView.LayoutParams and its GridLayoutManager subclass on the SAME
//! original Framework MarginLayoutParams object, never a parallel parameter map.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::view_holder::ViewHolder;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, LayoutParams, LayoutParamsClass};
use native_system_resources_client::XmlParserSdkView;
use std::{cell::{Cell, RefCell}, rc::Rc};
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Kind { Recycler, Grid }
pub struct Params {
    kind: Kind, pub(crate) holder: RefCell<Option<Rc<ViewHolder>>>, pub decor_insets: Cell<[i32; 4]>,
    pub insets_dirty: Cell<bool>, pub pending_invalidate: Cell<bool>,
    pub span_index: Cell<i32>, pub span_size: Cell<i32>,
}
static RECYCLER: LayoutParamsClass<Params> =
    LayoutParamsClass::new("androidx.recyclerview.widget.RecyclerView$LayoutParams");
static GRID: LayoutParamsClass<Params> =
    LayoutParamsClass::new("androidx.recyclerview.widget.GridLayoutManager$LayoutParams");

impl Kind {
    fn class(self) -> &'static LayoutParamsClass<Params> {
        match self {
            Self::Recycler => &RECYCLER,
            Self::Grid => &GRID,
        }
    }
}

impl Params {
    fn before_super(kind: Kind) -> Self {
        Self {
            kind, holder: RefCell::new(None), decor_insets: Cell::new([0; 4]),
            insets_dirty: Cell::new(false), pending_invalidate: Cell::new(false),
            span_index: Cell::new(0), span_size: Cell::new(0),
        }
    }

    fn after_super(&self) {
        // Super completes before original Recycler/Grid field initializers.
        self.insets_dirty.set(true);
        if self.kind == Kind::Grid { self.span_index.set(-1); self.span_size.set(0); }
    }

    fn finish(value: LayoutParams, kind: Kind) -> Result<LayoutParams, CallbackFailure> {
        kind.class().with(&value, |fields| {
            fields.ok_or_else(native_throwable_sdk::null_pointer_failure)?.after_super();
            Ok(())
        })?;
        Ok(value)
    }

    pub fn new(width: i32, height: i32, kind: Kind) -> Result<LayoutParams, CallbackFailure> {
        let declaration = kind.class().declare(Self::before_super(kind));
        Self::finish(LayoutParams::new_margin_subclass(width, height, declaration)?, kind)
    }

    pub fn from_xml(context: &ConstructorContext, attrs: &XmlParserSdkView, kind: Kind)
        -> Result<LayoutParams, CallbackFailure> {
        let declaration = kind.class().declare(Self::before_super(kind));
        Self::finish(LayoutParams::margin_subclass_from_xml(context, attrs, declaration)?, kind)
    }

    /// The caller selects the original static overload. Recycler.LayoutParams
    /// casts to plain ViewGroup.LayoutParams and copies only width and height.
    pub fn copy(source: &LayoutParams, copy_margins: bool, kind: Kind)
        -> Result<LayoutParams, CallbackFailure> {
        let declaration = kind.class().declare(Self::before_super(kind));
        Self::finish(LayoutParams::copy_margin_subclass(source, copy_margins, declaration)?, kind)
    }

    /// The actual mViewHolder field owns its Rc data. itemView and owner are
    /// Holder backedges, not a second lifetime graph rooted by LayoutParams.
    /// View-dependent consumers already carry their actual itemView/Recycler;
    /// independent parameters retain their values, not an implicit UI graph.
    pub(crate) fn set_holder(&self, value: Option<&Rc<ViewHolder>>) {
        let old = self.holder.replace(value.cloned());
        drop(old);
    }

    pub fn item_view_type(&self) -> Result<i32, CallbackFailure> {
        self.holder.borrow().as_ref().map(|holder| holder.item_view_type.get())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn kind(&self) -> Kind { self.kind }
    pub fn layout_position(&self) -> Result<i32, CallbackFailure> {
        self.holder.borrow().as_ref().map(|holder| holder.layout_position()).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
/// Borrows fields from the original Recycler or Grid declaration, in class lookup order.
pub fn with_optional_params<T>(
    value: &LayoutParams,
    body: impl FnOnce(Option<&Params>) -> Result<T, CallbackFailure>,
) -> Result<T, CallbackFailure> {
    let mut body = Some(body);
    for class in [&RECYCLER, &GRID] {
        let result = class.with_matching(value, |params| {
            params.map(|params| body.take().unwrap()(Some(params))).transpose()
        })?;
        if let Some(result) = result { return Ok(result); }
    }
    body.unwrap()(None)
}

pub fn with_params<T>(value: &LayoutParams, body: impl FnOnce(&Params) -> Result<T, CallbackFailure>)
    -> Result<T, CallbackFailure> {
    with_optional_params(value, |params| body(params.ok_or_else(|| native_throwable_sdk::class_cast_message(Some(
        &"LayoutParams cannot be cast to androidx.recyclerview.widget.RecyclerView$LayoutParams".to_utf16_vec())))?))
}
