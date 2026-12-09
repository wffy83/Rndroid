// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BubbleIconFactory constructor, including its real BaseIconFactory
//! superclass and distinct badge factory. No drawable/bitmap/icon work occurs.
use crate::base_icon_factory::BaseIconFactory;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original class and two distinct BaseIconFactory objects, not a pooled cache.
pub struct BubbleIconFactory {
    _superclass: Arc<BaseIconFactory>,
    _ring_color: i32,
    _ring_width: i32,
    _badge_factory: Arc<BaseIconFactory>,
}
impl BubbleIconFactory {
    /// Original density read -> superclass -> two ring fields -> independent
    /// density read -> badge ctor. Both use original Application's shared PM.
    pub fn new(
        context: &InwardApplicationContext,
        icon_size: i32,
        badge_size: i32,
        ring_color: i32,
        ring_width: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = context.rooted()?;
        let sdk = Context::from_borrowed(root.as_abi());
        let resources = sdk
            .context_resources()
            .map_err(|original| original.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dpi = resources.configuration()?.density_dpi()?;
        let superclass = BaseIconFactory::new(context, dpi, icon_size)?;
        let resources = sdk
            .context_resources()
            .map_err(|original| original.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dpi = resources.configuration()?.density_dpi()?;
        let badge = BaseIconFactory::new(context, dpi, badge_size)?;
        Ok(Arc::new(Self {
            _superclass: superclass,
            _ring_color: ring_color,
            _ring_width: ring_width,
            _badge_factory: badge,
        }))
    }
}
