#include "SaveHandler.h"

#include <algorithm>
#include <cinttypes>   // for PRIx32
#include <cstdint>     // for uint32_t
#include <cstdio>      // for sprintf, size_t
#include <iostream>

#include "control/pagetype/PageTypeHandler.h"  // for PageTypeHandler
#include "control/xml/XmlAudioNode.h"          // for XmlAudioNode
#include "control/xml/XmlImageNode.h"          // for XmlImageNode
#include "control/xml/XmlNode.h"               // for XmlNode
#include "control/xml/XmlPointNode.h"          // for XmlPointNode
#include "control/xml/XmlTexNode.h"            // for XmlTexNode
#include "control/xml/XmlTextNode.h"           // for XmlTextNode
#include "control/xojfile/XmlAttrs.h"          // for xml_attrs
#include "control/xojfile/XmlTags.h"           // for xml_tags
#include "control/xojfile/XmlTags.h"           // for XmlTags
#include "model/AudioElement.h"                // for AudioElement
#include "model/BackgroundImage.h"             // for BackgroundImage
#include "model/Document.h"                    // for Document
#include "model/Element.h"                     // for Element, ELEMENT_IMAGE
#include "model/Font.h"                        // for NoteFont
#include "model/Image.h"                       // for Image
#include "model/Layer.h"                       // for Layer
#include "model/LineStyle.h"                   // for LineStyle
#include "model/PageType.h"                    // for PageType
#include "model/Point.h"                       // for Point
#include "model/Stroke.h"                      // for Stroke, StrokeCapStyle
#include "model/StrokeStyle.h"                 // for StrokeStyle
#include "model/TexImage.h"                    // for TexImage
#include "model/Text.h"                        // for Text
#include "model/NotePage.h"                     // for NotePage
#include "pdf/base/PdfDocument.h"           // for PdfDocument
#include "util/OutputStream.h"                 // for GzOutputStream, Output...
#include "util/PathUtil.h"                     // for clearExtensions, normalizeAssetPath
#include "util/PlaceholderString.h"            // for PlaceholderString
#include "util/i18n.h"                         // for FS, _F
#include "vertexnote/geometry/GeometryElement.h"
#include "vertexnote/io/GeometryXoppMetadata.h"

#include "config.h"  // for FILE_FORMAT_VERSION
#include "filesystem.h"


static constexpr auto& TAG_NAMES = vn::xml_tags::NAMES;
using TagType = vn::xml_tags::Type;

SaveHandler::SaveHandler() {
    this->firstPdfPageVisited = false;
    this->attachBgId = 1;
}

void SaveHandler::prepareSave(const Document* doc, const fs::path& target) {
    if (this->root) {
        // cleanup old data
        backgroundImages.clear();
    }

    this->firstPdfPageVisited = false;
    this->attachBgId = 1;

    root.reset(new XmlNode(TAG_NAMES[TagType::XOURNAL]));
    root->setAttrib(vn::io::XoppNamespaceAttr, vn::io::XoppNamespaceUri);

    writeHeader();

    const auto& preview = doc->getPreviewPngData();
    if (!preview.empty()) {
        auto* image = new XmlImageNode(TAG_NAMES[TagType::PREVIEW]);
        image->setImage(preview);
        this->root->addChild(image);
    }

    for (size_t i = 0; i < doc->getPageCount(); i++) {
        PageRef p = doc->getPage(i);
        p->getBackgroundImage().clearSaveState();
    }

    for (size_t i = 0; i < doc->getPageCount(); i++) {
        PageRef p = doc->getPage(i);
        visitPage(root.get(), p, doc, static_cast<int>(i), target);
    }
}

void SaveHandler::writeHeader() {
    this->root->setAttrib(vn::xml_attrs::CREATOR_STR, PROJECT_STRING);
    this->root->setAttrib(vn::xml_attrs::FILEVERSION_STR, FILE_FORMAT_VERSION);
    this->root->addChild(new XmlTextNode(TAG_NAMES[TagType::TITLE],
                                         std::string{"VertexNote document - see "} + PROJECT_HOMEPAGE_URL));
}

auto SaveHandler::getColorStr(Color c, unsigned char alpha) -> std::string {
    char str[10];
    sprintf(str, "#%08" PRIx32, uint32_t(c) << 8U | alpha);
    std::string color(str);
    return color;
}

void SaveHandler::writeTimestamp(XmlAudioNode* xmlAudioNode, const AudioElement* audioElement) {
    if (!audioElement->getAudioFilename().empty()) {
        /** set stroke timestamp value to the XmlPointNode */
        xmlAudioNode->setAttrib(vn::xml_attrs::TIMESTAMP_STR, audioElement->getTimestamp());
        auto audioFilename = audioElement->getAudioFilename().generic_u8string();
        xmlAudioNode->setAttrib(vn::xml_attrs::AUDIO_FILENAME_STR, audioFilename);
    }
}

void SaveHandler::visitStroke(XmlPointNode* stroke, const Stroke* s) {
    StrokeTool t = s->getToolType();

    unsigned char alpha = 0xff;

    if (t >= StrokeTool::NAMES.size()) {
        std::cerr << "Unknown StrokeTool::Value: " << static_cast<unsigned int>(t) << '\n';
        t = StrokeTool::PEN;
    }

    stroke->setAttrib(vn::xml_attrs::TOOL_STR, StrokeTool::NAMES[t]);

    if (t == StrokeTool::PEN) {
        writeTimestamp(stroke, s);
    } else if (t == StrokeTool::HIGHLIGHTER) {
        alpha = 0x7f;
    }

    stroke->setAttrib(vn::xml_attrs::COLOR_STR, getColorStr(s->getColor(), alpha).c_str());

    const auto& pts = s->getPointVector();

    stroke->setPoints(pts);

    if (s->hasPressure()) {
        std::vector<double> values;
        values.reserve(pts.size() + 1);
        values.emplace_back(s->getWidth());
        std::transform(pts.begin(), pts.end() - 1, std::back_inserter(values), [](const Point& p) { return p.z; });
        stroke->setAttrib(vn::xml_attrs::WIDTH_STR, std::move(values));
    } else {
        stroke->setAttrib(vn::xml_attrs::WIDTH_STR, s->getWidth());
    }

    visitStrokeExtended(stroke, s);
}

/**
 * Export the fill attributes
 */
void SaveHandler::visitStrokeExtended(XmlPointNode* stroke, const Stroke* s) {
    if (s->getFill() != -1) {
        stroke->setAttrib(vn::xml_attrs::FILL_STR, s->getFill());
    }

    StrokeCapStyle capStyle = s->getStrokeCapStyle();

    if (capStyle >= StrokeCapStyle::NAMES.size()) {
        std::cerr << "Unknown stroke cap type: " << static_cast<int>(capStyle) << '\n';
        capStyle = StrokeCapStyle::ROUND;
    }

    stroke->setAttrib(vn::xml_attrs::CAPSTYLE_STR, StrokeCapStyle::NAMES[capStyle]);

    if (s->getLineStyle().hasDashes()) {
        stroke->setAttrib(vn::xml_attrs::STYLE_STR, StrokeStyle::formatStyle(s->getLineStyle()));
    }
}

void SaveHandler::visitLayer(XmlNode* page, const Layer* l) {
    auto* layer = new XmlNode(TAG_NAMES[TagType::LAYER]);
    page->addChild(layer);
    if (l->hasName()) {
        layer->setAttrib(vn::xml_attrs::NAME_STR, l->getName().c_str());
    }

    for (const auto& e: l->getElementsView()) {
        if (e->getType() == ELEMENT_STROKE) {
            auto* s = dynamic_cast<const Stroke*>(e);
            auto* stroke = new XmlPointNode(TAG_NAMES[TagType::STROKE]);
            layer->addChild(stroke);
            visitStroke(stroke, s);
        } else if (e->getType() == ELEMENT_TEXT) {
            const Text* t = dynamic_cast<const Text*>(e);
            if (t->getText().empty()) {
                std::cerr << "Trying to save an empty Text element. Discarding it!\n";
                continue;
            }
            auto* text = new XmlTextNode(TAG_NAMES[TagType::TEXT], t->getText());
            layer->addChild(text);

            const NoteFont& f = t->getFont();

            text->setAttrib(vn::xml_attrs::FONT_STR, f.getName().c_str());
            text->setAttrib(vn::xml_attrs::SIZE_STR, f.getSize());
            text->setAttrib(vn::xml_attrs::X_COORD_STR, t->getX());
            text->setAttrib(vn::xml_attrs::Y_COORD_STR, t->getY());
            text->setAttrib(vn::xml_attrs::COLOR_STR, getColorStr(t->getColor()).c_str());

            writeTimestamp(text, t);
        } else if (e->getType() == ELEMENT_IMAGE) {
            auto* i = dynamic_cast<const Image*>(e);
            auto* image = new XmlImageNode(TAG_NAMES[TagType::IMAGE]);
            layer->addChild(image);

            image->setImage(std::string_view(reinterpret_cast<const char*>(i->getRawData()), i->getRawDataLength()));

            image->setAttrib(vn::xml_attrs::LEFT_POS_STR, i->getX());
            image->setAttrib(vn::xml_attrs::TOP_POS_STR, i->getY());
            image->setAttrib(vn::xml_attrs::RIGHT_POS_STR, i->getX() + i->getElementWidth());
            image->setAttrib(vn::xml_attrs::BOTTOM_POS_STR, i->getY() + i->getElementHeight());
        } else if (e->getType() == ELEMENT_TEXIMAGE) {
            auto* i = dynamic_cast<const TexImage*>(e);
            auto* image = new XmlTexNode(TAG_NAMES[TagType::TEXIMAGE], std::string(i->getBinaryData()));
            layer->addChild(image);

            image->setAttrib(vn::xml_attrs::TEXT_STR, i->getText().c_str());
            image->setAttrib(vn::xml_attrs::LEFT_POS_STR, i->getX());
            image->setAttrib(vn::xml_attrs::TOP_POS_STR, i->getY());
            image->setAttrib(vn::xml_attrs::RIGHT_POS_STR, i->getX() + i->getElementWidth());
            image->setAttrib(vn::xml_attrs::BOTTOM_POS_STR, i->getY() + i->getElementHeight());
        } else if (e->getType() == ELEMENT_GEOMETRY) {
            auto* geometry = dynamic_cast<const vn::geom::GeometryElement*>(e);
            auto fallbacks = geometry->makeStrokeFallbacks();
            fallbacks.erase(std::remove_if(fallbacks.begin(), fallbacks.end(),
                                           [](const auto& fallback) {
                                               return !fallback || fallback->getPointCount() < 2;
                                           }),
                            fallbacks.end());
            if (fallbacks.empty()) {
                std::cerr << "Trying to save an empty Geometry element. Discarding it!\n";
                continue;
            }
            const auto metadata = vn::io::serializeGeometryStrokeMetadata(geometry->geometry());
            for (std::size_t index = 0; index < fallbacks.size(); ++index) {
                auto* stroke = new XmlPointNode(TAG_NAMES[TagType::STROKE]);
                layer->addChild(stroke);
                visitStroke(stroke, fallbacks[index].get());
                if (index == 0U) {
                    stroke->setAttrib(vn::io::GeometryFormatAttr, metadata.format);
                    stroke->setAttrib(vn::io::GeometryObjectIdAttr, metadata.objectId);
                    stroke->setAttrib(vn::io::GeometryVerticesAttr, metadata.vertices);
                    stroke->setAttrib(vn::io::GeometryEdgesAttr, metadata.edges);
                    stroke->setAttrib(vn::io::GeometryFacesAttr, metadata.faces);
                    stroke->setAttrib(vn::io::GeometryConstraintsAttr, metadata.constraints);
                } else {
                    stroke->setAttrib(vn::io::GeometryFallbackPartAttr, "true");
                }
            }
        }
    }
}

void SaveHandler::visitPage(XmlNode* root, ConstPageRef p, const Document* doc, int id, const fs::path& target) {
    auto* page = new XmlNode(TAG_NAMES[TagType::PAGE]);
    root->addChild(page);
    page->setAttrib(vn::xml_attrs::WIDTH_STR, p->getWidth());
    page->setAttrib(vn::xml_attrs::HEIGHT_STR, p->getHeight());

    auto* background = new XmlNode(TAG_NAMES[TagType::BACKGROUND]);
    page->addChild(background);

    writeBackgroundName(background, p);

    using vn::xml_attrs::BackgroundType;
    using vn::xml_attrs::Domain;

    if (p->getBackgroundType().isPdfPage()) {
        /**
         * ATTENTION! The original xournal can only read the XML if the attributes are in the right order!
         * DO NOT CHANGE THE ORDER OF THE ATTRIBUTES!
         */

        background->setAttrib(vn::xml_attrs::TYPE_STR, BackgroundType::NAMES[BackgroundType::PDF]);
        if (!firstPdfPageVisited) {
            firstPdfPageVisited = true;

            if (doc->isAttachPdf()) {
                background->setAttrib(vn::xml_attrs::DOMAIN_STR, Domain::NAMES[Domain::ATTACH]);
                // LoadHandler resolves attachments relative to the file being written, not to its old location
                auto filepath = target;
                filepath += ".bg.pdf";
                background->setAttrib(vn::xml_attrs::FILENAME_STR, "bg.pdf");

                std::string errorMessage;
                // A leftover attachment of another document must not be picked up as our background
                if (doc->getFilepath() != target || !exists(filepath)) {
                    doc->getPdfDocument().save(filepath, &errorMessage);
                }

                if (!errorMessage.empty()) {
                    if (!this->errorMessage.empty()) {
                        this->errorMessage += "\n";
                    }
                    this->errorMessage +=
                            FS(_F("Could not write background \"{1}\", {2}") % filepath.u8string() % errorMessage);
                }
            } else {
                // "absolute" just means path. For backward compatibility, it is hard to change the word
                background->setAttrib(vn::xml_attrs::DOMAIN_STR, Domain::NAMES[Domain::ABSOLUTE]);
                auto normalizedPath = Util::normalizeAssetPath(doc->getPdfFilepath(), target.parent_path(),
                                                               doc->getPathStorageMode());
                background->setAttrib(vn::xml_attrs::FILENAME_STR, normalizedPath.c_str());
            }
        }
        background->setAttrib(vn::xml_attrs::PAGE_NUMBER_STR, p->getPdfPageNr() + 1);
    } else if (p->getBackgroundType().isImagePage()) {
        background->setAttrib(vn::xml_attrs::TYPE_STR, BackgroundType::NAMES[BackgroundType::PIXMAP]);

        int cloneId = p->getBackgroundImage().getCloneId();
        if (cloneId != -1) {
            background->setAttrib(vn::xml_attrs::DOMAIN_STR, Domain::NAMES[Domain::CLONE]);
            auto filename = std::to_string(cloneId);
            background->setAttrib(vn::xml_attrs::FILENAME_STR, filename);
        } else if (p->getBackgroundImage().isAttached() && p->getBackgroundImage().hasLoadedImage()) {
            auto filename = std::string("bg_") + std::to_string(this->attachBgId++) + ".png";
            background->setAttrib(vn::xml_attrs::DOMAIN_STR, Domain::NAMES[Domain::ATTACH]);
            background->setAttrib(vn::xml_attrs::FILENAME_STR, filename);

            // Store the changed info to update the document in updateDocumentInfo()
            backgroundImages.emplace_back(ImageInfo{p->getBackgroundImage(), fs::path(filename), id});
        } else {
            // "absolute" just means path. For backward compatibility, it is hard to change the word
            background->setAttrib(vn::xml_attrs::DOMAIN_STR, Domain::NAMES[Domain::ABSOLUTE]);
            auto normalizedPath = Util::normalizeAssetPath(p->getBackgroundImage().getFilepath(), target.parent_path(),
                                                           doc->getPathStorageMode());
            background->setAttrib(vn::xml_attrs::FILENAME_STR, normalizedPath.c_str());

            // Store the changed info to update the document in updateDocumentInfo()
            backgroundImages.emplace_back(ImageInfo{p->getBackgroundImage(), std::nullopt, id});
        }
    } else {
        writeSolidBackground(background, p);
    }

    // no layer, but we need to write one layer, else the old Xournal cannot read the file
    if (p->getLayerCount() == 0) {
        auto* layer = new XmlNode(TAG_NAMES[TagType::LAYER]);
        page->addChild(layer);
    }

    for (const Layer* l: p->getLayersView()) {
        visitLayer(page, l);
    }
}

void SaveHandler::writeSolidBackground(XmlNode* background, ConstPageRef p) {
    using vn::xml_attrs::BackgroundType;
    background->setAttrib(vn::xml_attrs::TYPE_STR, BackgroundType::NAMES[BackgroundType::SOLID]);
    background->setAttrib(vn::xml_attrs::COLOR_STR, getColorStr(p->getBackgroundColor()));
    background->setAttrib(vn::xml_attrs::STYLE_STR,
                          PageTypeHandler::getStringForPageTypeFormat(p->getBackgroundType().format));

    // Not compatible with Xournal, so the background needs
    // to be changed to a basic one!
    if (!p->getBackgroundType().config.empty()) {
        background->setAttrib(vn::xml_attrs::CONFIG_STR, p->getBackgroundType().config);
    }
}

void SaveHandler::writeBackgroundName(XmlNode* background, ConstPageRef p) {
    if (p->backgroundHasName()) {
        background->setAttrib(vn::xml_attrs::NAME_STR, p->getBackgroundName());
    }
}

void SaveHandler::saveTo(const fs::path& filepath, ProgressListener* listener) {
    // Write to a temporary sibling first: a crash or a full disk must never destroy the previous version.
    std::error_code ec;
    fs::path destination = fs::is_symlink(filepath, ec) ? fs::canonical(filepath, ec) : filepath;
    if (destination.empty()) {
        destination = filepath;
    }
    fs::path temporary = destination;
    temporary += ".tmp~";

    GzOutputStream out(temporary);

    if (!out.getLastError().empty()) {
        this->errorMessage = out.getLastError();
        return;
    }

    saveTo(&out, filepath, listener);

    out.close();

    if (!out.getLastError().empty()) {
        if (!this->errorMessage.empty()) {
            this->errorMessage += "\n";
        }
        this->errorMessage += out.getLastError();
        fs::remove(temporary, ec);
        return;
    }

    if (const auto previous = fs::status(destination, ec); !ec && fs::exists(previous)) {
        fs::permissions(temporary, previous.permissions(), ec);
    }
    fs::rename(temporary, destination, ec);
    if (ec) {
        if (!this->errorMessage.empty()) {
            this->errorMessage += "\n";
        }
        this->errorMessage += FS(_F("Could not replace \"{1}\": {2}") % destination.u8string() % ec.message());
        fs::remove(temporary, ec);
    }
}

void SaveHandler::saveTo(OutputStream* out, const fs::path& filepath, ProgressListener* listener) {
    out->write("<?xml version=\"1.0\" standalone=\"no\"?>\n");
    root->writeOut(out, listener);

    for (const auto& info: backgroundImages) {
        if (info.newPath) {
            auto tmpfn = (fs::path(filepath) += ".") += info.newPath.value();
            if (!saveBackgroundImagePng(info.image, tmpfn)) {
                if (!this->errorMessage.empty()) {
                    this->errorMessage += "\n";
                }

                this->errorMessage +=
                        FS(_F("Could not write background \"{1}\". Continuing anyway.") % tmpfn.u8string());
            }
        }
    }
}

void SaveHandler::updateDocumentInfo(Document* doc) {
    for (auto& info: backgroundImages) {
        if (info.newPath) {
            info.image.setFilepath(std::move(info.newPath.value()));
        }
        info.image.setCloneId(info.newId);
    }
    backgroundImages.clear();
}


auto SaveHandler::getErrorMessage() -> const std::string& { return this->errorMessage; }
