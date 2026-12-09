// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide Package-parsed manifest value (application or component), not a general Bundle transport. */
parcelable NativeServiceMetaData {
    const int STRING = 0;
    const int BOOLEAN = 1;
    const int INTEGER = 2;
    const int FLOAT_BITS = 3;
    const int RESOURCE = 4;
    String name;
    int kind;
    String text;
    long bits;
}
