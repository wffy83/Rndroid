// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeShortcutInfo;

/** @hide Result of one Shortcut owner mutation. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShortcutMutationResult {
    boolean success;
    boolean changed;
    int remainingCalls;
    long resetTimeMillis;
    NativeShortcutInfo[] shortcuts;
}
