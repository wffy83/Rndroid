// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeIntent;

/** @hide Binder object backing a Shortcut pin request. */
interface INativePinItemRequest {
    boolean isValid();
    boolean accept(in @nullable NativeIntent options);
}
