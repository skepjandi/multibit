#pragma once

#include <QDesktopServices>
#include <QFileInfo>
#include <QObject>
#include <QUrl>

// Small desktop helpers QML cannot do itself.
class Desktop : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    // Opens `path` (or its parent directory when it is a file) in the system file manager.
    Q_INVOKABLE bool openFolder(const QString &path) const
    {
        const QFileInfo info(path);
        const QString dir = info.isDir() ? info.absoluteFilePath() : info.absolutePath();
        return QDesktopServices::openUrl(QUrl::fromLocalFile(dir));
    }
};
