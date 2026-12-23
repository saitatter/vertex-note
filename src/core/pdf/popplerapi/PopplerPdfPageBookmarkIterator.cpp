#include "PopplerPdfPageBookmarkIterator.h"

#include <string>
#include <utility>

#include <Outline.h>

#include "pdf/popplerapi/PopplerCompat.h"
#include "pdf/popplerapi/PopplerPdfAction.h"

class PdfAction;

PopplerPdfPageBookmarkIterator::PopplerPdfPageBookmarkIterator(const std::vector<OutlineItem*>* items,
                                                                 std::shared_ptr<PDFDoc> document):
        items(items), document(std::move(document)) {}

PopplerPdfPageBookmarkIterator::~PopplerPdfPageBookmarkIterator() = default;

auto PopplerPdfPageBookmarkIterator::current() const -> OutlineItem* {
    if (!items || index >= items->size()) {
        return nullptr;
    }
    return (*items)[index];
}

auto PopplerPdfPageBookmarkIterator::next() -> bool {
    if (!items || index + 1U >= items->size()) {
        return false;
    }
    ++index;
    return true;
}

auto PopplerPdfPageBookmarkIterator::isOpen() -> bool {
    auto* item = current();
    return item ? item->isOpen() : false;
}

auto PopplerPdfPageBookmarkIterator::getChildIter() -> PdfBookmarkIterator* {
    auto* item = current();
    if (!item || !item->hasKids()) {
        return nullptr;
    }

    const auto* children = item->getKids();
    if (!children || children->empty()) {
        return nullptr;
    }

    return new PopplerPdfPageBookmarkIterator(children, document);
}

auto PopplerPdfPageBookmarkIterator::getAction() -> PdfAction* {
    auto* item = current();
    if (!item || !item->getAction()) {
        return nullptr;
    }

    return new PopplerPdfAction(item->getAction(), document, vn::poppler_compat::outlineTitle(*item));
}
