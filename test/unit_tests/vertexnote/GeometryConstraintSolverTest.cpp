/*
 * VertexNote unit tests
 */

#include <gtest/gtest.h>

#include "vertexnote/constraints/GeometryConstraintSolver.h"

using vn::constraints::GeometryConstraintSolver;
using vn::geom::ConstraintKind;
using vn::geom::GeometryObject;
using vn::geom::Vec2;

TEST(VertexNoteGeometryConstraintSolver, appliesHorizontalAndVerticalConstraints) {
    GeometryObject object(42);
    auto a = object.addVertex(Vec2{1.0, 2.0});
    auto b = object.addVertex(Vec2{4.0, 9.0});
    object.addConstraint(ConstraintKind::Horizontal, {a, b});

    GeometryConstraintSolver solver;
    auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(b)->position.y, 2.0);

    object.addConstraint(ConstraintKind::Vertical, {a, b});
    result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(b)->position.x, 1.0);
}

TEST(VertexNoteGeometryConstraintSolver, appliesFixedLengthConstraint) {
    GeometryObject object(42);
    auto a = object.addVertex(Vec2{0.0, 0.0});
    auto b = object.addVertex(Vec2{10.0, 0.0});
    object.addConstraint(ConstraintKind::FixedLength, {a, b}, {}, 4.0);

    GeometryConstraintSolver solver;
    auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(b)->position.x, 4.0);
    EXPECT_DOUBLE_EQ(object.vertex(b)->position.y, 0.0);
}

TEST(VertexNoteGeometryConstraintSolver, appliesParallelAndPerpendicularEdgeConstraints) {
    GeometryObject object(42);
    auto a = object.addVertex(Vec2{0.0, 0.0});
    auto b = object.addVertex(Vec2{4.0, 0.0});
    auto c = object.addVertex(Vec2{1.0, 1.0});
    auto d = object.addVertex(Vec2{2.0, 3.0});
    auto first = object.addLine(a, b);
    auto second = object.addLine(c, d);
    object.addConstraint(ConstraintKind::Parallel, {}, {first, second});

    GeometryConstraintSolver solver;
    auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(d)->position.y, 1.0);

    object.addConstraint(ConstraintKind::Perpendicular, {}, {first, second});
    result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(d)->position.x, 1.0);
}

TEST(VertexNoteGeometryConstraintSolver, parallelAndPerpendicularDoNotTurnEdgesAround) {
    for (const auto kind: {ConstraintKind::Parallel, ConstraintKind::Perpendicular}) {
        GeometryObject object(42);
        auto a = object.addVertex(Vec2{0.0, 0.0});
        auto b = object.addVertex(Vec2{4.0, 0.0});
        auto c = object.addVertex(Vec2{5.0, 5.0});
        // To the left and downwards, against the directions of both constraints.
        auto d = object.addVertex(kind == ConstraintKind::Parallel ? Vec2{2.0, 5.5} : Vec2{5.5, 2.0});
        auto first = object.addLine(a, b);
        auto second = object.addLine(c, d);
        object.addConstraint(kind, {}, {first, second});

        GeometryConstraintSolver solver;
        EXPECT_TRUE(solver.apply(object).changed);
        const auto position = object.vertex(d)->position;
        if (kind == ConstraintKind::Parallel) {
            EXPECT_LT(position.x, 2.5);
            EXPECT_DOUBLE_EQ(position.y, 5.0);
        } else {
            EXPECT_DOUBLE_EQ(position.x, 5.0);
            EXPECT_LT(position.y, 2.5);
        }
    }
}

TEST(VertexNoteGeometryConstraintSolver, iteratesChainedConstraintsUntilStable) {
    GeometryObject object(42);
    auto a = object.addVertex(Vec2{0.0, 0.0});
    auto b = object.addVertex(Vec2{5.0, 4.0});
    auto c = object.addVertex(Vec2{8.0, 9.0});
    object.addConstraint(ConstraintKind::Horizontal, {a, b});
    object.addConstraint(ConstraintKind::Coincident, {b, c});

    GeometryConstraintSolver solver;
    auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_GE(result.iterations, 2U);
    EXPECT_DOUBLE_EQ(object.vertex(b)->position.y, 0.0);
    EXPECT_DOUBLE_EQ(object.vertex(c)->position.y, 0.0);
}

TEST(VertexNoteGeometryConstraintSolver, appliesRadiusConstraintToCircleEdges) {
    GeometryObject object(42);
    const auto center = object.addVertex(Vec2{0.0, 0.0});
    const auto radiusPoint = object.addVertex(Vec2{5.0, 0.0});
    const auto edge = object.addEdge(vn::geom::EdgeKind::ConstructionCircle, radiusPoint, radiusPoint, {center});
    object.addConstraint(ConstraintKind::Radius, {}, {edge}, 3.0);

    GeometryConstraintSolver solver;
    auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(radiusPoint)->position.x, 3.0);
    EXPECT_DOUBLE_EQ(object.vertex(radiusPoint)->position.y, 0.0);
}

TEST(VertexNoteGeometryConstraintSolver, appliesEqualLengthConstraint) {
    GeometryObject object(42);
    const auto a = object.addVertex(Vec2{0.0, 0.0});
    const auto b = object.addVertex(Vec2{4.0, 0.0});
    const auto c = object.addVertex(Vec2{10.0, 0.0});
    const auto d = object.addVertex(Vec2{10.0, 8.0});
    const auto reference = object.addLine(a, b);
    const auto target = object.addLine(c, d);
    object.addConstraint(ConstraintKind::EqualLength, {}, {reference, target});

    GeometryConstraintSolver solver;
    const auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(d)->position.x, 10.0);
    EXPECT_DOUBLE_EQ(object.vertex(d)->position.y, 4.0);
}

TEST(VertexNoteGeometryConstraintSolver, appliesFixedAngleConstraint) {
    GeometryObject object(42);
    const auto a = object.addVertex(Vec2{0.0, 0.0});
    const auto b = object.addVertex(Vec2{0.0, 5.0});
    const auto edge = object.addLine(a, b);
    object.addConstraint(ConstraintKind::FixedAngle, {}, {edge}, 0.0);

    GeometryConstraintSolver solver;
    const auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(b)->position.x, 5.0);
    EXPECT_DOUBLE_EQ(object.vertex(b)->position.y, 0.0);
}

TEST(VertexNoteGeometryConstraintSolver, appliesOnEdgeConstraint) {
    GeometryObject object(42);
    const auto a = object.addVertex(Vec2{0.0, 0.0});
    const auto b = object.addVertex(Vec2{10.0, 0.0});
    const auto point = object.addVertex(Vec2{6.0, 4.0});
    const auto edge = object.addLine(a, b);
    object.addConstraint(ConstraintKind::OnEdge, {point}, {edge});

    GeometryConstraintSolver solver;
    const auto result = solver.apply(object);

    EXPECT_TRUE(result.changed);
    EXPECT_DOUBLE_EQ(object.vertex(point)->position.x, 6.0);
    EXPECT_DOUBLE_EQ(object.vertex(point)->position.y, 0.0);
}
