/*
 * VertexNote
 *
 * Qt shell bootstrap entry point.
 */

#include <QApplication>
#include <QCoreApplication>
#include <QIcon>
#include <QSettings>
#include <QStandardPaths>
#include <QString>
#include <QTemporaryDir>
#include <QTimer>
#include <array>
#include <clocale>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string_view>

#include "control/CrashHandler.h"

#include "QtAppShell.h"
#include "QtMainWindow.h"
#include "config-paths.h"
#include "config.h"

namespace {

[[nodiscard]] auto hasArgument(int argc, char* argv[], std::string_view wanted) -> bool {
    for (int index = 1; index < argc; ++index) {
        if (std::string_view(argv[index]) == wanted) {
            return true;
        }
    }
    return false;
}

[[nodiscard]] auto triggerSmokeCommand(vn::ui::common::ICommandHost* commandHost, std::string_view commandId) -> bool {
    if (!commandHost || !commandHost->hasCommand(commandId)) {
        return false;
    }
    commandHost->triggerCommand(commandId);
    return true;
}

[[nodiscard]] auto run3DWorkspaceSmoke(QtAppShell& shell) -> bool {
    auto* commandHost = shell.commandHost();
    for (const auto commandId: std::array{std::string_view("view.workspace-3d"),
                                          std::string_view("geometry.create-3d-vertex"),
                                          std::string_view("geometry.create-3d-edge"),
                                          std::string_view("geometry.create-3d-box"),
                                          std::string_view("geometry.project-3d-isometric"),
                                          std::string_view("geometry.project-3d-front"),
                                          std::string_view("geometry.project-3d-top"),
                                          std::string_view("geometry.nudge-z-up"),
                                          std::string_view("geometry.nudge-z-down")}) {
        if (!triggerSmokeCommand(commandHost, commandId)) {
            return false;
        }
    }
    return true;
}

void printHelp() {
    std::cout << "Usage: vertex-note-qt-shell [OPTION] [FILE]\n"
                 "Take handwritten notes, annotate PDFs and draw precise geometry.\n\n"
                 "  FILE       document or PDF to open\n"
                 "  --help     show this help and exit\n"
                 "  --version  show the version and exit\n";
}

/// Must not be taken from argv, which cannot represent all paths on Windows.
[[nodiscard]] auto documentArgument() -> std::optional<std::filesystem::path> {
    for (const QString& argument: QCoreApplication::arguments().mid(1)) {
        if (!argument.startsWith(QLatin1Char('-'))) {
            return std::filesystem::path(argument.toStdU16String());
        }
    }
    return std::nullopt;
}

}  // namespace

auto main(int argc, char* argv[]) -> int {
    if (hasArgument(argc, argv, "--help")) {
        printHelp();
        return 0;
    }
    if (hasArgument(argc, argv, "--version")) {
        std::cout << PROJECT_STRING << std::endl;
        return 0;
    }

    installCrashHandlers();

    const bool smokeTest = hasArgument(argc, argv, "--smoke-test");
    if (smokeTest && qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
        qputenv("QT_QPA_PLATFORM", QByteArrayLiteral("offscreen"));
    }

    QApplication app(argc, argv);
    // Qt activates the language of the system. Libraries such as Lua need a point as decimal separator nevertheless.
    std::setlocale(LC_NUMERIC, "C");
    app.setApplicationName("VertexNote");
    app.setOrganizationName("VertexNote");
    app.setApplicationDisplayName("VertexNote");
    app.setWindowIcon(QIcon(QString::fromUtf8(PROJECT_SOURCE_DIR) +
                            QStringLiteral("/ui/pixmaps/app.vertexnote.VertexNote.svg")));

    std::unique_ptr<QTemporaryDir> smokeSettingsDir;
    if (smokeTest) {
        smokeSettingsDir = std::make_unique<QTemporaryDir>();
        if (!smokeSettingsDir->isValid()) {
            return 2;
        }
        QStandardPaths::setTestModeEnabled(true);
        QSettings::setDefaultFormat(QSettings::IniFormat);
        QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, smokeSettingsDir->path());
    }

    QtAppShell shell;
    if (smokeTest) {
        shell.setPersistentUiStateSavingEnabled(false);
    }
    shell.showMainWindow();
    if (const auto path = documentArgument()) {
        // Errors are shown in a dialog, which needs a running event loop.
        QTimer::singleShot(0, &app, [&shell, path = *path]() { shell.openDocument(path); });
    }

    if (smokeTest) {
        QTimer::singleShot(0, &app, [&shell]() {
            const auto* window = static_cast<const QtMainWindow*>(shell.nativeMainWindowHandle());
            std::cout << "Window title: " << window->windowTitle().toStdString() << std::endl;
            const bool ok = run3DWorkspaceSmoke(shell);
            QTimer::singleShot(250, QCoreApplication::instance(), [ok]() {
                QCoreApplication::exit(ok ? 0 : 3);
            });
        });
    }

    return QApplication::exec();
}
