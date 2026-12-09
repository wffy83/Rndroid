// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MultiTranslateDelegate's two distinct MultiPropertyFactory fields.
//! Only their normal constructor is selected here; no animation or second View
//! state/RenderNode is substituted for later property application.
use native_view_client::ViewWeak;
use native_handler_runtime::CallbackFailure;
use super::multi_property_factory::{MultiPropertyFactory,Property,Aggregator};
pub struct MultiTranslateDelegate{
    translation_x:MultiPropertyFactory,
    translation_y:MultiPropertyFactory,
}
impl MultiTranslateDelegate{
    pub fn new(target:ViewWeak)->Result<Self,CallbackFailure>{
        Ok(Self{translation_x:MultiPropertyFactory::new(target.clone(),Property::TranslationX,5,Aggregator::Sum,0.0)?,
            translation_y:MultiPropertyFactory::new(target,Property::TranslationY,5,Aggregator::Sum,0.0)?})
    }
}
