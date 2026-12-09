// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Contacts LocaleSet's production value and language/script preference rules.
//! LocaleList is a retained immutable original object; the primary locale is
//! read separately from Locale.getDefault, exactly as in the original class.
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_locale_list_client::LocaleList;
use native_ulocale_client::ULocale;

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct LocaleSet {
    locale_list: Option<LocaleList>,
}

fn language(locale: Option<&LocaleValue>, expected: &[u16]) -> Result<bool, CallbackFailure> {
    locale.map_or(Ok(false), |locale| {
        locale
            .language()
            .map(|language| language == expected)
            .map_err(super::locale_values::fields_failure)
    })
}
fn japanese(locale: Option<&LocaleValue>) -> Result<bool, CallbackFailure> {
    language(locale, &[106, 97])
}
fn chinese_script(locale: Option<&LocaleValue>) -> Result<Option<Vec<u16>>, CallbackFailure> {
    if !language(locale, &[122, 104])? {
        return Ok(None);
    }
    let locale = locale.expect("the Chinese-language check required this Locale");
    let script = locale
        .script()
        .map_err(super::locale_values::fields_failure)?;
    if !script.is_empty() {
        return Ok(Some(script.encode_utf16().collect()));
    }
    // Do not infer Chinese script from region in the APP. The original ULocale
    // owner performs forLocale/addLikelySubtags using this batch's ICU4C data.
    Ok(Some(
        ULocale::for_locale(locale)?
            .add_likely_subtags()?
            .script()?,
    ))
}
fn simplified(locale: Option<&LocaleValue>) -> Result<bool, CallbackFailure> {
    Ok(chinese_script(locale)?.as_deref() == Some(&[72, 97, 110, 115][..]))
}
fn traditional(locale: Option<&LocaleValue>) -> Result<bool, CallbackFailure> {
    Ok(chinese_script(locale)?.as_deref() == Some(&[72, 97, 110, 116][..]))
}

impl LocaleSet {
    pub(crate) fn new_default() -> Result<Self, CallbackFailure> {
        Ok(Self {
            locale_list: LocaleList::default_list(false)?,
        })
    }

    pub(crate) fn primary_locale(&self) -> Result<LocaleValue, CallbackFailure> {
        super::locale_values::default_value()
    }
    pub(crate) fn all_locales(&self) -> Option<&LocaleList> {
        self.locale_list.as_ref()
    }
    fn require_list(&self) -> Result<&LocaleList, CallbackFailure> {
        self.all_locales()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    #[allow(dead_code)] // Original name-processing predicate, outside selected startup construction.
    pub(crate) fn is_primary_cjk(&self) -> Result<bool, CallbackFailure> {
        let primary = self.primary_locale()?;
        // Original short-circuit order includes three distinct getLanguage calls.
        Ok(language(Some(&primary), &[122, 104])?
            || japanese(Some(&primary))?
            || language(Some(&primary), &[107, 111])?)
    }
    pub(crate) fn prefer_japanese(&self) -> Result<bool, CallbackFailure> {
        if japanese(Some(&self.primary_locale()?))? {
            return Ok(true);
        }
        let list = self.require_list()?;
        for index in 0..list.len() {
            let locale = list.get(index as i32);
            if japanese(locale.as_ref())? {
                return Ok(true);
            }
            if language(locale.as_ref(), &[122, 104])? {
                return Ok(false);
            }
        }
        Ok(false)
    }
    pub(crate) fn prefer_simplified_chinese(&self) -> Result<bool, CallbackFailure> {
        if simplified(Some(&self.primary_locale()?))? {
            return Ok(true);
        }
        let list = self.require_list()?;
        for index in 0..list.len() {
            let locale = list.get(index as i32);
            if simplified(locale.as_ref())? {
                return Ok(true);
            }
            if japanese(locale.as_ref())? {
                return Ok(false);
            }
            if traditional(locale.as_ref())? {
                return Ok(false);
            }
        }
        Ok(false)
    }
    #[allow(dead_code)] // Retained original locale-recheck method for later callbacks.
    pub(crate) fn is_current(&self) -> Result<bool, CallbackFailure> {
        Ok(self.locale_list == LocaleList::default_list(false)?)
    }
    pub(crate) fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.require_list()?.to_string_utf16()
    }
}
