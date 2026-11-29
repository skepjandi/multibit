#pragma once

#include "DaemonClient.h"

#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QObject>
#include <QProcess>
#include <QThread>
#include <chrono>
#include <thread>

#ifdef Q_OS_UNIX
#include <csignal>
#include <cstdlib>
#include <unistd.h>
#endif

// Owns what happens when the app goes away, so quitting really quits.
//
// A daemon that ships next to this executable is stopped with the app. Otherwise a quit leaves a
// daemon running with the permissions it saw at its own start, and the next launch just
// reconnects to it. A daemon started by hand from somewhere else is never touched.
class Lifecycle : public QObject {
    Q_OBJECT

public:
    explicit Lifecycle(DaemonClient *client, QObject *parent = nullptr)
        : QObject(parent)
        , m_client(client)
    {
        connect(m_client, &DaemonClient::connectedChanged, this, [this] { identify(); });
        connect(qApp, &QCoreApplication::aboutToQuit, this, [this] {
            stopOwnedDaemon();
            armHardExit();
        });
    }

    // Quit the app and the daemon that belongs to it.
    Q_INVOKABLE void quit() { QCoreApplication::quit(); }

    // This process's id; the updater waits for it to exit before replacing the app.
    Q_INVOKABLE qint64 pid() const { return QCoreApplication::applicationPid(); }

    // Quit, then open the app again. Used when a permission only applies to a new process.
    Q_INVOKABLE void restart()
    {
#ifdef Q_OS_MACOS
        // .../MultiBit.app/Contents/MacOS -> .../MultiBit.app
        QDir dir(QCoreApplication::applicationDirPath());
        dir.cdUp();
        dir.cdUp();
        const QString bundle = dir.absolutePath();
        if (bundle.endsWith(QLatin1String(".app"))) {
            // Waits for this process to be gone: opening while it still runs only re-activates it.
            const QString script = QStringLiteral("while kill -0 %1 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open \"$0\"")
                                       .arg(QCoreApplication::applicationPid());
            QProcess::startDetached(QStringLiteral("/bin/sh"), {QStringLiteral("-c"), script, bundle});
        }
#endif
        quit();
    }

private:
    // Learns which daemon answers, so quitting can stop it.
    void identify()
    {
        if (!m_client->connected())
            return;
        m_client->send(QStringLiteral("ping"), {}, [this](const QJsonValue &result, const QString &error) {
            if (!error.isEmpty() || !result.isObject())
                return;
            m_daemonPid = result.toObject().value(QStringLiteral("pid")).toInteger();
            m_daemonExe = result.toObject().value(QStringLiteral("exe")).toString();
        });
    }

    bool ownsDaemon() const
    {
        if (m_daemonPid <= 1 || m_daemonExe.isEmpty())
            return false;
        const QString ours = QFileInfo(QCoreApplication::applicationDirPath()).canonicalFilePath();
        return !ours.isEmpty() && QFileInfo(m_daemonExe).canonicalPath() == ours;
    }

    void stopOwnedDaemon()
    {
#ifdef Q_OS_UNIX
        if (!ownsDaemon())
            return;
        const pid_t pid = static_cast<pid_t>(m_daemonPid);
        // SIGTERM lets the daemon put parked windows back and stop the menu bar helper.
        ::kill(pid, SIGTERM);
        for (int i = 0; i < 40 && ::kill(pid, 0) == 0; ++i)
            QThread::msleep(100);
        if (::kill(pid, 0) == 0)
            ::kill(pid, SIGKILL);
#endif
    }

    // macOS answers a system quit request (Cmd-Q, "Quit & Reopen") with "cancel" while Qt winds
    // down, and the event loop can then keep running with the window gone. Once the app has
    // announced it is quitting nothing is left to wait for, so end the process for certain. A
    // plain thread: it must work even when the event loop is the thing that is stuck.
    void armHardExit()
    {
#ifdef Q_OS_UNIX
        std::thread([] {
            std::this_thread::sleep_for(std::chrono::seconds(3));
            std::_Exit(0);
        }).detach();
#endif
    }

    DaemonClient *m_client;
    qint64 m_daemonPid = 0;
    QString m_daemonExe;
};
