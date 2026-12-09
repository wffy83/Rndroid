// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.AttributionSourceState;

/** Original AttributionSource state; the receiving constructor validates the transaction.
 * The flat fields remain only for already-existing metadata-only Native operations. */
parcelable NativeContentAttribution {
    String packageName;
    @nullable String attributionTag;
    @nullable AttributionSourceState attributionSource;
}
