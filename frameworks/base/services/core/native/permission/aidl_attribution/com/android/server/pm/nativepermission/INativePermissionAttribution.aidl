// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

import android.content.AttributionSourceState;

/** @hide Permission-owned registration and trust authority for complete attribution chains. */
interface INativePermissionAttribution {
    void registerAttributionSource(in AttributionSourceState attributionSource);
    boolean isRegisteredAttributionSource(in AttributionSourceState attributionSource);
}
