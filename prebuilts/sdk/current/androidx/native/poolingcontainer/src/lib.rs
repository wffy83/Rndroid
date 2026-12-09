// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original customview-poolingcontainer first RecyclerView construction and
//! disposal path. Keyed objects stay on the actual View; no APP tag registry.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_array_list_client::ArrayList;
use native_handler_runtime::CallbackFailure;
use native_view_client::{KeyedTag, View, ViewResult, ViewTagClass};
use std::rc::Rc;
mod ids { include!(concat!(env!("OUT_DIR"), "/native_pooling_container_ids.rs")); }

struct PoolingContainerListenerHolder { listeners: ArrayList }
impl PoolingContainerListenerHolder {
    fn new() -> Result<Rc<Self>, CallbackFailure> {
        Ok(Rc::new(Self { listeners: ArrayList::new()? }))
    }
    fn on_release(&self) -> Result<(), CallbackFailure> {
        let index = self.listeners.size()?.wrapping_sub(1);
        if index >= 0 {
            // No selected first-frame producer calls addPoolingContainerListener.
            // A real nonempty listener array is not treated as a successful NOP.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "positive PoolingContainerListener.onRelease is not paired")));
        }
        Ok(())
    }
}
/// Stores the original Boolean tag on this View.
pub fn set_pooling_container(view: &View, value: bool) -> Result<(), CallbackFailure> {
    view.set_keyed_tag(ids::IS_POOLING_CONTAINER_TAG as i32, Some(&KeyedTag::boolean(value)))
}
/// Same original `as? Boolean ?: false`. The selected Boolean owner issues its
/// two shared constant references; no APP boolean box or second tag is made.
pub fn is_pooling_container(view: &View) -> Result<bool, CallbackFailure> {
    let Some(value) = view.get_keyed_tag(ids::IS_POOLING_CONTAINER_TAG as i32)? else { return Ok(false); };
    Ok(value.is_same_object(&KeyedTag::boolean(true)))
}
fn release_listeners(view: &View) -> Result<(), CallbackFailure> {
    let key = ids::POOLING_CONTAINER_LISTENER_HOLDER_TAG as i32;
    let tag = match view.get_keyed_tag(key)? {
        Some(tag) => tag,
        None => {
            let tag = LISTENER_HOLDER.tag(PoolingContainerListenerHolder::new()?);
            view.set_keyed_tag(key, Some(&tag))?;
            tag
        }
    };
    let holder = LISTENER_HOLDER.borrow(&tag).ok_or_else(|| {
        native_throwable_sdk::class_cast_message(Some(
            &"Object cannot be cast to androidx.customview.poolingcontainer.PoolingContainerListenerHolder".to_utf16_vec()))
    })?;
    holder.on_release()
}
/// Original allViews pre-order: self first, then descendants, including INVISIBLE
/// or GONE children. Each descendant level captures forEach's original count.
pub fn call_on_release(value: &ViewResult) -> Result<(), CallbackFailure> {
    release_listeners(value.view())?;
    if value.is_view_group() {
        let count = value.view().child_count()?;
        for index in 0..count {
            let child = value.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            call_on_release(&child)?;
        }
    }
    Ok(())
}
/// Original children iterator re-reads childCount in hasNext and does not release
/// the group itself. It is not the recursive allViews overload above.
pub fn call_on_release_for_children(value: &View) -> Result<(), CallbackFailure> {
    let mut index = 0;
    while index < value.child_count()? {
        let child = value.child_at(index)?.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
        index += 1;
        release_listeners(child.view())?;
    }
    Ok(())
}

static LISTENER_HOLDER: ViewTagClass<PoolingContainerListenerHolder> = ViewTagClass::new();
