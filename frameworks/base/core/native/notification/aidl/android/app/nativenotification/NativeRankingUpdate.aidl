// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

import android.app.nativenotification.NativeRankingValue;

/** Ordered visible rankings; null remains distinct from a real zero-entry map. */
parcelable NativeRankingUpdate {
    @nullable NativeRankingValue[] rankings;
}
