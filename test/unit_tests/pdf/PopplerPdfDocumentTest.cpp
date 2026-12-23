/*
 * VertexNote
 *
 * SPDX-License-Identifier: AGPL-3.0-or-later
 */

#include <fstream>
#include <iterator>
#include <memory>
#include <string>

#include <config-test.h>
#include <gtest/gtest.h>

#include "pdf/base/PdfAction.h"
#include "pdf/base/PdfBookmarkIterator.h"
#include "pdf/base/PdfPage.h"
#include "pdf/popplerapi/PopplerPdfDocument.h"

#include "filesystem.h"

namespace {

void expectOutline(const PopplerPdfDocument& document) {
    const std::unique_ptr<PdfBookmarkIterator> root(document.getContentsIter());
    ASSERT_TRUE(root);
    const std::unique_ptr<PdfAction> chapter(root->getAction());
    ASSERT_TRUE(chapter);
    EXPECT_EQ(chapter->getTitle(), "Noti\xC8\x9B"
                                   "e \xF0\x9F\x98\x80");
    EXPECT_EQ(chapter->getDestination()->getPdfPage(), 0U);

    const std::unique_ptr<PdfBookmarkIterator> children(root->getChildIter());
    ASSERT_TRUE(children);
    const std::unique_ptr<PdfAction> section(children->getAction());
    ASSERT_TRUE(section);
    EXPECT_EQ(section->getTitle(), "Child");
    EXPECT_EQ(section->getDestination()->getPdfPage(), 1U);
    EXPECT_FALSE(children->next());
    EXPECT_FALSE(root->next());
}

void expectLinks(const PopplerPdfDocument& document) {
    ASSERT_EQ(document.getPageCount(), 2U);
    const auto links = document.getPage(0)->getLinks();
    ASSERT_EQ(links.size(), 2U);

    // The origin of a PDF page is at the bottom left, ours at the top left.
    EXPECT_DOUBLE_EQ(links[0].bounds.x1, 10.0);
    EXPECT_DOUBLE_EQ(links[0].bounds.y1, 250.0);
    EXPECT_DOUBLE_EQ(links[0].bounds.x2, 110.0);
    EXPECT_DOUBLE_EQ(links[0].bounds.y2, 280.0);
    EXPECT_EQ(links[0].action->getDestination()->getURI(), "https://example.org/");
    EXPECT_EQ(links[1].action->getDestination()->getPdfPage(), 1U);

    EXPECT_TRUE(document.getPage(1)->getLinks().empty());
}

}  // namespace

TEST(PopplerPdfDocument, readsOutlineAndLinksFromFile) {
    PopplerPdfDocument document;
    std::string error;
    ASSERT_TRUE(document.load(fs::path(GET_TESTFILE(u8"pdf/links.pdf")), "", &error)) << error;
    expectOutline(document);
    expectLinks(document);
}

TEST(PopplerPdfDocument, readsOutlineAndLinksFromMemory) {
    std::ifstream file(fs::path(GET_TESTFILE(u8"pdf/links.pdf")), std::ios::binary);
    auto data = std::make_unique<std::string>(std::istreambuf_iterator<char>(file), std::istreambuf_iterator<char>());
    PopplerPdfDocument document;
    std::string error;
    ASSERT_TRUE(document.load(std::move(data), "", &error)) << error;
    expectOutline(document);
    expectLinks(document);
}

TEST(PopplerPdfDocument, readsOutlineAndLinksWithPassword) {
    PopplerPdfDocument document;
    std::string error;
    ASSERT_TRUE(document.load(fs::path(GET_TESTFILE(u8"pdf/links-password-notes.pdf")), "notes", &error)) << error;
    expectOutline(document);
    expectLinks(document);
}
