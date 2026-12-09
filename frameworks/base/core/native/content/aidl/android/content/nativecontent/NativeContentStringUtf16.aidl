// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

/** A nullable String[] element, preserving UTF-16 without UTF-8 conversion. */
parcelable NativeContentStringUtf16 {
    @nullable char[] codeUnits;
}
