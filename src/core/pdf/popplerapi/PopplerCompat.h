/*
 * VertexNote
 *
 * Differences between the internal API of Poppler 22.02 (Ubuntu 22.04) and current versions.
 *
 * SPDX-License-Identifier: AGPL-3.0-or-later
 */

#pragma once

#include <QString>
#include <memory>
#include <optional>
#include <string>
#include <type_traits>
#include <utility>

#include <Object.h>
#include <Outline.h>
#include <PDFDoc.h>
#include <Page.h>  // for PDFRectangle
#include <Stream.h>
#include <goo/GooString.h>

namespace vn::poppler_compat {

/// @param source file name or stream. PDFDoc takes ownership of it in all versions.
template <typename Doc = PDFDoc, typename Source>
auto openDocument(std::unique_ptr<Source> source, const std::string& password) -> std::shared_ptr<Doc> {
    using Password = std::optional<GooString>;
    if constexpr (std::is_constructible_v<Doc, std::unique_ptr<Source>, Password, Password>) {
        return std::make_shared<Doc>(std::move(source), Password{},
                                     password.empty() ? Password{} : Password(std::in_place, password));
    } else if constexpr (std::is_constructible_v<Doc, Source*, Password, Password>) {
        return std::make_shared<Doc>(source.release(), Password{},
                                     password.empty() ? Password{} : Password(std::in_place, password));
    } else {
        // The password is only used by the constructor.
        const GooString userPassword(password);
        return std::make_shared<Doc>(source.release(), nullptr, password.empty() ? nullptr : &userPassword);
    }
}

template <typename Obj = Object>
auto nullObject() -> Obj {
    if constexpr (requires { Obj::null(); }) {
        return Obj::null();
    } else {
        return Obj(objNull);
    }
}

template <typename Item>
auto outlineTitle(const Item& item) -> std::string {
    static_assert(sizeof(Unicode) == sizeof(char32_t));
    const auto toUtf8 = [](const Unicode* title, auto length) {
        return QString::fromUcs4(reinterpret_cast<const char32_t*>(title), static_cast<int>(length)).toStdString();
    };
    if constexpr (requires { item.getTitleLength(); }) {
        return toUtf8(item.getTitle(), item.getTitleLength());
    } else {
        return toUtf8(item.getTitle().data(), item.getTitle().size());
    }
}

/// @param visitor called with each AnnotLink*, which stays owned by links
template <typename LinkList, typename Visitor>
void forEachLink(const LinkList& links, Visitor visitor) {
    if constexpr (requires { links.getLinks(); }) {
        for (const auto& link: links.getLinks()) {
            visitor(&*link);
        }
    } else {
        for (int i = 0; i < links.getNumLinks(); ++i) {
            visitor(links.getLink(i));
        }
    }
}

template <typename LinkAnnotation>
auto linkArea(const LinkAnnotation& link) -> PDFRectangle {
    if constexpr (requires { link.getRect().x1; }) {
        return link.getRect();
    } else {
        PDFRectangle area;
        link.getRect(&area.x1, &area.y1, &area.x2, &area.y2);
        return area;
    }
}

}  // namespace vn::poppler_compat
