/*
 * VertexNote
 *
 * SPDX-License-Identifier: AGPL-3.0-or-later
 */

#pragma once

#include <charconv>
#include <clocale>  // for LC_ALL
#include <cstdlib>  // for strtod_l
#include <optional>
#include <string>
#include <string_view>
#ifdef __APPLE__
#include <xlocale.h>
#else
#include <locale.h>
#endif

#include "config-features.h"  // for ENABLE_FLOAT_FROM_CHARS

namespace xoj::util {

/**
 * std::strtod() for files: the decimal separator is always a point.
 *
 * std::strtod() follows the language of the system, which Qt activates at startup. With a comma as separator, it reads
 * "841.89" as 841.
 */
inline auto strtodClassic(const char* text, char** end = nullptr) -> double {
#ifdef _WIN32
    static const _locale_t classic = _create_locale(LC_ALL, "C");
    return _strtod_l(text, end, classic);
#else
    static const locale_t classic = newlocale(LC_ALL_MASK, "C", nullptr);
    return strtod_l(text, end, classic);
#endif
}

/// @return nothing unless the whole text is a number, without spaces around it
inline auto parseDoubleClassic(std::string_view text) -> std::optional<double> {
#if ENABLE_FLOAT_FROM_CHARS
    double value{};
    const auto [end, error] = std::from_chars(text.data(), text.data() + text.size(), value);
    if (error != std::errc{} || end != text.data() + text.size()) {
        return std::nullopt;
    }
    return value;
#else
    // Unlike from_chars(), strtod() accepts leading spaces, a plus sign and hexadecimal numbers.
    if (text.empty() || text.find_first_of(" \t\r\n\v\f+") == 0U ||
        text.find_first_of("xX") != std::string_view::npos) {
        return std::nullopt;
    }
    const std::string terminated(text);
    char* end = nullptr;
    const double value = strtodClassic(terminated.c_str(), &end);
    return end == terminated.c_str() + terminated.size() ? std::optional(value) : std::nullopt;
#endif
}

}  // namespace xoj::util
