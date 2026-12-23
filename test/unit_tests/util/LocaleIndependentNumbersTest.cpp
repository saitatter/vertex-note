/*
 * VertexNote
 *
 * SPDX-License-Identifier: AGPL-3.0-or-later
 */

#include <clocale>
#include <cstdlib>
#include <string>

#include <gtest/gtest.h>

#include "control/settings/PageTemplateSettings.h"
#include "model/Font.h"
#include "util/LocaleIndependentNumbers.h"

namespace {

/// Activates a language with a comma as decimal separator.
class CommaLocale {
public:
    CommaLocale(): previous(std::setlocale(LC_NUMERIC, nullptr)) {
        for (const char* name: {"fr_FR.UTF-8", "de_DE.UTF-8", "ro_RO.UTF-8", "fr-FR", "de-DE"}) {
            if (std::setlocale(LC_NUMERIC, name) && std::strtod("0,5", nullptr) == 0.5) {
                active = true;
                return;
            }
        }
    }
    ~CommaLocale() { std::setlocale(LC_NUMERIC, previous.c_str()); }

    bool active = false;

private:
    std::string previous;
};

}  // namespace

TEST(LocaleIndependentNumbers, readsPointAsDecimalSeparator) {
    const CommaLocale locale;
    if (!locale.active) {
        GTEST_SKIP() << "No language with a comma as decimal separator is installed";
    }

    const std::string text = "841.89 595";
    char* end = nullptr;
    EXPECT_DOUBLE_EQ(xoj::util::strtodClassic(text.c_str(), &end), 841.89);
    EXPECT_EQ(end, text.c_str() + 6);

    EXPECT_DOUBLE_EQ(NoteFont("Sans 10.5").getSize(), 10.5);

    PageTemplateSettings page;
    ASSERT_TRUE(page.parse("xoj/template\nsize=595.28x841.89\n"));
    EXPECT_DOUBLE_EQ(page.getPageWidth(), 595.28);
    EXPECT_DOUBLE_EQ(page.getPageHeight(), 841.89);

    EXPECT_NE(page.toString().find("size=595.280000x841.890000\n"), std::string::npos) << page.toString();

    PageTemplateSettings writtenByOldVersion;
    ASSERT_TRUE(writtenByOldVersion.parse("xoj/template\nsize=595,280000x841,890000\n"));
    EXPECT_DOUBLE_EQ(writtenByOldVersion.getPageHeight(), 841.89);

    ASSERT_TRUE(page.parse("xoj/template\nsize=invalid\n"));
    EXPECT_DOUBLE_EQ(page.getPageWidth(), 595.28);
}

TEST(LocaleIndependentNumbers, acceptsOnlyCompleteNumbers) {
    EXPECT_EQ(xoj::util::parseDoubleClassic("-12.5e1"), -125.0);
    for (const char* text: {"", " 1", "1 ", "+1", "0x10", "1,5", "abc"}) {
        EXPECT_FALSE(xoj::util::parseDoubleClassic(text)) << text;
    }
}
