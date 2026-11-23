#include "DaemonClient.h"
#include "Desktop.h"
#include "Tray.h"

#include <QApplication>
#include <QFont>
#include <QFontDatabase>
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
    return app.exec();
}
