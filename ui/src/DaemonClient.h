#pragma once

#include <QHash>
#include <QJSValue>
#include <QJsonObject>
#include <QJsonValue>
#include <QLocalSocket>
#include <QObject>
#include <QTimer>
#include <QVariantMap>
#include <functional>

// Generic client of openwindowd's newline-delimited JSON local socket. QML talks to every daemon
// method through call(); there is no per-method C++ API.
class DaemonClient : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool connected READ connected NOTIFY connectedChanged)
    Q_PROPERTY(QString lastError READ lastError NOTIFY lastErrorChanged)
    Q_PROPERTY(QString endpoint READ endpoint CONSTANT)

public:
    using Handler = std::function<void(const QJsonValue &result, const QString &error)>;

    explicit DaemonClient(QString endpoint = socketName(), QObject *parent = nullptr);
    ~DaemonClient() override;

    bool connected() const { return m_socket.state() == QLocalSocket::ConnectedState; }
    QString lastError() const { return m_lastError; }
    QString endpoint() const { return m_endpoint; }
    int pendingCount() const { return m_pending.size(); }

    // Sends `method`; `callback(result, error)` runs exactly once: with the daemon's result and an
    // empty error, or with a null result and a non-empty error (daemon error, offline, disconnect).
    Q_INVOKABLE void call(const QString &method, const QVariantMap &params, const QJSValue &callback);

    // Same as call() for C++ callers.
    void send(const QString &method, const QJsonObject &params, Handler handler);

    // Matches the daemon's endpoint logic (crates/openwindow-core/src/ipc.rs).
    static QString socketName();

signals:
    void connectedChanged();
    void lastErrorChanged();

private:
    void onReadyRead();
    void failAll(const QString &error);
    void setError(const QString &error);
    void reconnect();

    QString m_endpoint;
    QLocalSocket m_socket;
    QTimer m_retry;
    int m_retryMs = 1000;
    QByteArray m_buffer;
    quint64 m_nextId = 1;
    QHash<quint64, Handler> m_pending;
    QString m_lastError;
};
