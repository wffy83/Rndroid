// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Utilities.prefixTextWithIcon. String concatenation removes only
//! the language's temporary concat machinery; actual Spannable/span owners stay shared.
use crate::utilities::Utilities;
use native_handler_runtime::CallbackFailure;

use native_spannable_client::CharSequence;
use native_view_client::ConstructorContext;
impl Utilities {
    /// # Safety
    /// Original incoming Context, nullable CharSequence and serialized UI/graphics caller.
    pub unsafe fn prefix_text_with_icon(context: &ConstructorContext, icon: u32,
        message: Option<&CharSequence>) -> Result<CharSequence, CallbackFailure> {
        Self::get()?;
        let message = message.map(CharSequence::to_string_value).transpose()?;
        let units = message.as_ref().map_or(&[110, 117, 108, 108][..], |message| message.as_units());
        let mut text = Vec::new(); text.try_reserve_exact(2usize.saturating_add(units.len()))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        text.extend_from_slice(&[32, 32]); text.extend_from_slice(units);
        let text = CharSequence::new_spannable_string(&text)?;
        let span = unsafe { crate::graphics::tinted_drawable_span::Span::new(context, icon) }?;
        unsafe { text.set_span(Some(span.as_reference()), 0, 1, 0x22) }?;
        Ok(text)
    }
}
