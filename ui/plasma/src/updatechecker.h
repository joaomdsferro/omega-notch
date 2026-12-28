#pragma once

#include <QDateTime>
#include <QNetworkAccessManager>
#include <QObject>
#include <QSettings>
#include <QString>
#include <QTimer>
#include <QVersionNumber>

// Tells when a newer release is out: once a day it asks GitHub which release
// is the latest, and announces each new one once. It installs nothing; the
// notification and Settings open the release's page.
//
// This lives in the shell, as Sparkle does in the macOS one, so the engine
// and its protocol know nothing of releases.
class UpdateChecker : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool automatic READ automatic WRITE setAutomatic NOTIFY automaticChanged)
    Q_PROPERTY(bool checking READ checking NOTIFY changed)
    // The newer version, such as "0.1.0"; empty when there is none.
    Q_PROPERTY(QString available READ available NOTIFY changed)
    // How the last check went, ready to show.
    Q_PROPERTY(QString status READ status NOTIFY changed)

public:
    explicit UpdateChecker(QObject *parent = nullptr);

    // Starts the daily check. Kept apart from the constructor so nothing is
    // asked before the app is up.
    void start();

    bool automatic() const;
    void setAutomatic(bool on);
    bool checking() const { return m_checking; }
    QString available() const;
    QString status() const;

    Q_INVOKABLE void checkNow();
    Q_INVOKABLE void openRelease();

signals:
    void automaticChanged();
    void changed();

private:
    void checkIfDue();
    void check();
    void announce();

    QNetworkAccessManager m_network;
    QSettings m_settings;
    QTimer m_timer;
    QVersionNumber m_current;
    QVersionNumber m_latest;
    bool m_checking = false;
    bool m_failed = false;
};
