// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RadioButton class and radioButtonStyle, using the same CompoundButton.
use super::{compound_button::new_button, r};
use crate::{
    native_text_view::TextView,
    native_view::{ConstructorResources, ViewContext, ViewReference},
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::sync::Arc;

/// Original android.widget.RadioButton class on its CompoundButton superclass.
pub struct RadioButton;

impl RadioButton {
    /// # Safety
    /// Same live Context and parser on the serialized View owner.
    pub unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source: u32,
    ) -> Result<(Arc<TextView>, ViewReference), CallbackFailure> {
        unsafe {
            new_button(
                context,
                ids,
                Some(parser),
                source,
                [r::RADIOBUTTONSTYLE, 0],
                true,
            )
        }
    }
}
