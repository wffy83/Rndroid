// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeExtraValue;

/** @hide Nullable PersistableBundle-equivalent used only for launcher suspension extras. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeLauncherExtras {
    NativeExtraValue[] values;
}
