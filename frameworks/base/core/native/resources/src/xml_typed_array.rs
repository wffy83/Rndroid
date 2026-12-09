// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/animation/AnimatorInflater.java
//   Copyright (C) 2010 The Android Open Source Project

//! Resources' selected rows for AnimatorInflater's private, synchronous XML reads.
use super::{resource_callback_failure, typed_array_text, StyledValue, Theme, ThemeColorFailure,
    TypedArraySource};
use crate::native_framework_resources::StyledResourceValue;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, Theme as ThemeReference, XmlResourceParser};

enum Rows {
    Styled(Vec<StyledValue>),
    Unthemed(Vec<StyledResourceValue>),
}

pub(crate) struct XmlTypedArray {
    rows: Rows,
    source: TypedArraySource,
}

impl XmlTypedArray {
    pub(crate) fn obtain(resources: &Resources, theme: Option<&ThemeReference>,
        parser: &mut XmlResourceParser, attributes: &[u32]) -> Result<Self, CallbackFailure> {
        let parser = parser.as_reference()?;
        // The typed SDK wrappers retain their original Resources/Theme and this call
        // borrows the current parser exclusively. The selected source retains the parser.
        if let Some(theme) = theme {
            let theme = unsafe { &*theme.borrowed_handle().cast::<Theme>() };
            let mut rows = Vec::new();
            rows.try_reserve_exact(attributes.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            rows.resize(attributes.len(), StyledValue::default());
            let source = unsafe { theme.styled_xml_source(parser.as_ptr(), attributes, 0, 0, &mut rows) }?;
            let source = source.with_xml(parser);
            Ok(Self { rows: Rows::Styled(rows), source })
        } else {
            let (rows, source) = unsafe { super::super::resource_xml::obtain_unthemed_attributes(
                resources.borrowed_handle(), parser.as_ptr(), attributes) }.map_err(resource_callback_failure)?;
            let source = source.with_xml(parser);
            Ok(Self { rows: Rows::Unthemed(rows), source })
        }
    }

    pub(crate) fn configurations(&self) -> Result<u32, CallbackFailure> {
        fn mask(kind: u32, configurations: u32) -> u32 {
            if kind == 0 { 0 } else { super::native_activity_info_config::from_native(configurations) }
        }
        let configurations = match &self.rows {
            Rows::Styled(rows) => rows.iter().fold(0, |bits, row|
                bits | mask(row.data_type, row.changing_configurations)),
            Rows::Unthemed(rows) => rows.iter().fold(0, |bits, row| {
                let [kind, _, _, _, configurations, _, _] = row.native_row();
                bits | mask(kind, configurations)
            }),
        };
        Ok(configurations)
    }

    fn row(&self, index: usize) -> StyledValue {
        // All indices are fixed members of the same AOSP styleable supplied to obtain.
        match &self.rows {
            Rows::Styled(rows) => rows[index],
            Rows::Unthemed(rows) => {
                let [data_type, data, cookie, resource_id, changing_configurations, density,
                    source_resource_id] = rows[index].native_row();
                StyledValue { data_type, data, cookie, resource_id, changing_configurations,
                    density, source_resource_id }
            }
        }
    }

    pub(crate) fn int(&self, index: usize, fallback: i32) -> Result<i32, CallbackFailure> {
        Theme::integer(Some(&self.source), self.row(index), None, fallback).map_err(read_failure)
    }

    pub(crate) fn float(&self, index: usize, fallback: f32) -> Result<f32, CallbackFailure> {
        Theme::floating(Some(&self.source), self.row(index), None, fallback).map_err(read_failure)
    }

    pub(crate) fn has_value(&self, index: usize) -> Result<bool, CallbackFailure> {
        Ok(self.row(index).data_type != 0)
    }

    pub(crate) fn peek_type(&self, index: usize) -> Result<Option<u32>, CallbackFailure> {
        let row = self.row(index);
        if matches!(self.rows, Rows::Styled(..)) {
            self.source.load_reusable_value(row, std::ptr::null(), 0, false, false)
                .map_err(resource_callback_failure)?;
        }
        Ok((row.data_type != 0).then_some(row.data_type))
    }

    pub(crate) fn float_value(&self, index: usize, kind: u32) -> Result<f32, CallbackFailure> {
        if kind == 5 {
            self.source.dimension(self.row(index).data).map_err(resource_callback_failure)
        } else {
            self.float(index, 0.0)
        }
    }

    pub(crate) fn int_value(&self, index: usize, kind: u32) -> Result<i32, CallbackFailure> {
        if kind == 5 { return self.float_value(index, kind).map(|value| value as i32); }
        // AOSP asks getColor only when the selected type is a packed color integer.
        self.int(index, 0)
    }

    pub(crate) fn string_units(&self, index: usize) -> Result<Option<Vec<u16>>, CallbackFailure> {
        typed_array_text(&self.source, self.row(index), true).map_err(read_failure)
    }

    pub(crate) fn string(&self, index: usize) -> Result<Option<String>, CallbackFailure> {
        self.string_units(index)?.map(|units| String::from_utf16(&units).map_err(|_| {
            CallbackFailure::new(native_resources_read_abi::ResourceReadError {
                not_found: false, original: None,
                message: "TypedArray string cannot cross the existing UTF-8 caller boundary".to_owned(),
            })
        })).transpose()
    }

    pub(crate) fn resource_id(&self, index: usize, fallback: i32) -> Result<i32, CallbackFailure> {
        let row = self.row(index);
        Ok(if row.data_type != 0 && row.resource_id != 0 { row.resource_id as i32 } else { fallback })
    }
}

fn read_failure(error: ThemeColorFailure) -> CallbackFailure {
    match error {
        ThemeColorFailure::Original(error) => error,
        ThemeColorFailure::Resource(error) => resource_callback_failure(error),
    }
}
