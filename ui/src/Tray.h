#pragma once

#include <QAction>
#include <QIcon>
#include <QMenu>
#include <QObject>
#include <QSystemTrayIcon>

// System tray icon with quick actions. Implemented with QSystemTrayIcon (Qt Widgets) and a PNG
// resource: the icon never depends on an image-format plugin and is created only when the
// platform has a tray.
class Tray : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT)
    Q_PROPERTY(bool tilingEnabled READ tilingEnabled WRITE setTilingEnabled NOTIFY tilingEnabledChanged)

public:
    explicit Tray(QObject *parent = nullptr)
        : QObject(parent)
    {
        if (!QSystemTrayIcon::isSystemTrayAvailable())
            return;
        m_icon = new QSystemTrayIcon(QIcon(QStringLiteral(":/qt/qml/OpenWindow/qml/icons/tray.png")), this);
        m_icon->setToolTip(QStringLiteral("OpenWindow"));
        m_menu = new QMenu();
        m_toggle = m_menu->addAction(QString(), this, &Tray::toggleTilingRequested);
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

signals:
    void tilingEnabledChanged();
    void toggleTilingRequested();
    void showRequested();
    void quitRequested();

private:
    void updateLabel()
    {
        if (m_toggle)
            m_toggle->setText(m_tilingEnabled ? tr("Disable tiling") : tr("Enable tiling"));
    }

    QSystemTrayIcon *m_icon = nullptr;
    QMenu *m_menu = nullptr;
    QAction *m_toggle = nullptr;
    bool m_tilingEnabled = false;
};
