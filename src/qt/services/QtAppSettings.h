/*
 * VertexNote
 *
 * Access to the persistent settings of the Qt application.
 *
 * SPDX-License-Identifier: AGPL-3.0-or-later
 */

#pragma once

#include <QSettings>
#include <QString>

/**
 * All settings must be opened through this class. Unlike QSettings(organization, application), it respects
 * QSettings::setDefaultFormat(), which tests use to stay away from the settings of the user.
 */
class QtAppSettings: public QSettings {
public:
    QtAppSettings():
            QSettings(QSettings::defaultFormat(), QSettings::UserScope, QStringLiteral("VertexNote"),
                      QStringLiteral("VertexNoteQtShell")) {}
};
