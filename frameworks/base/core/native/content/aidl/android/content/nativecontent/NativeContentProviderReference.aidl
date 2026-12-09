// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeCountedProviderReference;
import android.content.nativecontent.NativeNoReleaseProviderReference;

/** A remote provider either owns one precise AMS reference or needs no release at all. */
union NativeContentProviderReference {
    NativeCountedProviderReference counted;
    NativeNoReleaseProviderReference noRelease;
}
