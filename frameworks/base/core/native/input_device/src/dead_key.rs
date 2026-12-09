// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KeyCharacterMap's spacing accents and NFC composition, shared by hardware editors.
use native_handler_runtime::CallbackFailure;
use std::{
    collections::BTreeMap,
    ffi::c_void,
    sync::{LazyLock, Mutex},
};

const ACCENTS: &[(u16, u16)] = &[
    (0x0300, 0x02cb), // grave
    (0x0301, 0x00b4), // acute
    (0x0302, 0x02c6), // circumflex
    (0x0303, 0x02dc), // tilde
    (0x0304, 0x00af), // macron
    (0x0306, 0x02d8), // breve
    (0x0307, 0x02d9), // dot above
    (0x0308, 0x00a8), // umlaut
    (0x0309, 0x02c0), // hook above
    (0x030a, 0x02da), // ring above
    (0x030b, 0x02dd), // double acute
    (0x030c, 0x02c7), // caron
    (0x0312, 0x02bb), // turned comma above
    (0x0313, 0x1fbd), // comma above
    (0x0314, 0x02bd), // reversed comma above
    (0x0315, 0x02bc), // comma above right
    (0x031b, 0x0027), // horn
    (0x0323, 0x002e), // dot below
    (0x0327, 0x00b8), // cedilla
    (0x0328, 0x02db), // ogonek
    (0x0329, 0x02cc), // vertical line below
    (0x0331, 0x02cd), // macron below
    (0x0335, 0x002d), // stroke
];

const STROKES: &[(u16, u16)] = &[
    (b'D' as u16, 0x0110), (b'G' as u16, 0x01e4), (b'H' as u16, 0x0126),
    (b'I' as u16, 0x0197), (b'L' as u16, 0x0141), (b'O' as u16, 0x00d8),
    (b'T' as u16, 0x0166), (b'd' as u16, 0x0111), (b'g' as u16, 0x01e5),
    (b'h' as u16, 0x0127), (b'i' as u16, 0x0268), (b'l' as u16, 0x0142),
    (b'o' as u16, 0x00f8), (b't' as u16, 0x0167),
];

static DEAD_KEY_CACHE: LazyLock<Mutex<BTreeMap<(u16, u16), i32>>> = LazyLock::new(|| {
    Mutex::new(STROKES.iter().map(|&(character, result)| ((0x0335, character), i32::from(result))).collect())
});

extern "C" {
    fn unorm2_getNFCInstance(status: *mut i32) -> *const c_void;
    fn unorm2_normalize(normalizer: *const c_void, source: *const u16, length: i32,
        destination: *mut u16, capacity: i32, status: *mut i32) -> i32;
}

pub(super) fn mapped_character(character: u16) -> i32 {
    let accent = match character {
        0x0340 => 0x02cb,
        0x0341 => 0x00b4,
        0x0343 => 0x1fbd,
        0x030d => 0x0027,
        0x030e => 0x0022,
        _ => {
            let Ok(index) = ACCENTS.binary_search_by_key(&character, |&(combining, _)| combining) else {
                return i32::from(character);
            };
            ACCENTS[index].1
        }
    };
    i32::MIN | i32::from(accent)
}

/// Original KeyCharacterMap.getDeadChar for the UTF-16 keys returned by the
/// device map. Zero means that the two characters cannot be combined.
pub fn dead_character(accent: u16, character: u16) -> Result<i32, CallbackFailure> {
    if character == accent || character == u16::from(b' ') {
        return Ok(i32::from(accent));
    }
    let combining = match accent {
        0x0060 => 0x0300, // legacy grave
        0x005e => 0x0302, // legacy circumflex
        0x007e => 0x0303, // legacy tilde
        0x0027 => 0x0301, // preferred acute
        0x0022 => 0x0308, // preferred umlaut
        _ => {
            let Some(&(combining, _)) = ACCENTS.iter().find(|&&(_, spacing)| spacing == accent) else {
                return Ok(0);
            };
            combining
        }
    };
    let mut cache = DEAD_KEY_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = (combining, character);
    if let Some(&result) = cache.get(&key) {
        return Ok(result);
    }
    let result = normalized_character([character, combining])?;
    cache.insert(key, result);
    Ok(result)
}

fn normalization_failure(status: i32) -> CallbackFailure {
    if status == 7 {
        return native_throwable_sdk::out_of_memory_failure();
    }
    let message: Vec<u16> = format!("KeyCharacterMap NFC normalization failed with ICU status {status}")
        .encode_utf16()
        .collect();
    native_throwable_sdk::runtime_exception_message(Some(&message))
}

fn normalized_character(source: [u16; 2]) -> Result<i32, CallbackFailure> {
    let mut status = 0;
    // NFC never copies out a prefix as a successful result. Any output that
    // needs more than two UTF-16 units cannot represent a single code point.
    let mut output = [0; 2];
    let count = unsafe {
        let normalizer = unorm2_getNFCInstance(&mut status);
        if status > 0 || normalizer.is_null() {
            return Err(normalization_failure(status));
        }
        unorm2_normalize(normalizer, source.as_ptr(), 2, output.as_mut_ptr(), 2, &mut status)
    };
    const BUFFER_OVERFLOW: i32 = 15;
    if status == BUFFER_OVERFLOW {
        return Ok(0);
    }
    if status > 0 {
        return Err(normalization_failure(status));
    }
    match (count, output) {
        (1, [first, _]) => Ok(i32::from(first)),
        (2, [high @ 0xd800..=0xdbff, low @ 0xdc00..=0xdfff]) => {
            Ok(0x10000 + ((i32::from(high) - 0xd800) << 10) + i32::from(low) - 0xdc00)
        }
        _ => Ok(0),
    }
}
