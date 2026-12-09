// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeComponent;

/** @hide Manifest share-target declaration and matching category/MIME data. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShareTarget {
    NativeComponent targetClass;
    String[] categories;
    String[] schemes;
    String[] hosts;
    String[] ports;
    String[] paths;
    String[] pathPatterns;
    String[] pathPrefixes;
    String[] mimeTypes;
}
