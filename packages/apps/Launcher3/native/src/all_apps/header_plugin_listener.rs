// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FloatingHeaderView's PluginListener facet. One MAIN data carrier
//! owns its physical View; hash/equals use the original Header identity.
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{MainLocalValue, ViewMember, ViewResult};
use super::floating_header_view::{FloatingHeaderView, CLASS};
use native_systemui_shared::plugins::PluginListenerKey;
use std::{rc::Rc, sync::Arc};

// view / inward strong member / same FloatingHeaderView allocation and fields /
// final listener/map alias. A call roots that same View only until RETURN.
struct HeaderData { view: ViewMember<FloatingHeaderView> }
pub struct HeaderPluginListener { local: MainLocalValue<HeaderData> }
impl HeaderPluginListener{
    pub fn new(original:&ViewResult)->Result<Arc<Self>,CallbackFailure>{
        let view = CLASS.borrow(original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?.member();
        let factory = crate::image::class_fields()?.main_value_factory();
        let local = factory.create_typed(Rc::new(HeaderData { view }))?;
        Ok(Arc::new(Self { local }))
    }
}
impl native_systemui_shared::plugins::PluginListener for HeaderPluginListener {
    fn listener_key(&self) -> Result<PluginListenerKey, CallbackFailure> {
        self.local.with(|data| {
            let hash = data.view.with_rooted(|view| view.view().identity_hash_code())?;
            Ok(PluginListenerKey::header(data.view.identity(), hash))
        })
    }

    fn outward_reference(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        self.local.with(|data| {
            let result = data.view.rooted()?;
            // The independently retained View defers final retirement to its own queue.
            Ok(Some(unsafe { SharedReference::from_owned(result.view().as_reference().clone()) }))
        })
    }
}
