// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide ResolveInfo projection consumed by ExplicitHealthCheckServiceImpl.initHealthCheckers. */
parcelable NativeNetworkStackServiceCandidate {
    String packageName;
    String className;
    boolean system;
}
