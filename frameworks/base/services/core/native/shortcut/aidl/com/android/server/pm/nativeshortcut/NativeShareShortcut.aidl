// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeComponent;
import com.android.server.pm.nativeshortcut.NativeShortcutInfo;

/** @hide One direct-share match returned to the chooser. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShareShortcut {
    NativeShortcutInfo shortcut;
    NativeComponent targetComponent;
}
