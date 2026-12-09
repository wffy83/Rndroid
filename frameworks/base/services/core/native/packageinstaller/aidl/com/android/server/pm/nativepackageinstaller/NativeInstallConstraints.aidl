// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativeInstallConstraints {
    boolean deviceIdleRequired;
    boolean appNotForegroundRequired;
    boolean appNotInteractingRequired;
    boolean appNotTopVisibleRequired;
    boolean notInCallRequired;
}
