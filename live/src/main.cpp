// openwindow-live <path-or-scene:id> [--display N] [--muted] [--mode m] [--parent-pid P]
//
// Renders a video / gif / image / built-in shader scene as a desktop wallpaper, one
// borderless window per target display, behind every other window.
// Exit codes: 0 clean, 2 usage, 3 this session cannot host a wallpaper window.
#include "Placement.h"

#include <QCoreApplication>
#include <QFileInfo>
#include <QGuiApplication>
#include <QQuickView>
#include <QScreen>
#include <QSocketNotifier>
#include <QTextStream>
#include <QTimer>
#include <QUrl>

#include <memory>
#include <vector>

#ifdef Q_OS_WIN
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#else
#include <csignal>
#include <sys/types.h>
#include <unistd.h>
#include <cerrno>
#endif

namespace {

constexpr int kExitUsage = 2;
constexpr int kExitUnsupported = 3;

#ifndef Q_OS_WIN
int g_signalPipe[2] = {-1, -1};
extern "C" void onSignal(int) {
    const char b = 1;
    const ssize_t r = ::write(g_signalPipe[1], &b, 1);
    (void)r;
}
#endif

void usage(const char *why) {
    QTextStream err(stderr);
    if (why) err << "openwindow-live: " << why << "\n";
    err << "usage: openwindow-live <path-or-scene:id> [--display N] [--muted] "
           "[--mode fill|fit|stretch|center|tile] [--parent-pid PID]\n"
           "scenes: scene:aurora scene:matrix scene:waves\n";
}

bool processAlive(qint64 pid) {
#ifdef Q_OS_WIN
    HANDLE h = OpenProcess(SYNCHRONIZE, FALSE, static_cast<DWORD>(pid));
    if (!h) return false;
    const bool alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
    CloseHandle(h);
    return alive;
#else
    return ::kill(static_cast<pid_t>(pid), 0) == 0 || errno == EPERM;
#endif
}

QString kindOf(const QString &source) {
    if (source.startsWith(QLatin1String("scene:"))) return QStringLiteral("scene");
    const QString ext = QFileInfo(source).suffix().toLower();
    if (ext == QLatin1String("gif")) return QStringLiteral("gif");
    static const QStringList videos{"mp4", "mov", "webm", "mkv", "m4v", "avi"};
    if (videos.contains(ext)) return QStringLiteral("video");
    static const QStringList images{"png", "jpg", "jpeg", "bmp", "webp", "tif", "tiff", "heic"};
    if (images.contains(ext)) return QStringLiteral("image");
    return {};
}

}  // namespace

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    QGuiApplication::setApplicationName(QStringLiteral("openwindow-live"));
    QGuiApplication::setQuitOnLastWindowClosed(false);

    QString source;
    QString mode = QStringLiteral("fill");
    int display = -1;
    bool muted = false;
    qint64 parentPid = 0;

    const QStringList args = app.arguments().mid(1);
    for (int i = 0; i < args.size(); ++i) {
        const QString &a = args[i];
        auto next = [&](QString &out) {
            if (i + 1 >= args.size()) return false;
            out = args[++i];
            return true;
        };
        QString v;
        if (a == QLatin1String("--muted")) {
            muted = true;
        } else if (a == QLatin1String("--display")) {
            bool ok = false;
            if (!next(v) || (display = v.toInt(&ok), !ok || display < 0)) {
                usage("--display needs a zero-based display index");
                return kExitUsage;
            }
        } else if (a == QLatin1String("--mode")) {
            if (!next(mode)) {
                usage("--mode needs a value");
                return kExitUsage;
            }
        } else if (a == QLatin1String("--parent-pid")) {
            bool ok = false;
            if (!next(v) || (parentPid = v.toLongLong(&ok), !ok)) {
                usage("--parent-pid needs a pid");
                return kExitUsage;
            }
        } else if (a == QLatin1String("--help") || a == QLatin1String("-h")) {
            usage(nullptr);
            return 0;
        } else if (a.startsWith(QLatin1String("--"))) {
            usage("unknown option");
            return kExitUsage;
        } else if (source.isEmpty()) {
            source = a;
        } else {
            usage("exactly one source expected");
            return kExitUsage;
        }
    }
    static const QStringList modes{"fill", "fit", "stretch", "center", "tile"};
    if (source.isEmpty() || !modes.contains(mode)) {
        usage(source.isEmpty() ? "missing source" : "unknown mode");
        return kExitUsage;
    }
    const QString kind = kindOf(source);
    if (kind.isEmpty()) {
        usage("source is not a scene, image, gif or video");
        return kExitUsage;
    }
    QUrl url;
    if (kind != QLatin1String("scene")) {
        if (!QFileInfo::exists(source)) {
            usage("source file does not exist");
            return kExitUsage;
        }
        url = QUrl::fromLocalFile(QFileInfo(source).absoluteFilePath());
    } else {
        const QString id = source.mid(6);
        if (id != QLatin1String("aurora") && id != QLatin1String("matrix")
            && id != QLatin1String("waves")) {
            usage("unknown scene");
            return kExitUsage;
        }
    }

    QString error;
    if (!placement::prepareSession(&error)) {
        QTextStream(stderr) << "openwindow-live: " << error << "\n";
        return kExitUnsupported;
    }

    const QList<QScreen *> screens = QGuiApplication::screens();
    std::vector<QScreen *> targets;
    if (display >= 0) {
        if (display >= screens.size()) {
            usage("display index out of range");
            return kExitUsage;
        }
        targets.push_back(screens[display]);
    } else {
        for (QScreen *s : screens) targets.push_back(s);
    }

    std::vector<std::unique_ptr<QQuickView>> views;
    for (QScreen *screen : targets) {
        auto view = std::make_unique<QQuickView>();
        placement::prepareWindow(view.get(), screen);
        view->setResizeMode(QQuickView::SizeRootObjectToView);
        view->setColor(Qt::black);
        view->setInitialProperties({{"kind", kind},
                                    {"source", kind == QLatin1String("scene") ? QVariant(source.mid(6))
                                                                              : QVariant(url)},
                                    {"mode", mode},
                                    {"muted", muted}});
        view->setSource(QUrl(QStringLiteral("qrc:/qt/qml/OpenWindowLive/qml/Wallpaper.qml")));
        if (view->status() != QQuickView::Ready) {
            QTextStream(stderr) << "openwindow-live: failed to load the wallpaper scene\n";
            return 1;
        }
        view->setGeometry(screen->geometry());
        view->create();
        if (!placement::attach(view.get(), screen, &error)) {
            QTextStream(stderr) << "openwindow-live: " << error << "\n";
            return kExitUnsupported;
        }
        view->show();
        placement::settle(view.get(), screen);
        views.push_back(std::move(view));
    }

    // Keep geometry right when displays are added, removed or rearranged.
    QObject::connect(&app, &QGuiApplication::screenRemoved, &app, [] {});
    for (std::size_t i = 0; i < views.size(); ++i) {
        QQuickView *v = views[i].get();
        QScreen *s = targets[i];
        QObject::connect(s, &QScreen::geometryChanged, v, [v, s] { placement::settle(v, s); });
    }

    // Clean exit on SIGTERM / SIGINT (self-pipe, no work in the handler).
#ifndef Q_OS_WIN
    if (::pipe(g_signalPipe) == 0) {
        struct sigaction sa {};
        sa.sa_handler = onSignal;
        sigemptyset(&sa.sa_mask);
        sigaction(SIGTERM, &sa, nullptr);
        sigaction(SIGINT, &sa, nullptr);
        auto *notifier = new QSocketNotifier(g_signalPipe[0], QSocketNotifier::Read, &app);
        QObject::connect(notifier, &QSocketNotifier::activated, &app, [] { QCoreApplication::quit(); });
    }
#else
    SetConsoleCtrlHandler(
        [](DWORD) -> BOOL {
            QMetaObject::invokeMethod(qApp, &QCoreApplication::quit, Qt::QueuedConnection);
            return TRUE;
        },
        TRUE);
#endif

    // Exit when the daemon is gone (also covers kill -9 of the daemon).
    QTimer watchdog;
    if (parentPid > 0) {
        watchdog.setInterval(2000);
        QObject::connect(&watchdog, &QTimer::timeout, &app, [parentPid] {
            if (!processAlive(parentPid)) QCoreApplication::quit();
        });
        watchdog.start();
    }

    const int rc = app.exec();
    views.clear();
    return rc;
}
