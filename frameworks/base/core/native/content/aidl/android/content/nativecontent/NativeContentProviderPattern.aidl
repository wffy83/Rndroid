// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

/** Native ProviderInfo URI permission pattern; type uses API-34 PatternMatcher constants. */
parcelable NativeContentProviderPattern {
    String pattern;
    int type;
}
