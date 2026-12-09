// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor and initial elapsed-time display of android.widget.Chronometer.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::{TextView, TextViewParentMethods, resource_failure, styled_array};
use native_core_oj::native_formatter_string_argument::{Error, Value, format_default_values, format_single};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{XmlParserSdkView, XmlResourceParser, system_string_classified};
use native_throwable_sdk::null_pointer_failure;
use native_utf16::EncodeUtf16 as _;
use crate::native_view::{ApplicationClass, ConstructorResources, ViewContext, ViewReference};
use std::{ffi::c_void, sync::{Arc, Mutex}};

mod ids { include!(concat!(env!("OUT_DIR"), "/chronometer_resource_ids.rs")); }

struct Fields {
    base: i64,
    now: i64,
    count_down: bool,
    format: Option<Vec<u16>>,
    logged_bad_format: bool,
}

struct Chronometer {
    fields: Mutex<Fields>,
}

impl TextViewParentMethods for Chronometer {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.Chronometer")
    }
    fn declaration_name(&self) -> Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.Chronometer"))
    }
}

fn elapsed_seconds_text(seconds: i64) -> Result<Vec<u16>, CallbackFailure> {
    let hours = seconds / 3600;
    let minutes = seconds / 60 % 60;
    let seconds = seconds % 60;
    let (pattern, arguments) = if hours == 0 {
        (ids::ELAPSED_MM_SS, vec![Value::Long(Some(minutes)), Value::Long(Some(seconds))])
    } else {
        (ids::ELAPSED_H_MM_SS, vec![Value::Long(Some(hours)), Value::Long(Some(minutes)),
            Value::Long(Some(seconds))])
    };
    let pattern = system_string_classified(pattern).map_err(resource_failure)?;
    format_default_values(&pattern.to_utf16_vec(), &arguments)
}

impl Chronometer {
    unsafe fn update_text(&self, widget: &TextView, view: &ViewReference, now: i64)
        -> Result<(), CallbackFailure> {
        let (seconds, format) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.now = now;
            let delta = if fields.count_down { fields.base.wrapping_sub(now) }
                else { now.wrapping_sub(fields.base) };
            (delta / 1000, fields.format.clone())
        };
        let mut text = elapsed_seconds_text(seconds.abs())?;
        if seconds < 0 {
            let resources = widget.view.context().ok_or_else(null_pointer_failure)?
                .view_resources()?.ok_or_else(null_pointer_failure)?;
            let pattern = resources.text(ids::NEGATIVE_DURATION).map_err(resource_failure)?;
            text = format_default_values(&pattern, &[Value::String(Some(&text))])?;
        }
        if let Some(format) = format {
            match format_single(&format, &text) {
                Ok(result) => text = result,
                Err(Error::Original(error)) => return Err(error),
                Err(Error::Illegal(_)) => {
                    let log = {
                        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        !std::mem::replace(&mut fields.logged_bad_format, true)
                    };
                    if log {
                        let mut message = "Illegal format string: ".to_utf16_vec();
                        message.extend(format);
                        native_log_println::println(5, &"Chronometer".to_utf16_vec(), &message);
                    }
                }
            }
        }
        let text = crate::native_spannable::PlainText::from_owned(text).rooted();
        view.with_read(|read| widget.set_text_value(Some(text), read))
    }

    unsafe fn new_styled(context: Arc<dyn ViewContext>, resources: &ConstructorResources,
        mut attributes: Option<&mut XmlResourceParser>, source: u32, class_name: &[u16],
        class: Option<Arc<ApplicationClass>>) -> Result<(Arc<TextView>, ViewReference), CallbackFailure> {
        let chrono = Arc::new(Self { fields: Mutex::new(Fields {
            base: 0, now: 0, count_down: false, format: None, logged_bad_format: false,
        })});
        let (widget, view) = TextView::new_styled_with_parent(context.clone(), resources,
            attributes.as_deref_mut(), source, [0, 0], class_name, (class, chrono.clone()))?;
        let theme = context.view_theme()?.ok_or_else(null_pointer_failure)?;
        let mut array = styled_array(&theme, attributes, &ids::CHRONOMETER, [0, 0])?;
        let format = array.get_string_units_classified(ids::CHRONOMETER_FORMAT)?;
        let countdown = array.get_boolean_classified(ids::CHRONOMETER_COUNTDOWN, false)?;
        {
            let mut fields = chrono.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.format = format;
            fields.count_down = countdown;
        }
        // The original setCountDown in the constructor updates text before init sets mBase.
        chrono.update_text(&widget, &view, native_system_clock_client::elapsed_realtime())?;
        array.recycle_classified()?;
        let base = native_system_clock_client::elapsed_realtime();
        chrono.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).base = base;
        chrono.update_text(&widget, &view, base)?;
        Ok((widget, view))
    }
}

/// Original framework layout inflation of Chronometer(Context, AttributeSet).
/// # Safety
/// Same actual Context, XML cursor and serialized View owner.
pub unsafe fn new_xml(context: Arc<dyn ViewContext>, resources: &ConstructorResources,
    attributes: &mut XmlResourceParser, source: u32) -> Result<(Arc<TextView>, ViewReference), CallbackFailure> {
    Chronometer::new_styled(context, resources, Some(attributes), source,
        crate::native_view::declaration_name!("android.widget.Chronometer"), None)
}

/// Original Chronometer constructor invoked by an application's subclass.
/// # Safety
/// Same actual constructor Context, declaring class and live XML through result adoption.
// API: C:android.widget.Chronometer#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_chronometer_sdk_new(context: *const crate::native_view::object_abi::ConstructorContext,
    attributes: *const XmlParserSdkView, name: *const u16, length: usize,
    operations: *const crate::native_view::class_abi::ClassOperations,
    output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    let result = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let class = crate::native_view::constructor_class(operations, &*arguments.context)?;
        let mut parser = crate::native_view::constructor_attributes(attributes)?;
        let source = parser.as_ref().map_or(0, XmlResourceParser::source_resource_id);
        let name = if length == 0 { &[][..] } else { std::slice::from_raw_parts(name, length) };
        let (_, view) = Chronometer::new_styled(arguments.context, &ConstructorResources::framework(),
            parser.as_mut(), source, name, class)?;
        output.write(crate::native_view::object_owner::result(view));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
