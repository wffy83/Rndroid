// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Shared UResource.Value.toString for the concrete ReaderValue used by resource sinks.
#![allow(missing_docs)]
use native_icu_resource_reader_abi as reader;
use native_icu_u_resource_abi::{Query, ResourceValue, Text};
use std::ffi::c_void;
unsafe extern "C" fn ints(context: *mut c_void, input: *const i32, length: usize) {
    let out = &mut *context.cast::<Result<Vec<i32>, ()>>();
    if let Ok(value) = out {
        if value.try_reserve(length).is_err() {
            *out = Err(());
        } else {
            value.extend_from_slice(std::slice::from_raw_parts(input, length));
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_resource_value_to_string(
    value: ResourceValue,
    context: *mut c_void,
    receive: Text,
) -> Query {
    let value = match (value.resource as u32) >> 28 {
        0 | 6 => {
            return reader::native_icu_resource_reader_string(
                value.reader,
                value.resource,
                false,
                context,
                receive,
            )
        }
        7 => (value.resource.wrapping_shl(4) >> 4).to_string(),
        14 => {
            let mut data: Result<Vec<i32>, ()> = Ok(Vec::new());
            let query = reader::native_icu_resource_reader_vector(
                value.reader,
                value.resource,
                (&mut data as *mut Result<Vec<i32>, ()>).cast(),
                ints,
            );
            if query.code != 0 {
                return query;
            }
            let data = match data {
                Ok(data) => data,
                Err(()) => {
                    return Query {
                        code: 4,
                        detail: 0,
                        value: 0,
                    }
                }
            };
            let mut value = format!("[{}]{{", data.len());
            for (i, v) in data.iter().enumerate() {
                if i > 0 {
                    value.push_str(", ");
                }
                value.push_str(&v.to_string());
            }
            value.push('}');
            value
        }
        1 => "(binary blob)".to_owned(),
        8 | 9 => "(array)".to_owned(),
        2 | 4 | 5 => "(table)".to_owned(),
        _ => "???".to_owned(),
    };
    let value: Vec<u16> = value.encode_utf16().collect();
    receive(context, value.as_ptr(), value.len());
    Query {
        code: 0,
        detail: 0,
        value: 0,
    }
}
