/*
 * VertexNote
 *
 * Qt shell bootstrap entry point.
 */

#include <QAbstractButton>
#include <QApplication>
#include <QCoreApplication>
#include <QFileOpenEvent>
#include <QIcon>
#include <QMessageBox>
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

/// Runs an action that must ask about unsaved changes, and answers.
/// @return whether the question was shown
template <typename Action>
[[nodiscard]] auto answerUnsavedChanges(QMessageBox::StandardButton answer, Action action) -> bool {
    bool asked = false;
    QTimer::singleShot(0, qApp, [&asked, answer]() {
        if (auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget())) {
            if (auto* button = box->button(answer)) {
                asked = true;
                button->click();
            } else {
                box->reject();
            }
        }
    });
    action();
    return asked;
}

/// The document must have unsaved changes.
[[nodiscard]] auto runUnsavedChangesSmoke(QtAppShell& shell) -> bool {
    auto* window = static_cast<QtMainWindow*>(shell.nativeMainWindowHandle());
    const auto newDocument = [&shell]() { shell.commandHost()->triggerCommand("app.new"); };
    const QString title = window->windowTitle();

    if (!title.endsWith(QLatin1Char('*')) ||
        !answerUnsavedChanges(QMessageBox::Cancel, [window]() { window->close(); }) || !window->isVisible() ||
        !answerUnsavedChanges(QMessageBox::Cancel, newDocument) || window->windowTitle() != title) {
        return false;
    }
    return answerUnsavedChanges(QMessageBox::Discard, newDocument) && !window->windowTitle().endsWith(QLatin1Char('*'));
}

/// macOS does not pass documents from the Finder as arguments.
class FileOpenFilter: public QObject {
public:
    explicit FileOpenFilter(QtAppShell& shell): shell(shell) {}

    auto eventFilter(QObject* watched, QEvent* event) -> bool override {
        if (event->type() != QEvent::FileOpen) {
            return QObject::eventFilter(watched, event);
        }
        const QString file = static_cast<QFileOpenEvent*>(event)->file();
        if (!file.isEmpty()) {
            // Dialogs must not block the delivery of the event.
            QTimer::singleShot(0, this, [this, path = std::filesystem::path(file.toStdU16String())]() {
                this->shell.openDocument(path);
            });
        }
        return true;
    }

private:
    QtAppShell& shell;
};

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
        // Otherwise, a window that closes by mistake ends the test successfully.
        QApplication::setQuitOnLastWindowClosed(false);
    }
    FileOpenFilter fileOpenFilter(shell);
    app.installEventFilter(&fileOpenFilter);
    shell.showMainWindow();
    if (const auto path = documentArgument()) {
        // Errors are shown in a dialog, which needs a running event loop.
        QTimer::singleShot(0, &app, [&shell, path = *path]() { shell.openDocument(path); });
    }

    if (smokeTest) {
        QTimer::singleShot(0, &app, [&shell]() {
            const auto* window = static_cast<const QtMainWindow*>(shell.nativeMainWindowHandle());
            std::cout << "Window title: " << window->windowTitle().toStdString() << std::endl;
            const bool ok = run3DWorkspaceSmoke(shell) && runUnsavedChangesSmoke(shell);
            QTimer::singleShot(250, QCoreApplication::instance(), [ok]() {
                QCoreApplication::exit(ok ? 0 : 3);
            });
        });
    }

    return QApplication::exec();
}
