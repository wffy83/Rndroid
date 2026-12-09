// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/autofill/AutofillValue.java
//   Copyright (C) 2017 The Android Open Source Project

//! Original android.view.autofill.AutofillValue and its parcel format.
use crate::native_spannable::{text_object, SpannableStringBuilder, TextLease, TextRef};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::{CallbackFailure, Looper};
use std::sync::atomic::Ordering::Relaxed;

mod value_sdk;
pub(crate) use value_sdk::{acquire, reference};

pub(crate) const TEXT: i32 = 1;
pub(crate) const TOGGLE: i32 = 2;
pub(crate) const LIST: i32 = 3;
pub(crate) const DATE: i32 = 4;

pub(crate) enum AutofillValue {
    Text(Option<TextRef>),
    Toggle(bool),
    List(i32),
    Date(i64),
}

impl AutofillValue {
    pub(crate) fn for_text(value: Option<TextLease>) -> Result<Option<Self>, CallbackFailure> {
        if super::VERBOSE.load(Relaxed) {
            let main =
                Looper::main_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !main.is_current_thread() {
                let message = format!(
                    "forText() not called on main thread: {:?}",
                    std::thread::current()
                );
                crate::log_println::println(
                    2,
                    &"AutofillValue".encode_utf16().collect::<Vec<_>>(),
                    &message.encode_utf16().collect::<Vec<_>>(),
                );
            }
        }
        let Some(value) = value else {
            return Ok(None);
        };
        let value = if value.text().spanned().is_some() {
            SpannableStringBuilder::new_rooted(value.text())?
        } else {
            value
        };
        Ok(Some(Self::Text(Some(value.resident()))))
    }

    pub(crate) fn kind(&self) -> i32 {
        match self {
            Self::Text(_) => TEXT,
            Self::Toggle(_) => TOGGLE,
            Self::List(_) => LIST,
            Self::Date(_) => DATE,
        }
    }

    pub(crate) fn text(&self) -> Result<Option<TextLease>, CallbackFailure> {
        match self {
            Self::Text(value) => Ok(value.as_ref().map(TextRef::rooted)),
            _ => Err(self.wrong_type("text")),
        }
    }

    pub(crate) fn toggle(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Toggle(value) => Ok(*value),
            _ => Err(self.wrong_type("toggle")),
        }
    }

    pub(crate) fn list(&self) -> Result<i32, CallbackFailure> {
        match self {
            Self::List(value) => Ok(*value),
            _ => Err(self.wrong_type("list")),
        }
    }

    pub(crate) fn date(&self) -> Result<i64, CallbackFailure> {
        match self {
            Self::Date(value) => Ok(*value),
            _ => Err(self.wrong_type("date")),
        }
    }

    fn wrong_type(&self, expected: &str) -> CallbackFailure {
        let message: Vec<u16> =
            format!("value must be a {expected} value, not type={}", self.kind())
                .encode_utf16()
                .collect();
        native_throwable_sdk::illegal_state_message(Some(&message))
    }

    pub(crate) fn is_empty(&self) -> Result<bool, CallbackFailure> {
        if self.kind() != TEXT {
            return Ok(false);
        }
        self.text()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text()
            .is_empty()
    }

    pub(crate) fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let Some(other) = other else {
            return Ok(false);
        };
        if std::ptr::eq(self, other) {
            return Ok(true);
        }
        Ok(match (self, other) {
            (Self::Text(_), Self::Text(_)) => {
                let a = self
                    .text()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let b = other
                    .text()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                a.text().string_value()? == b.text().string_value()?
            }
            (Self::Toggle(a), Self::Toggle(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Date(a), Self::Date(b)) => a == b,
            _ => false,
        })
    }

    pub(crate) fn hash_code(&self) -> Result<i32, CallbackFailure> {
        let hash = match self {
            Self::Text(value) => text_object::hash_code(
                value
                    .as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            )?,
            Self::Toggle(true) => 1231,
            Self::Toggle(false) => 1237,
            Self::List(value) => *value,
            Self::Date(value) => (*value ^ ((*value as u64 >> 32) as i64)) as i32,
        };
        Ok(self.kind().wrapping_add(hash))
    }

    pub(crate) fn java_string(&self) -> Result<String, CallbackFailure> {
        if !super::DEBUG.load(Relaxed) {
            return Ok(format!(
                "android.view.autofill.AutofillValue@{:x}",
                self.hash_code()? as u32
            ));
        }
        let value = match self {
            Self::Text(Some(value)) => format!("{}_chars", value.rooted().text().len()?),
            Self::Text(None) => "null".to_owned(),
            Self::Toggle(value) => value.to_string(),
            Self::List(value) => value.to_string(),
            Self::Date(value) => value.to_string(),
        };
        Ok(format!("[type={}, value={value}]", self.kind()))
    }

    pub(crate) fn describe_contents(&self) -> i32 {
        0
    }

    pub(crate) fn write_to_parcel(
        &self,
        out: &mut BorrowedParcel<'_>,
    ) -> Result<(), CallbackFailure> {
        proxy::write_int(out, self.kind()).map_err(status_to_callback_failure)?;
        match self {
            Self::Text(text) => {
                crate::native_text_utils::parcel::write_char_sequence(text.as_ref(), out, 0)
            }
            Self::Toggle(value) => {
                proxy::write_int(out, i32::from(*value)).map_err(status_to_callback_failure)
            }
            Self::List(value) => proxy::write_int(out, *value).map_err(status_to_callback_failure),
            Self::Date(value) => proxy::write_long(out, *value).map_err(status_to_callback_failure),
        }
    }

    pub(crate) fn read_from_parcel(source: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        Ok(match proxy::read_int(source) {
            TEXT => Self::Text(crate::native_text_utils::parcel::read_char_sequence(
                source,
            )?),
            TOGGLE => Self::Toggle(proxy::read_int(source) != 0),
            LIST => Self::List(proxy::read_int(source)),
            DATE => Self::Date(proxy::read_long(source)),
            kind => {
                let message: Vec<u16> = format!("type={kind} not valid").encode_utf16().collect();
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &message,
                )));
            }
        })
    }
}
