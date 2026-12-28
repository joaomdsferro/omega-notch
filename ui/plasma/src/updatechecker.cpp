#include "updatechecker.h"

#include <QCoreApplication>
#include <QDebug>
#include <QDesktopServices>
#include <QNetworkReply>
#include <QProcess>
#include <QRegularExpression>
#include <QStandardPaths>
#include <QUrl>

#include <chrono>

using namespace std::chrono_literals;

namespace {

const QString kReleases = QStringLiteral("https://github.com/joaomdsferro/omega-notch/releases");
const QString kAutomatic = QStringLiteral("updates/automatic");
const QString kCheckedAt = QStringLiteral("updates/checked_at");
const QString kLatest = QStringLiteral("updates/latest");
const QString kAnnounced = QStringLiteral("updates/announced");

// GitHub answers this with a redirect to the latest release's page, whose
// address ends in its tag. OMEGA_NOTCH_UPDATE_URL stands in for it in tests.
QUrl latestUrl()
{
    const QString override = qEnvironmentVariable("OMEGA_NOTCH_UPDATE_URL");
    return QUrl(override.isEmpty() ? kReleases + QStringLiteral("/latest") : override);
}

// The version in ".../releases/tag/v0.0.9"; null for anything else.
QVersionNumber versionFromRelease(const QUrl &url)
{
    static const QRegularExpression tag(QStringLiteral("/releases/tag/v(\\d{1,6}(?:\\.\\d{1,6}){1,3})$"));
    const QRegularExpressionMatch match = tag.match(url.path());
    return match.hasMatch() ? QVersionNumber::fromString(match.captured(1)) : QVersionNumber();
}

} // namespace

UpdateChecker::UpdateChecker(QObject *parent)
    : QObject(parent)
    , m_settings(QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation)
                     + QStringLiteral("/omega-notch/plasma.ini"),
                 QSettings::IniFormat)
    , m_current(QVersionNumber::fromString(QCoreApplication::applicationVersion()))
    , m_latest(QVersionNumber::fromString(m_settings.value(kLatest).toString()))
{
    // Hourly, so a computer that slept through the day's check catches up.
    m_timer.setInterval(1h);
    connect(&m_timer, &QTimer::timeout, this, &UpdateChecker::checkIfDue);
}

void UpdateChecker::start()
{
    m_timer.start();
    // Not in the rush of signing in, when the network may not be up yet.
    QTimer::singleShot(30s, this, &UpdateChecker::checkIfDue);
}

bool UpdateChecker::automatic() const
{
    return m_settings.value(kAutomatic, true).toBool();
}

void UpdateChecker::setAutomatic(bool on)
{
    if (on == automatic()) {
        return;
    }
    m_settings.setValue(kAutomatic, on);
    emit automaticChanged();
    checkIfDue();
}

QString UpdateChecker::available() const
{
    return m_latest > m_current ? m_latest.toString() : QString();
}

QString UpdateChecker::status() const
{
    if (m_checking) {
        return QStringLiteral("Checking…");
    }
    if (m_failed) {
        return QStringLiteral("Could not reach GitHub");
    }
    if (!available().isEmpty()) {
        return QStringLiteral("%1 is available").arg(available());
    }
    return m_latest.isNull() ? QString() : QStringLiteral("Up to date");
}

void UpdateChecker::checkNow()
{
    check();
}

void UpdateChecker::openRelease()
{
    if (!available().isEmpty()) {
        QDesktopServices::openUrl(QUrl(kReleases + QStringLiteral("/tag/v") + available()));
    }
}

void UpdateChecker::checkIfDue()
{
    if (!automatic()) {
        return;
    }
    const QDateTime now = QDateTime::currentDateTimeUtc();
    const QDateTime last = QDateTime::fromString(m_settings.value(kCheckedAt).toString(), Qt::ISODate);
    // A check from the future means the clock went back.
    if (last.isValid() && last <= now && last.secsTo(now) < 24 * 3600) {
        // Found by "Check now", or announced to nobody: say it now.
        announce();
        return;
    }
    check();
}

void UpdateChecker::check()
{
    if (m_checking) {
        return;
    }
    m_checking = true;
    emit changed();

    QNetworkRequest request(latestUrl());
    request.setAttribute(QNetworkRequest::RedirectPolicyAttribute, QNetworkRequest::ManualRedirectPolicy);
    request.setHeader(QNetworkRequest::UserAgentHeader, QStringLiteral("omega-notch"));
    request.setTransferTimeout(20s);
    QNetworkReply *reply = m_network.head(request);
    connect(reply, &QNetworkReply::finished, this, [this, reply] {
        reply->deleteLater();
        m_checking = false;
        const QVersionNumber latest =
            versionFromRelease(reply->attribute(QNetworkRequest::RedirectionTargetAttribute).toUrl());
        m_failed = latest.isNull();
        if (m_failed) {
            // Left unrecorded, so the next hour tries again.
            qWarning().noquote() << "Update check failed:"
                                 << (reply->error() == QNetworkReply::NoError ? QStringLiteral("unexpected answer")
                                                                              : reply->errorString());
        } else {
            m_latest = latest;
            m_settings.setValue(kLatest, latest.toString());
            m_settings.setValue(kCheckedAt, QDateTime::currentDateTimeUtc().toString(Qt::ISODate));
        }
        emit changed();
        if (automatic()) {
            announce();
        }
    });
}

// A desktop notification with a button to the release, once per version. It
// shows whatever the alert settings say: those are about sessions.
void UpdateChecker::announce()
{
    const QString version = available();
    if (version.isEmpty() || m_settings.value(kAnnounced).toString() == version) {
        return;
    }
    m_settings.setValue(kAnnounced, version);

    // With an action, notify-send stays until the notification is gone and
    // prints the action chosen.
    auto *process = new QProcess(this);
    connect(process, &QProcess::finished, this, [this, process] {
        if (process->readAllStandardOutput().trimmed() == "open") {
            openRelease();
        }
        process->deleteLater();
    });
    connect(process, &QProcess::errorOccurred, process, &QObject::deleteLater);
    process->start(QStringLiteral("notify-send"),
                   {
                       QStringLiteral("--app-name=Omega Notch"),
                       QStringLiteral("--icon=omega-notch"),
                       QStringLiteral("--action=open=View release"),
                       QStringLiteral("Omega Notch %1 is available").arg(version),
                       QStringLiteral("You have %1.").arg(m_current.toString()),
                   });
}
