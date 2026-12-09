// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/style/SpellCheckSpan.java
// Copyright (C) 2011 The Android Open Source Project

//! Original SpellCheckSpan class fact used by TextView's cold span queries.
//! No instance, spell-check service or dictionary is created for a class query.
/// Original android.text.style.SpellCheckSpan class and its in-progress field.
pub struct SpellCheckSpan { _in_progress: std::sync::atomic::AtomicBool }
