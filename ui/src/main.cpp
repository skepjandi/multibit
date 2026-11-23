#include "DaemonClient.h"
#include "Desktop.h"
#include "Tray.h"

#include <QApplication>
#include <QFont>
#include <QFontDatabase>
#include <QIcon>
#include <QProcess>
#include <QTimer>
#include <QCoreApplication>
#include <QFileInfo>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickStyle>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("openwindow"));
    app.setOrganizationName(QStringLiteral("openwindow"));
    // IBM Plex (SIL OFL 1.1) ships inside the binary so the look is identical on every OS.
    for (const char *face : {"Mono-Regular", "Mono-Medium", "Mono-SemiBold", "Sans-Regular",
                             "Sans-Medium", "Sans-SemiBold"}) {
        QFontDatabase::addApplicationFont(
            QStringLiteral(":/qt/qml/OWStyle/qml/style/fonts/IBMPlex%1.ttf").arg(QLatin1String(face)));
    }
    app.setWindowIcon(QIcon(QStringLiteral(":/qt/qml/OpenWindow/qml/icons/openwindow-512.png")));
    QFont base(QStringLiteral("IBM Plex Sans"));
    base.setPixelSize(13);
    app.setFont(base);

    // OWStyle draws every control itself; Basic fills in anything it does not override.
    if (qEnvironmentVariableIsEmpty("QT_QUICK_CONTROLS_STYLE")) {
        QQuickStyle::setStyle(QStringLiteral("OWStyle"));
        QQuickStyle::setFallbackStyle(QStringLiteral("Basic"));
    }

    DaemonClient client;
    Desktop desktop;
    Tray tray;
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty(QStringLiteral("daemon"), &client);
    engine.rootContext()->setContextProperty(QStringLiteral("desktop"), &desktop);
    engine.rootContext()->setContextProperty(QStringLiteral("tray"), &tray);
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    engine.loadFromModule("OpenWindow", "Main");

    // A packaged install ships `openwindowd` next to this executable. If the daemon is not
    // answering shortly after launch, start it so a double-clicked app works out of the box.
    // Development builds have no sibling daemon, so this does nothing there.
    if (qEnvironmentVariableIsEmpty("OPENWINDOW_NO_AUTOSTART")) {
#ifdef Q_OS_WIN
        const QString daemonName = QStringLiteral("openwindowd.exe");
#else
        const QString daemonName = QStringLiteral("openwindowd");
#endif
        const QString daemonPath = QCoreApplication::applicationDirPath() + QLatin1Char('/') + daemonName;
        if (QFileInfo::exists(daemonPath)) {
            QTimer::singleShot(1500, &app, [&client, daemonPath] {
                if (!client.connected())
                    QProcess::startDetached(daemonPath, {});
            });
        }
    }
    return app.exec();
}
