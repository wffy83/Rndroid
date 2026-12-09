// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

import com.android.server.integrity.nativeappintegrity.NativeIntegrityRule;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIntegrityRuleSet {
    String version;
    NativeIntegrityRule[] rules;
}
