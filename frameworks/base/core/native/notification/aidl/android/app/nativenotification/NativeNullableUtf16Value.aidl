// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/** Retains a null element inside a non-null Java String/CharSequence list. */
parcelable NativeNullableUtf16Value {
    @nullable char[] codeUnits;
}
