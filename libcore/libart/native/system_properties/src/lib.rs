/*
 * Licensed to the Apache Software Foundation (ASF) under one or more
 * contributor license agreements.  See the NOTICE file distributed with
 * this work for additional information regarding copyright ownership.
 * The ASF licenses this file to You under the Apache License, Version 2.0
 * (the "License"); you may not use this file except in compliance with
 * the License.  You may obtain a copy of the License at
 *
 *   http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
/*
 * Copyright (C) 2016 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Original AndroidHardcodedSystemProperties data; consumed in order by System.
//! Values describe the original public property contract, not a VM execution path.
/// Retained configuration defaults only. Java class/VM identity is not an Android capability.
pub const STATIC_PROPERTIES: &[(&str, Option<&str>)] = &[
    ("java.net.preferIPv6Addresses", Some("false")),
    ("file.encoding", Some("UTF-8")),
    ("file.separator", Some("/")),
    ("line.separator", Some("\n")),
    ("path.separator", Some(":")),
    ("ICUDebug", None),
    (
        "android.icu.text.DecimalFormat.SkipExtendedSeparatorParsing",
        None,
    ),
    ("android.icu.text.MessagePattern.ApostropheMode", None),
    ("sun.io.useCanonCaches", None),
    ("sun.io.useCanonPrefixCache", None),
    ("http.keepAlive", None),
    ("http.keepAliveDuration", None),
    ("http.maxConnections", None),
    ("javax.net.debug", None),
    ("com.sun.security.preserveOldDCEncoding", None),
    ("java.util.logging.manager", None),
];
