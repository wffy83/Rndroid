// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

/** @hide One typed value in ShortcutInfo extras or Intent extras. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeValue {
    String key;
    int kind;
    @nullable String stringValue;
    long longValue;
    boolean booleanValue;
    byte[] bytesValue;
    String[] stringArrayValue;
}
