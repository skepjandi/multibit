#include "DaemonClient.h"

#include <QJSEngine>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest>

class TstClient : public QObject {
    Q_OBJECT

private slots:
    void offlineCallbackGetsError();
    void matchesOutOfOrderResponses();
    void pendingFailOnDisconnect();
};

static QString freshSocket(QTemporaryDir &dir) { return dir.filePath(QStringLiteral("t.sock")); }

void TstClient::offlineCallbackGetsError()
{
    QTemporaryDir dir;
    DaemonClient client(freshSocket(dir));
    QJSEngine engine;
    QJSEngine::setObjectOwnership(&client, QJSEngine::CppOwnership);
    engine.newQObject(&client);
    QJSValue holder = engine.newObject();
    engine.globalObject().setProperty(QStringLiteral("h"), holder);
    QJSValue fn = engine.evaluate(QStringLiteral("(function(r, e) { h.r = r; h.e = e; })"));
    client.call(QStringLiteral("ping"), {}, fn);
    QTRY_VERIFY(!holder.property(QStringLiteral("e")).isUndefined());
    QVERIFY(holder.property(QStringLiteral("r")).isNull());
    QVERIFY(!holder.property(QStringLiteral("e")).toString().isEmpty());
    QVERIFY(!client.connected());
}

void TstClient::matchesOutOfOrderResponses()
{
    QTemporaryDir dir;
    const QString name = freshSocket(dir);
    QLocalServer server;
    QVERIFY(server.listen(name));
    DaemonClient client(name);
    QTRY_VERIFY(client.connected());
    QTRY_VERIFY(server.hasPendingConnections());
    QLocalSocket *peer = server.nextPendingConnection();

    QJSEngine engine;
    QJSEngine::setObjectOwnership(&client, QJSEngine::CppOwnership);
    engine.newQObject(&client);
    engine.globalObject().setProperty(QStringLiteral("h"), engine.newObject());
    const QJSValue a = engine.evaluate(QStringLiteral("(function(r, e) { h.a = r; h.ae = e; })"));
    const QJSValue b = engine.evaluate(QStringLiteral("(function(r, e) { h.b = r; h.be = e; })"));
    client.call(QStringLiteral("first"), {{QStringLiteral("n"), 1}}, a);
    client.call(QStringLiteral("second"), {}, b);

    QList<QJsonObject> requests;
    QTRY_VERIFY(peer->bytesAvailable() > 0);
    while (requests.size() < 2) {
        QTRY_VERIFY(peer->canReadLine());
        requests << QJsonDocument::fromJson(peer->readLine()).object();
    }
    QCOMPARE(requests[0].value("method").toString(), QStringLiteral("first"));
    QCOMPARE(requests[0].value("params").toObject().value("n").toInt(), 1);
    QCOMPARE(requests[1].value("method").toString(), QStringLiteral("second"));

    // Answer in reverse order: second succeeds, first errors.
    peer->write(QJsonDocument(QJsonObject{{"id", requests[1].value("id")}, {"result", QJsonObject{{"v", 2}}}}).toJson(QJsonDocument::Compact) + '\n');
    peer->write(QJsonDocument(QJsonObject{{"id", requests[0].value("id")}, {"error", "boom"}}).toJson(QJsonDocument::Compact) + '\n');
    peer->flush();

    const QJSValue h = engine.globalObject().property(QStringLiteral("h"));
    QTRY_VERIFY(!h.property(QStringLiteral("ae")).isUndefined());
    QTRY_VERIFY(!h.property(QStringLiteral("be")).isUndefined());
    QCOMPARE(h.property(QStringLiteral("ae")).toString(), QStringLiteral("boom"));
    QVERIFY(h.property(QStringLiteral("a")).isNull());
    QCOMPARE(h.property(QStringLiteral("be")).toString(), QString());
    QCOMPARE(h.property(QStringLiteral("b")).property(QStringLiteral("v")).toInt(), 2);
    QCOMPARE(client.pendingCount(), 0);
}

void TstClient::pendingFailOnDisconnect()
{
    QTemporaryDir dir;
    const QString name = freshSocket(dir);
    QLocalServer server;
    QVERIFY(server.listen(name));
    DaemonClient client(name);
    QTRY_VERIFY(client.connected());
    QTRY_VERIFY(server.hasPendingConnections());
    QLocalSocket *peer = server.nextPendingConnection();

    QJSEngine engine;
    QJSEngine::setObjectOwnership(&client, QJSEngine::CppOwnership);
    engine.newQObject(&client);
    engine.globalObject().setProperty(QStringLiteral("h"), engine.newObject());
    const QJSValue cb = engine.evaluate(QStringLiteral("(function(r, e) { h.e = e; })"));
    client.call(QStringLiteral("slow"), {}, cb);
    QTRY_VERIFY(peer->bytesAvailable() > 0);
    peer->disconnectFromServer();
    QTRY_VERIFY(!client.connected());
    QTRY_VERIFY(!engine.globalObject().property(QStringLiteral("h")).property(QStringLiteral("e")).isUndefined());
}

QTEST_MAIN(TstClient)
#include "tst_client.moc"
