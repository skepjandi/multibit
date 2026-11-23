#include "DaemonClient.h"

#include <QJSEngine>
#include <QPointer>
#include <QQmlEngine>
#include <QJsonDocument>
#include <QProcessEnvironment>

namespace {
constexpr int kRetryMinMs = 1000;
constexpr int kRetryMaxMs = 8000;
}

QString DaemonClient::socketName()
{
#ifdef Q_OS_WIN
    return QStringLiteral("openwindow");
#else
    const auto env = QProcessEnvironment::systemEnvironment();
    QString base = env.value(QStringLiteral("XDG_RUNTIME_DIR"));
    if (base.isEmpty())
        base = env.value(QStringLiteral("TMPDIR"), QStringLiteral("/tmp"));
    while (base.endsWith(QLatin1Char('/')))
        base.chop(1);
    return base + QStringLiteral("/openwindow/openwindow.sock");
#endif
}

DaemonClient::DaemonClient(QString endpoint, QObject *parent)
    : QObject(parent)
    , m_endpoint(std::move(endpoint))
{
    connect(&m_socket, &QLocalSocket::connected, this, [this] {
        setError({});
        m_retry.stop();
        m_retryMs = kRetryMinMs;
        emit connectedChanged();
    });
    connect(&m_socket, &QLocalSocket::disconnected, this, [this] {
        m_buffer.clear();
        failAll(tr("daemon disconnected"));
        emit connectedChanged();
        m_retry.start(m_retryMs);
    });
    connect(&m_socket, &QLocalSocket::errorOccurred, this, [this] {
        setError(m_socket.errorString());
        if (!connected()) {
            m_retryMs = qMin(m_retryMs * 2, kRetryMaxMs);
            m_retry.start(m_retryMs);
        }
    });
    connect(&m_socket, &QLocalSocket::readyRead, this, &DaemonClient::onReadyRead);

    m_retry.setSingleShot(true);
    connect(&m_retry, &QTimer::timeout, this, &DaemonClient::reconnect);

    reconnect();
}

// m_socket is declared before m_pending, so it is destroyed after it. Closing the socket in its own
// destructor emits `disconnected`, which would run failAll() on an already destroyed hash. Detach
// the socket from this object and fail pending calls while every member is still alive.
DaemonClient::~DaemonClient()
{
    m_retry.stop();
    m_socket.disconnect(this);
    m_socket.abort();
    failAll(tr("daemon client closed"));
}

void DaemonClient::reconnect()
{
    if (m_socket.state() == QLocalSocket::UnconnectedState)
        m_socket.connectToServer(m_endpoint);
}

void DaemonClient::setError(const QString &error)
{
    if (m_lastError == error)
        return;
    m_lastError = error;
    emit lastErrorChanged();
}

void DaemonClient::failAll(const QString &error)
{
    auto pending = std::exchange(m_pending, {});
    for (auto &handler : pending)
        handler(QJsonValue(), error);
}

void DaemonClient::send(const QString &method, const QJsonObject &params, Handler handler)
{
    if (!connected()) {
        QTimer::singleShot(0, this, [handler = std::move(handler)] {
            handler(QJsonValue(), QObject::tr("daemon is not running"));
        });
        return;
    }
    const quint64 id = m_nextId++;
    m_pending.insert(id, std::move(handler));
    const QJsonObject request{{QStringLiteral("id"), static_cast<qint64>(id)},
                              {QStringLiteral("method"), method},
                              {QStringLiteral("params"), params}};
    m_socket.write(QJsonDocument(request).toJson(QJsonDocument::Compact) + '\n');
}

void DaemonClient::call(const QString &method, const QVariantMap &params, const QJSValue &callback)
{
    QPointer<DaemonClient> self(this);
    send(method, QJsonObject::fromVariantMap(params),
         [self, callback](const QJsonValue &result, const QString &error) mutable {
             QJSEngine *engine = self ? qjsEngine(self.data()) : nullptr;
             if (!engine || !callback.isCallable())
                 return;
             const QJSValue value = result.isNull() || result.isUndefined()
                 ? QJSValue(QJSValue::NullValue)
                 : engine->toScriptValue(result.toVariant());
             const QJSValue ret = callback.call({value, error});
             if (ret.isError())
                 qWarning().noquote() << "daemon callback failed:" << ret.toString();
         });
}

void DaemonClient::onReadyRead()
{
    m_buffer += m_socket.readAll();
    qsizetype newline;
    while ((newline = m_buffer.indexOf('\n')) >= 0) {
        const QByteArray line = m_buffer.left(newline);
        m_buffer.remove(0, newline + 1);
        const QJsonObject response = QJsonDocument::fromJson(line).object();
        const quint64 id = static_cast<quint64>(response.value(QStringLiteral("id")).toInteger());
        auto handler = m_pending.take(id);
        if (handler)
            handler(response.value(QStringLiteral("result")), response.value(QStringLiteral("error")).toString());
    }
}
