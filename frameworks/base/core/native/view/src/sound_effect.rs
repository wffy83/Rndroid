// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SoundEffectConstants' process-wide navigation repeat choice.
use rand::Rng as _;
use std::sync::{Mutex, PoisonError};

static LAST_REPEAT: Mutex<i32> = Mutex::new(-1);

pub(crate) fn next_navigation_repeat_audio_effect() -> i32 {
    const REPEAT_SOUND_COUNT: i32 = 4;
    const FIRST_REPEAT_AUDIO_EFFECT: i32 = 12;
    let mut next = rand::thread_rng().gen_range(0..REPEAT_SOUND_COUNT - 1);
    let mut last = LAST_REPEAT.lock().unwrap_or_else(PoisonError::into_inner);
    if next >= *last {
        next += 1;
    }
    *last = next;
    FIRST_REPEAT_AUDIO_EFFECT + next
}
