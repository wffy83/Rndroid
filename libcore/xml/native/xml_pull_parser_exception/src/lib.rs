// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original XmlPullParserException fields and no-argument printing override.
use crate::native_throwable_text::{self as text, XmlParserFields};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::{self as throwable, Throwable};
/// Original message-only constructor, whose detail/row/column remain null/-1.
/// Callers needing only its base Throwable do not allocate a metadata wrapper.
pub fn new_message(message: Option<&[u16]>) -> Result<Throwable, CallbackFailure> {
    text::xml_exception(message, || None)
}
/// Complete actual derived fields, with no Throwable hierarchy or object model.
/// - base / owned original CoreOj Exception / message,capture,catch and inherited operations / final reference.
/// - detail / owned original nullable error / getDetail and noarg nested printing / final exception reference.
pub struct XmlPullParserException {
    base: Throwable,
}
fn append(out: &mut Vec<u16>, text: &[u16]) -> Result<(), CallbackFailure> {
    out.try_reserve(text.len())
        .map_err(|_| throwable::out_of_memory_failure())?;
    out.extend_from_slice(text);
    Ok(())
}
/// Original (String,XmlPullParser,Throwable) constructor after the actual parser's
/// virtual position/line/column access. Those accesses are evaluated by the
/// parser at the same original constructor call point, outside its data loans.
pub fn with_parser(
    message: Option<&[u16]>,
    position: Option<&[u16]>,
    location: impl FnOnce() -> (i32, i32),
    detail: Option<CallbackFailure>,
) -> Result<XmlPullParserException, CallbackFailure> {
    let mut text = Vec::new();
    if let Some(message) = message {
        append(&mut text, message)?;
        append(&mut text, &[32])?;
    }
    if let Some(position) = position {
        append(&mut text, &"(position:".encode_utf16().collect::<Vec<_>>())?;
        append(&mut text, position)?;
        append(&mut text, &[41, 32])?;
    }
    if let Some(detail) = detail.as_ref() {
        append(&mut text, &"caused by: ".encode_utf16().collect::<Vec<_>>())?;
        append(&mut text, &throwable::callback_failure_to_string(detail)?)?;
    }
    let base = crate::native_throwable_text::xml_exception(Some(&text), || {
        // The parser accessors run after superclass capture and construction.
        let (row, column) = if position.is_some() { location() } else { (-1, -1) };
        Some(XmlParserFields { detail, row, column })
    })?;
    Ok(XmlPullParserException { base })
}
impl XmlPullParserException {
    /// Original message-only instance, including null detail and unset location.
    pub fn new_message(message: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Ok(Self { base: new_message(message)? })
    }

    /// Independently retains the original nullable XML detail.
    pub fn detail(&self) -> Option<CallbackFailure> {
        // The original XML constructor produced this leaf and retains it through the read.
        unsafe { text::xml_detail(self.base.readout().context) }
    }

    /// Original getLineNumber.
    pub fn line_number(&self) -> i32 {
        unsafe { text::xml_location(self.base.readout().context).0 }
    }

    /// Original getColumnNumber.
    pub fn column_number(&self) -> i32 {
        unsafe { text::xml_location(self.base.readout().context).1 }
    }

    /// Original inherited getMessage.
    pub fn message(&self) -> Option<&[u16]> {
        // The successful canonical Exception constructor owns this immutable
        // description through self; no second message/capture is maintained.
        let root = unsafe { self.base.readout().root() }.expect("constructed Exception fields");
        unsafe { &*root.description }
            .nullable_message()
            .expect("successful Exception message construction")
    }
    /// Transfers the same exception and its detail to the original failure transport.
    pub fn into_failure(self) -> CallbackFailure {
        self.base.into_callback_failure()
    }

    /// Original no-argument virtual operation.
    pub fn print_stack_trace(&self) -> Result<(), CallbackFailure> {
        throwable::print_callback_failure(&self.base.clone().into_callback_failure())
    }
}

/// The original printStackTrace() override on a retained XML exception.
///
/// # Safety
/// The original Throwable and all of its borrowed readout operations stay live through return.
pub(crate) unsafe fn print_on_system_err(
    inherited: native_throwable_print_abi::BorrowedException,
    message: Option<&[u16]>,
    detail: Option<&CallbackFailure>,
) -> native_system_output_abi::CallResult {
    use crate::native_system_output::OutputLease;
    use native_system_output_abi::CallResult;

    let output = OutputLease::acquire(true);
    // Keep the selected System.err through the entire Throwable print.
    let target = unsafe { text::native_throwable_print_stream_target(output.as_raw()) };
    let Some(detail) = detail else {
        // The original no-detail branch calls super.printStackTrace().
        return unsafe { text::native_throwable_print_exception(inherited, &target) };
    };

    let result = unsafe { text::with_locked_target(&target, || {
        // Select the println receiver again, before evaluating its argument.
        let current = OutputLease::acquire(true);
        let mut line = Vec::new();
        append(&mut line, message.unwrap_or(&[110, 117, 108, 108]))?;
        append(&mut line, &"; nested exception is:".encode_utf16().collect::<Vec<_>>())?;
        let completion = current.text(line.as_ptr(), line.len(), true);
        print_completed(completion)?;
        // The nested no-argument operation reads System.err at its original point.
        throwable::print_callback_failure(detail)
    }) };
    let result = match result {
        Ok(result) => result,
        Err(completion) => print_completed(completion),
    };
    match result {
        Ok(()) => CallResult::Complete,
        Err(failure) => throwable::print_completion_from_callback_failure(failure),
    }
}

fn print_completed(completion: native_system_output_abi::CallResult) -> Result<(), CallbackFailure> {
    use native_system_output_abi::CallResult;

    match completion {
        CallResult::Complete => Ok(()),
        CallResult::NullReceiver => Err(throwable::null_pointer_failure()),
        other => Err(throwable::callback_failure_from_print_completion(other)),
    }
}
