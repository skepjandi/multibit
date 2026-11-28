#include "DaemonClient.h"
#include "Desktop.h"
#include "Lifecycle.h"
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
#include <QWindow>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("multibit"));
    app.setOrganizationName(QStringLiteral("multibit"));
    // IBM Plex (SIL OFL 1.1) ships inside the binary so the look is identical on every OS.
    for (const char *face : {"Mono-Regular", "Mono-Medium", "Mono-SemiBold", "Sans-Regular",
                             "Sans-Medium", "Sans-SemiBold"}) {
        QFontDatabase::addApplicationFont(
            QStringLiteral(":/qt/qml/OWStyle/qml/style/fonts/IBMPlex%1.ttf").arg(QLatin1String(face)));
    }
    app.setWindowIcon(QIcon(QStringLiteral(":/qt/qml/MultiBit/qml/icons/multibit-512.png")));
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
    Lifecycle lifecycle(&client);
    Tray tray;
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty(QStringLiteral("daemon"), &client);
    engine.rootContext()->setContextProperty(QStringLiteral("desktop"), &desktop);
    engine.rootContext()->setContextProperty(QStringLiteral("tray"), &tray);
    engine.rootContext()->setContextProperty(QStringLiteral("lifecycle"), &lifecycle);
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app,
                     [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    engine.loadFromModule("MultiBit", "Main");

    // With a tray icon, closing the window leaves MultiBit running in the tray (tiling and
    // hotkeys keep working); Quit in the tray or app menu really quits. Activating the app again
    // (Dock icon, Cmd-Tab) brings the window back.
    if (tray.available()) {
        app.setQuitOnLastWindowClosed(false);
        QObject::connect(&app, &QGuiApplication::applicationStateChanged, &app,
                         [&engine](Qt::ApplicationState state) {
                             if (state != Qt::ApplicationActive)
                                 return;
                             for (QObject *root : engine.rootObjects()) {
                                 auto *window = qobject_cast<QWindow *>(root);
                                 if (window && !window->isVisible()) {
                                     window->show();
                                     window->raise();
                                     window->requestActivate();
                                 }
                             }
                         });
    }

    // A packaged install ships `multibitd` next to this executable. If the daemon is not
    // answering shortly after launch, start it so a double-clicked app works out of the box.
    // Development builds have no sibling daemon, so this does nothing there.
    if (qEnvironmentVariableIsEmpty("MULTIBIT_NO_AUTOSTART")) {
#ifdef Q_OS_WIN
        const QString daemonName = QStringLiteral("multibitd.exe");
#else
        const QString daemonName = QStringLiteral("multibitd");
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
