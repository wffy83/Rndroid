// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeComponent;
import com.android.server.pm.nativeshortcut.NativeValue;

/** @hide Typed Intent snapshot used by the Shortcut owner Binder boundary. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIntent {
    @nullable String action;
    @nullable String dataUri;
    @nullable String mimeType;
    @nullable String packageName;
    @nullable NativeComponent component;
    String[] categories;
    int flags;
    NativeValue[] extras;
}
