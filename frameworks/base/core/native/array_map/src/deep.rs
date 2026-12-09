// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual array visitor for the original shared Arrays/ArrayUtils renderer.
//! Every field retains its same owning data, never an Object/class wrapper.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::{
    element::{check, Element, Result},
    operations,
};
use native_array_map_data_abi::{Input, ObjectArrayText, TextPlan};
use native_core_oj::native_arrays::DeepElement;
use std::{ffi::c_void, sync::Arc};
#[derive(Clone)]
struct Field {
    value: Element,
    text: TextPlan,
}
struct Array {
    field: Field,
    operations: &'static ObjectArrayText,
    length: usize,
    identity: usize,
}
impl Array {
    fn new(field: Field, operations: &'static ObjectArrayText) -> Result<Self> {
        let (length, identity) = field.value.borrow(|value| unsafe {
            Ok((operations.length(value), operations.identity(value)))
        })?;
        Ok(Self {
            field,
            operations,
            length,
            identity,
        })
    }
}
fn classify(field: Field) -> Result<DeepElement<Array, Field>> {
    match field.text {
        TextPlan::ObjectArray(operations) => {
            Ok(DeepElement::ObjectArray(Array::new(field, operations)?))
        }
        _ => Ok(DeepElement::Value(field)),
    }
}
fn read(array: &Array, index: usize) -> Result<DeepElement<Array, Field>> {
    struct Output {
        called: bool,
        field: Option<Field>,
    }
    // API: M:java.util.Arrays#deepToString(Object[]), M:java.lang.Object#toString()
    unsafe extern "C" fn receive(
        context: *mut c_void,
        input: *const Input<'_>,
        text: *const TextPlan,
    ) -> *mut c_void {
        let output = &mut *context.cast::<Output>();
        assert!(
            !output.called,
            "declaring array read delivers exactly one nullable slot"
        );
        output.called = true;
        output.field = input.as_ref().map(|input| Field {
            value: Element::input(input),
            text: *text
                .as_ref()
                .expect("nonnull actual field is paired with its formatter"),
        });
        std::ptr::null_mut()
    }
    let mut output = Output {
        called: false,
        field: None,
    };
    array.field.value.borrow(|array_value| unsafe {
        check(array.operations.read(
            array_value,
            index,
            (&mut output as *mut Output).cast(),
            receive,
        ))
    })?;
    assert!(
        output.called,
        "declaring array read completes its nullable slot"
    );
    output.field.map(classify).unwrap_or(Ok(DeepElement::Null))
}
fn text(field: &Field) -> Result<Option<Arc<Vec<u16>>>> {
    operations::with_text(field.text, &field.value, |text| {
        text.map(|text| {
            let mut value = Vec::new();
            value
                .try_reserve_exact(text.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            value.extend_from_slice(text);
            Ok(Arc::new(value))
        })
        .transpose()
    })
}
pub(super) fn format(
    value: &Element,
    operations: &'static ObjectArrayText,
) -> Result<Option<Arc<Vec<u16>>>> {
    use crate::native_internal_util_primitives::array_utils::{deep_to_string, StringValue};
    let array = Array::new(
        Field {
            value: value.clone(),
            text: TextPlan::ObjectArray(operations),
        },
        operations,
    )?;
    deep_to_string(
        StringValue::ObjectArray(array),
        |array| array.length,
        |a, b| a.identity == b.identity,
        read,
        text,
    )
}
