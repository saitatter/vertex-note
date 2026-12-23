#include <QByteArray>
#include <QFile>
#include <QFileInfo>
#include <QProcess>
#include <QProcessEnvironment>
#include <QString>
#include <QStringList>
#include <QTemporaryDir>

#include <config-test.h>
#include <gtest/gtest.h>

TEST(VertexNoteQtShellSmoke, launchesOffscreenAndRuns3DWorkspaceCommands) {
#if !defined(VERTEXNOTE_QT_SHELL_EXE)
    GTEST_SKIP() << "Qt shell executable path is not configured";
#else
    const QString executable = QString::fromUtf8(VERTEXNOTE_QT_SHELL_EXE);
    ASSERT_TRUE(QFileInfo::exists(executable)) << executable.toStdString();

    QProcess process;
    auto environment = QProcessEnvironment::systemEnvironment();
    environment.insert(QStringLiteral("QT_QPA_PLATFORM"), QStringLiteral("offscreen"));
    process.setProcessEnvironment(environment);
    process.setProgram(executable);
    // The name has characters that no single legacy code page of Windows covers.
    const std::u8string source = GET_TESTFILE(u8"packaged_xopp/suite.xopp");
    const QTemporaryDir directory;
    ASSERT_TRUE(directory.isValid());
    const QString document = directory.filePath(QStringLiteral(u"noti\u021be \u65e5\u672c.xopp"));
    ASSERT_TRUE(
            QFile::copy(QString::fromUtf8(reinterpret_cast<const char*>(source.data()), std::ssize(source)), document));
    process.setArguments({QStringLiteral("--smoke-test"), document});

    process.start();
    ASSERT_TRUE(process.waitForStarted(10000)) << process.errorString().toStdString();
    ASSERT_TRUE(process.waitForFinished(20000)) << process.errorString().toStdString();

    const QByteArray standardOutput = process.readAllStandardOutput();
    const QByteArray standardError = process.readAllStandardError();
    EXPECT_EQ(process.exitStatus(), QProcess::NormalExit)
            << standardOutput.toStdString() << standardError.toStdString();
    // macOS passes file names in decomposed form.
    const QString output = QString::fromUtf8(standardOutput).normalized(QString::NormalizationForm_C);
    EXPECT_TRUE(output.contains(QFileInfo(document).fileName())) << standardOutput.toStdString();
    EXPECT_EQ(process.exitCode(), 0) << standardOutput.toStdString() << standardError.toStdString();
#endif
}
