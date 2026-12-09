// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecyclerView.Adapter superclass and real notification bridge.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{adapter_data_observable::{AdapterDataObservable, Observer}, view_holder::{RootedHolder,
    FLAG_BOUND, FLAG_UPDATE, FLAG_INVALID, FLAG_ADAPTER_POSITION_UNKNOWN}};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewResult;
use std::{cell::Cell, rc::Rc};

pub struct AdapterFields {
    pub observable: AdapterDataObservable,
    stable_ids: Cell<bool>,
    restoration_policy: Cell<i32>,
}
impl AdapterFields {
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self { observable: AdapterDataObservable::new()?, stable_ids: Cell::new(false), restoration_policy: Cell::new(0) })
    }
    pub fn has_stable_ids(&self) -> bool { self.stable_ids.get() }
    pub fn register(&self, observer: &Rc<Observer>) -> Result<(), CallbackFailure> { self.observable.register(Some(observer)) }
    pub fn unregister(&self, observer: &Rc<Observer>) -> Result<(), CallbackFailure> { self.observable.unregister(Some(observer)) }
    pub fn can_restore_state(&self, item_count: impl FnOnce() -> Result<i32, CallbackFailure>) -> Result<bool, CallbackFailure> {
        match self.restoration_policy.get() { 0 => Ok(true), 1 => Ok(item_count()? > 0), _ => Ok(false) }
    }
}
/// The original APP-local Adapter. Owning fields and callback receivers hold
/// the same allocation through `Rc<dyn Adapter>` on its owning thread.
pub trait Adapter {
    fn fields(&self) -> &AdapterFields;
    fn item_count(&self) -> Result<i32, CallbackFailure>;
    fn item_view_type(&self, _position: i32) -> Result<i32, CallbackFailure> { Ok(0) }
    fn item_id(&self, _position: i32) -> Result<i64, CallbackFailure> { Ok(-1) }
    fn on_create_view_holder(&self, parent: &ViewResult, view_type: i32) -> Result<RootedHolder, CallbackFailure>;
    fn on_bind_view_holder(&self, holder: &RootedHolder, position: i32) -> Result<(), CallbackFailure>;
    fn on_view_recycled(&self, _holder: &RootedHolder) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_view_attached_to_window(&self, _holder: &RootedHolder) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_view_detached_from_window(&self, _holder: &RootedHolder) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_failed_to_recycle_view(&self, _holder: &RootedHolder) -> bool { false }
    fn on_attached_to_recycler_view(&self, _view: &ViewResult) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_detached_from_recycler_view(&self, _view: &ViewResult) -> Result<(), CallbackFailure> { Ok(()) }
}
/// Original createViewHolder's trace is a real finally, including callback or
/// attached-view failure. itemViewType is not set before the parent validation.
pub fn create_view_holder(adapter: &dyn Adapter, parent: &ViewResult, view_type: i32) -> Result<RootedHolder, CallbackFailure> {
    native_trace_client::trace_begin(1 << 12, Some("RV CreateView"));
    let result = (|| {
        let holder = adapter.on_create_view_holder(parent, view_type)?;
        if holder.item_view.view().parent()?.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"ViewHolder views must not be attached when created. Ensure that you are not passing 'true' to the attachToRoot parameter of LayoutInflater.inflate(..., boolean attachToRoot)".to_utf16_vec())));
        }
        holder.holder.item_view_type.set(view_type); Ok(holder)
    })();
    native_trace_client::trace_end(1 << 12); result
}
/// Original bindViewHolder intentionally has a normal-only trace tail. Failure
/// retains position/flags/mBindingAdapter and does not clear the original payload.
pub fn bind_view_holder(adapter: &Rc<dyn Adapter>, holder: &RootedHolder, position: i32) -> Result<(), CallbackFailure> {
    let root_bind = holder.holder.binding_adapter.borrow().is_none();
    if root_bind {
        holder.holder.position.set(position);
        if adapter.fields().has_stable_ids() { holder.holder.item_id.set(adapter.item_id(position)?); }
        holder.holder.set_flags(FLAG_BOUND, FLAG_BOUND | FLAG_UPDATE | FLAG_INVALID | FLAG_ADAPTER_POSITION_UNKNOWN);
        native_trace_client::trace_begin(1 << 12, Some("RV OnBindView"));
    }
    holder.holder.set_binding_adapter(Some(adapter));
    holder.holder.validate_selected_payloads()?;
    adapter.on_bind_view_holder(holder, position)?;
    if root_bind {
        holder.holder.clear_payload()?;
        if let Some(params) = holder.item_view.view().layout_params()? {
            crate::layout_params::with_optional_params(&params, |params| {
                if let Some(params) = params { params.insets_dirty.set(true); } Ok(())
            })?;
        }
        native_trace_client::trace_end(1 << 12);
    }
    Ok(())
}
