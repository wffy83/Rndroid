/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_path_parser.h"
#include "../PathParser.h"
#include <SkPath.h>
#include <cstdlib>
#include <memory>

using android::uirenderer::PathData;
using android::uirenderer::PathParser;
using android::uirenderer::VectorDrawableUtils;

// ABI-INTEROP: parseStringForPath
extern "C" bool native_hwui_path_parse_string(void* path, const char* text, size_t length,
        void* context, NativePathParserError error) {
    PathParser::ParseResult result;
    PathParser::parseAsciiStringForSkPath(static_cast<SkPath*>(path), &result, text, length);
    if (result.failureOccurred) {
        error(context, result.failureMessage.c_str(), result.failureMessage.size());
        return false;
    }
    return true;
}

// ABI-INTEROP: createPathDataFromStringPath
extern "C" void* native_hwui_path_data_parse(const char* text, size_t length,
        void* context, NativePathParserError error) {
    auto data = std::make_unique<PathData>();
    PathParser::ParseResult result;
    PathParser::getPathDataFromAsciiString(data.get(), &result, text, length);
    if (result.failureOccurred) {
        // Original JNI deletes the partial PathData before constructing its IAE.
        data.reset();
        error(context, result.failureMessage.c_str(), result.failureMessage.size());
        return nullptr;
    }
    return data.release();
}

// ABI-INTEROP: createEmptyPathData
extern "C" void* native_hwui_path_data_empty() { return new PathData(); }

// ABI-INTEROP: createPathData
extern "C" void* native_hwui_path_data_copy(const void* data) {
    return new PathData(*static_cast<const PathData*>(data));
}

// ABI-INTEROP: deletePathData
extern "C" void native_hwui_path_data_destroy(void* data) { delete static_cast<PathData*>(data); }

// ABI-INTEROP: parseStringForPath
extern "C" void native_hwui_path_parser_error_destroy(char* error) { free(error); }

// ABI-INTEROP: setSkPathFromPathData
extern "C" void native_hwui_path_from_data(void* path, const void* data) {
    VectorDrawableUtils::verbsToPath(static_cast<SkPath*>(path), *static_cast<const PathData*>(data));
}

// ABI-INTEROP: canMorphPathData
extern "C" bool native_hwui_path_data_can_morph(const void* from, const void* to) {
    return VectorDrawableUtils::canMorph(*static_cast<const PathData*>(from),
            *static_cast<const PathData*>(to));
}

// ABI-INTEROP: setPathData
extern "C" void native_hwui_path_data_set(void* out, const void* source) {
    *static_cast<PathData*>(out) = *static_cast<const PathData*>(source);
}

// ABI-INTEROP: interpolatePathData
extern "C" bool native_hwui_path_data_interpolate(void* out, const void* from,
        const void* to, float fraction) {
    return VectorDrawableUtils::interpolatePathData(static_cast<PathData*>(out),
            *static_cast<const PathData*>(from), *static_cast<const PathData*>(to), fraction);
}
