// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide Boolean component metadata; hasBooleanValue is false for a present non-boolean value. */
parcelable RoleBooleanMetaData {
    String name;
    boolean hasBooleanValue;
    boolean value;
}
