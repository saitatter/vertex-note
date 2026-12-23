/*
 * VertexNote
 *
 * This file is part of the Xournal UnitTests
 *
 * @author VertexNote Team
 * https://github.com/vertex-note/vertex-note
 *
 * @license GNU GPLv2 or later
 */

#include <QApplication>
#include <QSettings>
#include <QTemporaryDir>
#include <clocale>
#include <iostream>
#include <locale>
#include <stdexcept>

#include <config-test.h>
#include <gtest/gtest.h>

namespace {

void initTestLocalisation() {
    setlocale(LC_NUMERIC, "C");
    try {
        std::locale::global(std::locale(""));
    } catch (const std::runtime_error& e) {
        std::cerr << "VertexNote tests: System default locale could not be set: " << e.what() << '\n';
    }
    std::cout.imbue(std::locale());
}

}  // namespace

class TestEnvironment: public ::testing::Environment {
public:
    virtual void SetUp() {
        std::cout << "Setting up localisation for tests" << std::endl;
        initTestLocalisation();
    }
};

int main(int argc, char* argv[]) {
    ::testing::InitGoogleTest(&argc, argv);
    if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
        qputenv("QT_QPA_PLATFORM", QByteArrayLiteral("offscreen"));
    }
    QApplication app(argc, argv);
    // Tests must not touch the settings of the user.
    const QTemporaryDir settingsDir;
    if (!settingsDir.isValid()) {
        std::cerr << "VertexNote tests: cannot create a directory for settings\n";
        return 1;
    }
    QSettings::setDefaultFormat(QSettings::IniFormat);
    QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, settingsDir.path());
    // gtest takes ownership of the TestEnvironment ptr - we don't delete it.
    ::testing::AddGlobalTestEnvironment(new TestEnvironment);
    return RUN_ALL_TESTS();
}
