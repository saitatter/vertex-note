/*
 * VertexNote unit tests
 */

#include <locale>
#include <string>

#include <gtest/gtest.h>

#include "control/xojfile/LoadHandler.h"
#include "control/xojfile/SaveHandler.h"
#include "model/Document.h"
#include "model/Layer.h"
#include "model/NotePage.h"
#include "util/PathUtil.h"
#include "vertexnote/geometry/GeometryElement.h"
#include "vertexnote/io/GeometryXoppMetadata.h"

using vn::geom::ConstraintKind;
using vn::geom::EdgeKind;
using vn::geom::GeometryObject;
using vn::geom::Vec2;
using vn::geom::Vec3;
using vn::geom::VertexFlags;

TEST(VertexNoteGeometryXoppMetadata, roundTripsObjectGraph) {
    GeometryObject object(42);
    auto a = object.addVertexWithId(10, Vec2{1.25, 2.5}, VertexFlags::Explicit);
    auto b = object.addVertexWithId(20, Vec2{5.0, 2.5}, VertexFlags::Locked);
    auto c = object.addVertexWithId(25, Vec2{5.0, 6.5}, VertexFlags::Explicit);
    auto edge = object.addEdgeWithId(30, EdgeKind::Line, a, b);
    object.addEdgeWithId(31, EdgeKind::Line, b, c);
    object.addEdgeWithId(32, EdgeKind::Line, c, a);
    object.addFaceWithId(35, {a, b, c}, 88);
    object.addConstraintWithId(40, ConstraintKind::FixedLength, {a, b}, {edge}, 3.75);

    const auto metadata = vn::io::serializeGeometryStrokeMetadata(object);
    std::string error;
    auto restored = vn::io::parseGeometryStrokeMetadata(metadata, &error);

    ASSERT_TRUE(restored.has_value()) << error;
    EXPECT_EQ(restored->objectId(), 42U);
    ASSERT_NE(restored->vertex(10), nullptr);
    ASSERT_NE(restored->vertex(20), nullptr);
    ASSERT_NE(restored->edge(30), nullptr);
    ASSERT_NE(restored->face(35), nullptr);
    ASSERT_NE(restored->constraint(40), nullptr);
    EXPECT_DOUBLE_EQ(restored->vertex(10)->position.x, 1.25);
    EXPECT_EQ(restored->vertex(20)->flags, VertexFlags::Locked);
    EXPECT_EQ(restored->edge(30)->kind, EdgeKind::Line);
    EXPECT_EQ(restored->face(35)->fill, 88);
    EXPECT_EQ(restored->face(35)->vertices.size(), 3U);
    EXPECT_DOUBLE_EQ(restored->constraint(40)->value, 3.75);
}

TEST(VertexNoteGeometryXoppMetadata, ignoresLanguageOfSystem) {
    struct GermanNumbers: std::numpunct<char> {
        char do_decimal_point() const override { return ','; }
        char do_thousands_sep() const override { return '.'; }
        std::string do_grouping() const override { return "\3"; }
    };

    GeometryObject object(1234567);
    object.addVertexWithId(12345, Vec2{1234.5, 0.25}, VertexFlags::Explicit);
    const auto expected = vn::io::serializeGeometryStrokeMetadata(object);

    const auto previous = std::locale::global(std::locale(std::locale::classic(), new GermanNumbers));
    const auto actual = vn::io::serializeGeometryStrokeMetadata(object);
    std::locale::global(previous);

    EXPECT_EQ(actual.objectId, "1234567");
    EXPECT_EQ(actual.vertices.substr(0, 18), "12345,1234.5,0.25,");
    EXPECT_EQ(actual.vertices, expected.vertices);
}

TEST(VertexNoteGeometryXoppMetadata, roundTrips3DModelCoordinates) {
    GeometryObject object(42);
    const auto a = object.addVertex3DWithId(10, Vec3{1.0, 2.0, 3.0}, Vec2{20.0, 30.0}, VertexFlags::Explicit);
    const auto b = object.addVertex3DWithId(20, Vec3{5.0, 7.0, 11.0}, Vec2{40.0, 50.0}, VertexFlags::Explicit);
    object.addEdgeWithId(30, EdgeKind::Line, a, b);

    const auto metadata = vn::io::serializeGeometryStrokeMetadata(object);
    std::string error;
    auto restored = vn::io::parseGeometryStrokeMetadata(metadata, &error);

    ASSERT_TRUE(restored.has_value()) << error;
    ASSERT_NE(restored->vertex(10), nullptr);
    EXPECT_DOUBLE_EQ(restored->vertex(10)->position.x, 20.0);
    EXPECT_DOUBLE_EQ(restored->vertex(10)->modelPosition.x, 1.0);
    EXPECT_DOUBLE_EQ(restored->vertex(10)->modelPosition.y, 2.0);
    EXPECT_DOUBLE_EQ(restored->vertex(10)->modelPosition.z, 3.0);
    EXPECT_DOUBLE_EQ(restored->vertex(20)->modelPosition.z, 11.0);
}

TEST(VertexNoteGeometryXoppMetadata, roundTripsConstructionLineKind) {
    GeometryObject object(42);
    auto a = object.addVertexWithId(10, Vec2{1.0, 1.0}, VertexFlags::Explicit);
    auto b = object.addVertexWithId(20, Vec2{9.0, 3.0}, VertexFlags::Explicit);
    object.addEdgeWithId(30, EdgeKind::ConstructionLine, a, b);

    const auto metadata = vn::io::serializeGeometryStrokeMetadata(object);
    std::string error;
    auto restored = vn::io::parseGeometryStrokeMetadata(metadata, &error);

    ASSERT_TRUE(restored.has_value()) << error;
    ASSERT_NE(restored->edge(30), nullptr);
    EXPECT_EQ(restored->edge(30)->kind, EdgeKind::ConstructionLine);
}

TEST(VertexNoteGeometryXoppMetadata, roundTripsConstructionCircleKind) {
    GeometryObject object(42);
    auto center = object.addVertexWithId(10, Vec2{4.0, 4.0}, VertexFlags::Explicit);
    auto radiusPoint = object.addVertexWithId(20, Vec2{7.0, 4.0}, VertexFlags::Explicit);
    object.addEdgeWithId(30, EdgeKind::ConstructionCircle, radiusPoint, radiusPoint, {center});

    const auto metadata = vn::io::serializeGeometryStrokeMetadata(object);
    std::string error;
    auto restored = vn::io::parseGeometryStrokeMetadata(metadata, &error);

    ASSERT_TRUE(restored.has_value()) << error;
    ASSERT_NE(restored->edge(30), nullptr);
    EXPECT_EQ(restored->edge(30)->kind, EdgeKind::ConstructionCircle);
}

TEST(VertexNoteGeometryXoppMetadata, rejectsUnsupportedFormat) {
    vn::io::GeometryStrokeMetadata metadata;
    metadata.format = "geometry-v99";
    metadata.objectId = "42";

    std::string error;
    auto restored = vn::io::parseGeometryStrokeMetadata(metadata, &error);

    EXPECT_FALSE(restored.has_value());
    EXPECT_FALSE(error.empty());
}

TEST(VertexNoteGeometryXoppMetadata, savesAndLoadsGeometryElementThroughXoppStrokeFallback) {
    Document document(nullptr);
    auto page = std::make_shared<NotePage>(200.0, 200.0);
    auto object = GeometryObject(42);
    auto a = object.addVertexWithId(10, Vec2{1.0, 2.0});
    auto b = object.addVertexWithId(20, Vec2{5.0, 7.0});
    auto c = object.addVertexWithId(30, Vec2{5.0, 2.0});
    object.addLine(a, b);
    object.addLine(b, c);
    object.addLine(c, a);
    object.addFaceWithId(40, {a, b, c}, 112);

    auto geometry = std::make_unique<vn::geom::GeometryElement>(std::move(object));
    geometry->setStrokeWidth(2.5);
    geometry->setColor(Colors::red);
    page->getSelectedLayer()->addElement(std::move(geometry));
    document.addPage(page);

    const auto outputPath = Util::getTmpDirSubfolder() / "vertexnote-geometry-roundtrip.xopp";
    SaveHandler saver;
    saver.prepareSave(&document, outputPath);
    saver.saveTo(outputPath);

    auto loaded = LoadHandler().loadDocument(outputPath);
    ASSERT_EQ(loaded->getPageCount(), 1U);
    auto loadedElements = loaded->getPage(0)->getSelectedLayer()->getElementsView();
    ASSERT_EQ(loadedElements.size(), 1U);

    const auto* loadedGeometry = dynamic_cast<const vn::geom::GeometryElement*>(loadedElements.front());
    ASSERT_NE(loadedGeometry, nullptr);
    EXPECT_EQ(loadedGeometry->getType(), ELEMENT_GEOMETRY);
    EXPECT_DOUBLE_EQ(loadedGeometry->getStrokeWidth(), 2.5);
    EXPECT_EQ(loadedGeometry->getColor(), Colors::red);
    EXPECT_EQ(loadedGeometry->geometry().objectId(), 42U);
    ASSERT_NE(loadedGeometry->geometry().vertex(10), nullptr);
    ASSERT_NE(loadedGeometry->geometry().face(40), nullptr);
    EXPECT_DOUBLE_EQ(loadedGeometry->geometry().vertex(10)->position.x, 1.0);
    EXPECT_DOUBLE_EQ(loadedGeometry->geometry().vertex(20)->position.y, 7.0);
    EXPECT_EQ(loadedGeometry->geometry().face(40)->fill, 112);
}

TEST(VertexNoteGeometryXoppMetadata, rejectsInconsistentGraphWithoutThrowing) {
    const auto expectRejected = [](const std::string& vertices, const std::string& edges,
                                   const std::string& constraints) {
        vn::io::GeometryStrokeMetadata metadata;
        metadata.format = vn::io::GeometryFormatV1;
        metadata.objectId = "42";
        metadata.vertices = vertices;
        metadata.edges = edges;
        metadata.constraints = constraints;
        std::string error;
        std::optional<GeometryObject> restored;
        EXPECT_NO_THROW(restored = vn::io::parseGeometryStrokeMetadata(metadata, &error));
        EXPECT_FALSE(restored.has_value());
        EXPECT_FALSE(error.empty());
    };
    expectRejected("1,0,0,1;1,5,5,1", "", "");
    expectRejected("1,0,0,1", "1,line,1,99,", "");
    expectRejected("1,0,0,1", "", "1,horizontal,1|7,,0");
}
