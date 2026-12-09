// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

/** @hide One capability parameter binding declared by a shortcut. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCapabilityBinding {
    String capability;
    String parameter;
    String[] values;
}
