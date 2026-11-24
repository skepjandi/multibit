#pragma once

#include <QAction>
#include <QIcon>
#include <QMenu>
#include <QObject>
#include <QSystemTrayIcon>
#include <QVariantList>

// System tray icon with quick actions. Implemented with QSystemTrayIcon (Qt Widgets) and a PNG
// resource: the icon never depends on an image-format plugin and is created only when the
// platform has a tray.
class Tray : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT)
    Q_PROPERTY(bool tilingEnabled READ tilingEnabled WRITE setTilingEnabled NOTIFY tilingEnabledChanged)
    Q_PROPERTY(bool awakeActive READ awakeActive WRITE setAwakeActive NOTIFY awakeChanged)
    Q_PROPERTY(bool awakeManual READ awakeManual WRITE setAwakeManual NOTIFY awakeChanged)
    Q_PROPERTY(QString awakeText READ awakeText WRITE setAwakeText NOTIFY awakeChanged)
    Q_PROPERTY(QVariantList quickDurations READ quickDurations WRITE setQuickDurations NOTIFY awakeChanged)
    // PNG path from the awake settings; empty or unreadable falls back to the bundled icon.
    Q_PROPERTY(QString iconPath READ iconPath WRITE setIconPath NOTIFY iconPathChanged)

public:
    explicit Tray(QObject *parent = nullptr)
        : QObject(parent)
    {
        if (!QSystemTrayIcon::isSystemTrayAvailable())
            return;
        m_icon = new QSystemTrayIcon(bundledIcon(), this);
        m_icon->setToolTip(QStringLiteral("OpenWindow"));
        m_menu = new QMenu();
        m_toggle = m_menu->addAction(QString(), this, &Tray::toggleTilingRequested);
        m_awakeMenu = m_menu->addMenu(tr("Keep awake"));
        rebuildAwakeMenu();
        m_menu->addAction(tr("Open OpenWindow"), this, &Tray::showRequested);
        m_menu->addSeparator();
        m_menu->addAction(tr("Quit"), this, &Tray::quitRequested);
        m_icon->setContextMenu(m_menu);
        connect(m_icon, &QSystemTrayIcon::activated, this, [this](QSystemTrayIcon::ActivationReason reason) {
            if (reason == QSystemTrayIcon::Trigger || reason == QSystemTrayIcon::DoubleClick)
                emit showRequested();
        });
        updateLabel();
        m_icon->show();
    }

    ~Tray() override { delete m_menu; }

    bool available() const { return m_icon != nullptr; }
    bool tilingEnabled() const { return m_tilingEnabled; }
    void setTilingEnabled(bool enabled)
    {
        if (m_tilingEnabled == enabled)
            return;
        m_tilingEnabled = enabled;
        updateLabel();
        emit tilingEnabledChanged();
    }

    bool awakeActive() const { return m_awakeActive; }
    void setAwakeActive(bool active)
    {
        if (m_awakeActive == active)
            return;
        m_awakeActive = active;
        refreshAwake();
    }
    bool awakeManual() const { return m_awakeManual; }
    void setAwakeManual(bool manual)
    {
        if (m_awakeManual == manual)
            return;
        m_awakeManual = manual;
        refreshAwake();
    }
    QString awakeText() const { return m_awakeText; }
    void setAwakeText(const QString &text)
    {
        if (m_awakeText == text)
            return;
        m_awakeText = text;
        refreshAwake();
    }
    QVariantList quickDurations() const { return m_quick; }
    void setQuickDurations(const QVariantList &seconds)
    {
        if (m_quick == seconds)
            return;
        m_quick = seconds;
        refreshAwake();
    }
    QString iconPath() const { return m_iconPath; }
    void setIconPath(const QString &path)
    {
        if (m_iconPath == path)
            return;
        m_iconPath = path;
        if (m_icon) {
            const QIcon custom = path.isEmpty() ? QIcon() : QIcon(path);
            m_icon->setIcon(custom.isNull() ? bundledIcon() : custom);
        }
        emit iconPathChanged();
    }

signals:
    void awakeChanged();
    void iconPathChanged();
    // seconds == 0 means indefinitely.
    void startAwakeRequested(int seconds);
    void endAwakeRequested();
    void tilingEnabledChanged();
    void toggleTilingRequested();
    void showRequested();
    void quitRequested();

private:
    static QIcon bundledIcon() { return QIcon(QStringLiteral(":/qt/qml/OpenWindow/qml/icons/tray.png")); }

    QString durationLabel(int secs) const
    {
        if (secs > 0 && secs % 86400 == 0)
            return tr("%1 d").arg(secs / 86400);
        if (secs >= 3600) {
            const int minutes = (secs % 3600 + 30) / 60;
            return minutes > 0 ? tr("%1 h %2 min").arg(secs / 3600).arg(minutes) : tr("%1 h").arg(secs / 3600);
        }
        if (secs >= 60)
            return tr("%1 min").arg((secs + 30) / 60);
        return tr("%1 s").arg(secs);
    }

    void rebuildAwakeMenu()
    {
        if (!m_awakeMenu)
            return;
        m_awakeMenu->clear();
        QAction *status = m_awakeMenu->addAction(m_awakeText.isEmpty() ? tr("Not keeping awake") : m_awakeText);
        status->setEnabled(false);
        m_awakeMenu->addSeparator();
        for (const QVariant &value : m_quick) {
            const int secs = value.toInt();
            if (secs > 0)
                m_awakeMenu->addAction(durationLabel(secs), this, [this, secs] { emit startAwakeRequested(secs); });
        }
        m_awakeMenu->addAction(tr("Indefinitely"), this, [this] { emit startAwakeRequested(0); });
        m_awakeMenu->addSeparator();
        QAction *end = m_awakeMenu->addAction(tr("End session"), this, &Tray::endAwakeRequested);
        end->setEnabled(m_awakeManual);
    }

    void refreshAwake()
    {
        rebuildAwakeMenu();
        if (m_icon) {
            m_icon->setToolTip(m_awakeActive && !m_awakeText.isEmpty()
                                   ? QStringLiteral("OpenWindow - ") + m_awakeText
                                   : QStringLiteral("OpenWindow"));
        }
        emit awakeChanged();
    }

    void updateLabel()
    {
        if (m_toggle)
            m_toggle->setText(m_tilingEnabled ? tr("Disable tiling") : tr("Enable tiling"));
    }

    QSystemTrayIcon *m_icon = nullptr;
    QMenu *m_menu = nullptr;
    QAction *m_toggle = nullptr;
    QMenu *m_awakeMenu = nullptr;
    bool m_awakeActive = false;
    bool m_awakeManual = false;
    QString m_awakeText;
    QVariantList m_quick;
    QString m_iconPath;
    bool m_tilingEnabled = false;
};
