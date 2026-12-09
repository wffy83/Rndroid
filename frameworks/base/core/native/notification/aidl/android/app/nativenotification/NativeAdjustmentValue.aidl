// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/**
 * Reached Assistant Adjustment value for the same-version Native notification callback path.
 * Null signalKeys is a null Bundle; an empty nonnull array is the actual empty Bundle produced
 * by ExtServices for the current PRE_BOOT notification. Nonempty signals require their typed
 * value producers before either side may accept them.
 */
parcelable NativeAdjustmentValue {
    String packageName;
    char[] keyUtf16;
    @nullable String[] signalKeys;
    @nullable char[] explanationUtf16;
    int userId;
    @nullable String issuer;
}
