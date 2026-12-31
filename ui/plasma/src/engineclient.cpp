#include "engineclient.h"

#include <algorithm>
#include <climits>

#include <QRegularExpression>
#include <QUuid>

#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QFileSystemWatcher>
#include <QJsonDocument>
#include <QSettings>
#include <QStandardPaths>
#include <QDebug>
#include <QRegion>
#include <QGuiApplication>
#include <QScreen>
#include <QClipboard>
#include <QDesktopServices>
#include <QUrl>
#include <QDateTime>
#include <QLocale>

#include <LayerShellQt/Window>

// "81% of Current session used", for the provider's card, which already
// names it.
static QString limitBanner(const QJsonObject &limit)
{
    const QString label = limit.value(QStringLiteral("label")).toString();
    const int pct = static_cast<int>(limit.value(QStringLiteral("used_pct")).toDouble());
    return limit.value(QStringLiteral("threshold")).toInt() >= 100
        ? QStringLiteral("%1 limit reached").arg(label)
        : QStringLiteral("%1% of %2 used").arg(pct).arg(label);
}

// "Current session may run out around 16:40", for a pace and not a fact.
static QString forecastBanner(const QJsonObject &forecast)
{
    const QDateTime at = QDateTime::fromString(forecast.value(QStringLiteral("runs_out_at")).toString(), Qt::ISODate);
    return QStringLiteral("%1 may run out around %2")
        .arg(forecast.value(QStringLiteral("label")).toString(), at.toLocalTime().toString(QStringLiteral("HH:mm")));
}

// "Claude Code: 81% of Current session used. Resets in 2h 10m", the same
// text as the macOS shell's, with the reset worded as Theme.resetsIn words it.
static QString limitMessage(const QJsonObject &limit, const QDateTime &now)
{
    const QString name = limit.value(QStringLiteral("display_name")).toString();
    QString text = QStringLiteral("%1: %2").arg(name, limitBanner(limit));

    // chrono may write up to nine digits of a second; minutes are enough.
    static const QRegularExpression fraction(QStringLiteral("\\.\\d+"));
    QString raw = limit.value(QStringLiteral("resets_at")).toString();
    raw.remove(fraction);
    const QDateTime resets = QDateTime::fromString(raw, Qt::ISODate);
    if (!resets.isValid()) {
        return text;
    }
    const qint64 mins = qRound64(now.secsTo(resets) / 60.0);
    if (mins <= 0) {
        text += QStringLiteral(". Resets now");
    } else if (mins < 60) {
        text += QStringLiteral(". Resets in %1 min").arg(mins);
    } else if (mins < 24 * 60) {
        text += QStringLiteral(". Resets in %1h %2m").arg(mins / 60).arg(mins % 60);
    } else {
        const QString pattern = mins < 6 * 24 * 60 ? QStringLiteral("ddd HH:mm") : QStringLiteral("d MMM");
        text += QStringLiteral(". Resets %1").arg(QLocale().toString(resets.toLocalTime(), pattern));
    }
    return text;
}

static bool isHexColor(const QString &color)
{
    static const QRegularExpression hex(QStringLiteral("^#[0-9A-Fa-f]{6}$"));
    return hex.match(color).hasMatch();
}

static QStringList stringList(const QJsonValue &value)
{
    QStringList out;
    for (const QJsonValue &item : value.toArray()) {
        const QString text = item.toString();
        if (!text.isEmpty() && !out.contains(text)) {
            out.append(text);
        }
    }
    return out;
}

// The providers most people reach for; they lead their group. An account of
// one (`claude_code-work`) goes with its base.
static int popularRank(const QString &id)
{
    static const QStringList popular = {QStringLiteral("claude_code"), QStringLiteral("codex")};
    return popular.indexOf(id.section(QLatin1Char('-'), 0, 0));
}

// The themes the app can paint with; the first is the default. The same
// names live in the engine's config and in Theme.qml.
static const QStringList &themeNames()
{
    static const QStringList names = {QStringLiteral("noir"), QStringLiteral("classic"),
                                      QStringLiteral("vidro"), QStringLiteral("clube"),
                                      QStringLiteral("aurora"), QStringLiteral("terminal")};
    return names;
}

// A theme's name, or the default when the config holds one we do not know.
static QString knownTheme(const QString &name)
{
    return themeNames().contains(name) ? name : QStringLiteral("noir");
}

EngineClient::EngineClient(QObject *parent)
    : QObject(parent)
{
    connect(&m_socket, &QLocalSocket::connected, this, &EngineClient::onConnected);
    connect(&m_socket, &QLocalSocket::disconnected, this, &EngineClient::onDisconnected);
    connect(&m_socket, &QLocalSocket::readyRead, this, &EngineClient::onReadyRead);
    connect(&m_socket, &QLocalSocket::errorOccurred, this, &EngineClient::onError);

    m_reconnect.setInterval(1500);
    connect(&m_reconnect, &QTimer::timeout, this, &EngineClient::tryConnect);

    m_pauseTimer.setSingleShot(true);
    connect(&m_pauseTimer, &QTimer::timeout, this, [this]() {
        followPause();
        emit configChanged();
    });
    m_peekTimer.setSingleShot(true);
    connect(&m_peekTimer, &QTimer::timeout, this, [this]() {
        if (m_peekOpen) {
            m_peekOpen = false;
            emit peekOpenChanged();
        }
    });

    connect(qGuiApp, &QGuiApplication::screenAdded, this, &EngineClient::screensChanged);
    connect(qGuiApp, &QGuiApplication::screenRemoved, this, &EngineClient::screensChanged);
    connect(qGuiApp, &QGuiApplication::primaryScreenChanged, this, &EngineClient::screensChanged);

    // Follow the desktop's motion setting: KDE writes it to kdeglobals, and a
    // new value should reach the dashboard without a restart.
    const QString configDir = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation);
    const QString globals = configDir + QStringLiteral("/kdeglobals");
    auto *motionWatch = new QFileSystemWatcher(this);
    if (QFileInfo::exists(globals)) {
        motionWatch->addPath(globals);
    }
    motionWatch->addPath(configDir);
    const auto rereadMotion = [this, motionWatch, globals]() {
        // A file replaced by an editor leaves the watcher's list.
        if (!motionWatch->files().contains(globals) && QFileInfo::exists(globals)) {
            motionWatch->addPath(globals);
        }
        readReducedMotion();
    };
    connect(motionWatch, &QFileSystemWatcher::fileChanged, this, rereadMotion);
    connect(motionWatch, &QFileSystemWatcher::directoryChanged, this, rereadMotion);
    readReducedMotion();

    tryConnect();
    m_reconnect.start();
}

void EngineClient::readReducedMotion()
{
    const QString path = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation)
                         + QStringLiteral("/kdeglobals");
    QSettings settings(path, QSettings::IniFormat);
    bool reduced = settings.value(QStringLiteral("KDE/AnimationDurationFactor"), 1.0).toDouble() <= 0.0;
    if (qEnvironmentVariableIsSet("OMEGA_NOTCH_REDUCED_MOTION")) {
        reduced = qEnvironmentVariableIntValue("OMEGA_NOTCH_REDUCED_MOTION") != 0;
    }
    if (reduced != m_reducedMotion) {
        m_reducedMotion = reduced;
        emit reducedMotionChanged();
    }
}

QString EngineClient::socketPath() const
{
    const QByteArray override = qgetenv("OMEGA_NOTCH_SOCKET");
    if (!override.isEmpty()) {
        return QString::fromUtf8(override);
    }
    const QByteArray runtime = qgetenv("XDG_RUNTIME_DIR");
    if (!runtime.isEmpty()) {
        return QString::fromUtf8(runtime) + QStringLiteral("/omega-notch.sock");
    }
    return QDir::temp().filePath(QStringLiteral("omega-notch.sock"));
}

void EngineClient::tryConnect()
{
    if (m_socket.state() == QLocalSocket::ConnectedState
        || m_socket.state() == QLocalSocket::ConnectingState) {
        return;
    }
    m_socket.connectToServer(socketPath());
}

void EngineClient::onConnected()
{
    m_connected = true;
    emit connectedChanged();
    sendJson(QJsonObject{
        {QStringLiteral("type"), QStringLiteral("hello")},
        {QStringLiteral("client"), QStringLiteral("plasma")},
        {QStringLiteral("version"), 1},
    });
    sendJson(QJsonObject{{QStringLiteral("type"), QStringLiteral("subscribe")}});
    // The page asked while the engine was away; ask again now that it is here.
    if (!m_dashboardError.isEmpty()) {
        requestDashboard(m_dashboardDays);
    }
}

void EngineClient::onDisconnected()
{
    if (m_connected) {
        m_connected = false;
        emit connectedChanged();
    }
    // The engine held these; without it only the terminal can answer.
    if (!m_permissions.isEmpty()) {
        m_permissions.clear();
        emit permissionsChanged();
    }
    // The answer would come on this connection; it will not now.
    if (m_dashboardLoading) {
        m_dashboardLoading = false;
        m_dashboardError = QStringLiteral("The engine stopped before the numbers arrived.");
        emit dashboardChanged();
    }
    if (m_analysis.value(QStringLiteral("state")) == QLatin1String("running")) {
        m_analysis.insert(QStringLiteral("state"), QStringLiteral("failed"));
        m_analysis.insert(QStringLiteral("text"), QStringLiteral("Lost the engine before Claude answered. Ask again."));
        m_analysisRequest.clear();
        emit analysisChanged();
    }
}

void EngineClient::onError(QLocalSocket::LocalSocketError)
{
    // reconnect timer handles retry
}

void EngineClient::onReadyRead()
{
    m_buffer.append(m_socket.readAll());
    while (true) {
        const int nl = m_buffer.indexOf('\n');
        if (nl < 0) {
            break;
        }
        const QByteArray line = m_buffer.left(nl);
        m_buffer.remove(0, nl + 1);
        if (line.trimmed().isEmpty()) {
            continue;
        }
        const QJsonDocument doc = QJsonDocument::fromJson(line);
        if (!doc.isObject()) {
            continue;
        }
        handleServerMessage(doc.object());
    }
}

void EngineClient::sendJson(const QJsonObject &obj)
{
    if (m_socket.state() != QLocalSocket::ConnectedState) {
        return;
    }
    QByteArray payload = QJsonDocument(obj).toJson(QJsonDocument::Compact);
    payload.append('\n');
    m_socket.write(payload);
}

void EngineClient::handleServerMessage(const QJsonObject &obj)
{
    const QString type = obj.value(QStringLiteral("type")).toString();
    if (type == QLatin1String("snapshot")) {
        applySnapshot(obj);
    } else if (type == QLatin1String("usage_updated")) {
        applyReading(obj.value(QStringLiteral("reading")).toObject());
    } else if (type == QLatin1String("session_updated")) {
        applySession(obj.value(QStringLiteral("session")).toObject());
    } else if (type == QLatin1String("session_finished")
               || type == QLatin1String("session_waiting")) {
        // The provider's own state arrives as `session_updated`; this event is
        // about one session and must not overwrite it.
        const QJsonObject session = obj.value(QStringLiteral("session")).toObject();
        const QString provider = session.value(QStringLiteral("provider")).toString();
        const QString label = session.value(QStringLiteral("label")).toString();
        if (type == QLatin1String("session_finished")) {
            triggerPeek(provider, label, QStringLiteral("finished"));
            emit sessionFinished(displayName(provider), label);
        } else {
            triggerPeek(provider, label, QStringLiteral("waiting_you"));
            emit sessionWaiting(displayName(provider), label);
        }
    } else if (type == QLatin1String("limit_reached")) {
        const QJsonObject limit = obj.value(QStringLiteral("limit")).toObject();
        triggerPeek(limit.value(QStringLiteral("provider")).toString(), limitBanner(limit),
                    limit.value(QStringLiteral("threshold")).toInt() >= 100 ? QStringLiteral("limit_reached")
                                                                            : QStringLiteral("limit"));
        emit limitReached(limitMessage(limit, QDateTime::currentDateTimeUtc()));
    } else if (type == QLatin1String("limit_back")) {
        const QJsonObject limit = obj.value(QStringLiteral("limit")).toObject();
        const QString banner =
            QStringLiteral("%1 is available again").arg(limit.value(QStringLiteral("label")).toString());
        triggerPeek(limit.value(QStringLiteral("provider")).toString(), banner, QStringLiteral("limit_back"));
        emit limitBack(QStringLiteral("%1: %2").arg(limit.value(QStringLiteral("display_name")).toString(), banner));
    } else if (type == QLatin1String("forecasts_updated")) {
        m_forecasts = obj.value(QStringLiteral("forecasts")).toArray().toVariantList();
        emit forecastsChanged();
    } else if (type == QLatin1String("limit_ahead")) {
        const QJsonObject forecast = obj.value(QStringLiteral("forecast")).toObject();
        const QString banner = forecastBanner(forecast);
        triggerPeek(forecast.value(QStringLiteral("provider")).toString(), banner, QStringLiteral("limit"));
        emit limitReached(QStringLiteral("%1: %2, before it resets")
                              .arg(forecast.value(QStringLiteral("display_name")).toString(), banner));
    } else if (type == QLatin1String("activity_updated")) {
        applyActivity(obj);
    } else if (type == QLatin1String("permissions_updated")) {
        m_permissions = obj.value(QStringLiteral("requests")).toArray().toVariantList();
        m_answersPermissions = obj.value(QStringLiteral("enabled")).toBool();
        m_permissionsError = obj.value(QStringLiteral("error")).toString();
        emit permissionsChanged();
    } else if (type == QLatin1String("dashboard")) {
        applyDashboard(obj);
    } else if (type == QLatin1String("usage_analysis")) {
        // Only an answer to what this shell asked, for the numbers in view.
        if (m_analysisRequest.isEmpty()
            || obj.value(QStringLiteral("request")).toString() != m_analysisRequest) {
            return;
        }
        m_analysis = obj.toVariantMap();
        if (m_analysis.value(QStringLiteral("state")) != QLatin1String("running")) {
            m_analysisRequest.clear();
        }
        emit analysisChanged();
    } else if (type == QLatin1String("config_updated")) {
        applyConfig(obj.value(QStringLiteral("config")).toObject());
    } else if (type == QLatin1String("copilot_login")) {
        m_copilotLogin = obj.value(QStringLiteral("login")).toObject().toVariantMap();
        if (m_copilotLogin.value(QStringLiteral("state")) == QLatin1String("pending")) {
            copyCopilotCode();
            openCopilotVerification();
        }
        emit copilotLoginChanged();
    } else if (type == QLatin1String("grok_login")) {
        m_grokLogin = obj.value(QStringLiteral("login")).toObject().toVariantMap();
        if (m_grokLogin.value(QStringLiteral("state")) == QLatin1String("pending")) {
            copyGrokCode();
            openGrokVerification();
        }
        emit grokLoginChanged();
    }
}

void EngineClient::applySnapshot(const QJsonObject &obj)
{
    m_readings.clear();
    const QJsonArray readings = obj.value(QStringLiteral("readings")).toArray();
    for (const QJsonValue &v : readings) {
        m_readings.push_back(v.toObject().toVariantMap());
    }
    emit readingsChanged();

    m_sessions.clear();
    const QJsonArray sessions = obj.value(QStringLiteral("sessions")).toArray();
    for (const QJsonValue &v : sessions) {
        m_sessions.push_back(v.toObject().toVariantMap());
    }
    emit sessionsChanged();

    m_providerCatalog.clear();
    for (const QJsonValue &provider : obj.value(QStringLiteral("providers")).toArray()) {
        m_providerCatalog.push_back(provider.toObject().toVariantMap());
    }

    applyActivity(obj);
    applyConfig(obj.value(QStringLiteral("config")).toObject());
}

void EngineClient::applyActivity(const QJsonObject &obj)
{
    m_chats = obj.value(QStringLiteral("chats")).toArray().toVariantList();
    m_tokens = obj.value(QStringLiteral("tokens")).toArray().toVariantList();
    emit activityChanged();
}

void EngineClient::applyDashboard(const QJsonObject &obj)
{
    m_dashboardPoints = obj.value(QStringLiteral("points")).toArray().toVariantList();
    m_dashboardCosts = obj.value(QStringLiteral("costs")).toArray().toVariantList();
    m_dashboardModels = obj.value(QStringLiteral("models")).toArray().toVariantList();
    m_dashboardSessions = obj.value(QStringLiteral("sessions")).toArray().toVariantList();
    m_dashboardAnswered = obj.value(QStringLiteral("search")).toString();
    m_dashboardProjectAnswered = obj.value(QStringLiteral("project")).toString();
    m_dashboardSessionAnswered = obj.value(QStringLiteral("session")).toString();
    m_dashboardProjects = obj.value(QStringLiteral("projects")).toArray().toVariantList();
    m_dashboardSuggestions = obj.value(QStringLiteral("suggestions")).toArray().toVariantList();
    m_dashboardBots = obj.value(QStringLiteral("bots")).toArray().toVariantList();
    m_dashboardTotalUsd = obj.value(QStringLiteral("total_usd")).toDouble(0.0);
    m_dashboardLoading = false;
    m_dashboardError.clear();
    emit dashboardChanged();
}

void EngineClient::applyReading(const QJsonObject &reading)
{
    const QString provider = reading.value(QStringLiteral("provider")).toString();
    bool replaced = false;
    for (int i = 0; i < m_readings.size(); ++i) {
        const QVariantMap map = m_readings[i].toMap();
        if (map.value(QStringLiteral("provider")).toString() == provider) {
            m_readings[i] = reading.toVariantMap();
            replaced = true;
            break;
        }
    }
    if (!replaced) {
        m_readings.push_back(reading.toVariantMap());
    }
    emit readingsChanged();
}

void EngineClient::applySession(const QJsonObject &session)
{
    const QString provider = session.value(QStringLiteral("provider")).toString();
    bool replaced = false;
    for (int i = 0; i < m_sessions.size(); ++i) {
        const QVariantMap map = m_sessions[i].toMap();
        if (map.value(QStringLiteral("provider")).toString() == provider) {
            m_sessions[i] = session.toVariantMap();
            replaced = true;
            break;
        }
    }
    if (!replaced) {
        m_sessions.push_back(session.toVariantMap());
    }
    emit sessionsChanged();
}

void EngineClient::applyConfig(const QJsonObject &config)
{
    if (config.isEmpty()) {
        return;
    }
    m_rawConfig = config;
    m_edge = config.value(QStringLiteral("edge")).toString(QStringLiteral("right"));
    m_edgePosition = config.value(QStringLiteral("edge_position")).toDouble(0.5);
    m_sizePreset = config.value(QStringLiteral("size")).toString(QStringLiteral("medium"));
    m_peekSeconds = config.value(QStringLiteral("peek_seconds")).toInt(5);
    m_autoHide = config.value(QStringLiteral("auto_hide")).toBool(true);
    m_maxProviders = qBound(1, config.value(QStringLiteral("max_providers")).toInt(1), 5);
    m_idleSize = qBound(1.0, config.value(QStringLiteral("idle_size")).toDouble(1.0), 3.0);
    m_idleColor = config.value(QStringLiteral("idle_color")).toString(QStringLiteral("#000000"));
    m_nubWorking = config.value(QStringLiteral("nub_working")).toString(QStringLiteral("shiver"));
    m_nubWaiting = config.value(QStringLiteral("nub_waiting")).toString(QStringLiteral("pulse"));
    m_claudeLogo = config.value(QStringLiteral("claude_logo")).toString(QStringLiteral("pair"));
    m_grokLogo = config.value(QStringLiteral("grok_logo")).toString(QStringLiteral("pair"));
    m_notchColor = config.value(QStringLiteral("notch_color")).toString(QStringLiteral("#000000"));
    m_screenName = config.value(QStringLiteral("screen")).toString();
    m_dashboardPalette = config.value(QStringLiteral("dashboard_palette")).toString(QStringLiteral("mono"));
    m_dashboardColors.clear();
    for (const QJsonValue &color : config.value(QStringLiteral("dashboard_colors")).toArray()) {
        const QString hex = color.toString();
        m_dashboardColors.append(isHexColor(hex) ? hex.toUpper() : QString());
    }
    m_theme = knownTheme(config.value(QStringLiteral("theme")).toString());

    m_providerStates = config.value(QStringLiteral("providers")).toObject();
    m_favorites = stringList(config.value(QStringLiteral("favorites")));
    m_notchOrder = stringList(config.value(QStringLiteral("notch_order")));

    const QJsonObject alerts = config.value(QStringLiteral("alerts")).toObject();
    m_alertsEnabled = alerts.value(QStringLiteral("enabled")).toBool(true);
    m_alertsPausedUntil =
        QDateTime::fromString(alerts.value(QStringLiteral("paused_until")).toString(), Qt::ISODate);
    followPause();
    m_soundEnabled = alerts.value(QStringLiteral("sound")).toBool(true);
    m_systemNotifications = alerts.value(QStringLiteral("system_notifications")).toBool(false);
    m_openNotchOnAlert = alerts.value(QStringLiteral("open_notch")).toBool(true);
    m_openNotchSplit = alerts.value(QStringLiteral("open_notch_split")).toBool(false);
    m_openNotchFinished = alerts.value(QStringLiteral("open_notch_finished")).toBool(true);
    m_openNotchWaiting = alerts.value(QStringLiteral("open_notch_waiting")).toBool(true);
    m_openNotchLimits = alerts.value(QStringLiteral("open_notch_limits")).toBool(true);
    m_limitAlerts = alerts.value(QStringLiteral("limits")).toBool(true);
    m_soundFinished = alerts.value(QStringLiteral("sound_finished")).toString();
    m_soundWaiting = alerts.value(QStringLiteral("sound_waiting")).toString();

    emit configChanged();
}

void EngineClient::copilotSignIn()
{
    m_copilotLogin = QVariantMap{{QStringLiteral("state"), QStringLiteral("starting")}};
    emit copilotLoginChanged();
    sendJson(QJsonObject{{QStringLiteral("type"), QStringLiteral("copilot_sign_in")}});
}

void EngineClient::openCopilotVerification()
{
    const QString uri = m_copilotLogin.value(QStringLiteral("verification_uri")).toString();
    if (!uri.isEmpty()) {
        QDesktopServices::openUrl(QUrl(uri));
    }
}

void EngineClient::copyCopilotCode()
{
    const QString code = m_copilotLogin.value(QStringLiteral("user_code")).toString();
    if (!code.isEmpty()) {
        QGuiApplication::clipboard()->setText(code);
    }
}

void EngineClient::grokSignIn()
{
    m_grokLogin = QVariantMap{{QStringLiteral("state"), QStringLiteral("starting")}};
    emit grokLoginChanged();
    sendJson(QJsonObject{{QStringLiteral("type"), QStringLiteral("grok_sign_in")}});
}

void EngineClient::openGrokVerification()
{
    const QString uri = m_grokLogin.value(QStringLiteral("verification_uri")).toString();
    if (!uri.isEmpty()) {
        QDesktopServices::openUrl(QUrl(uri));
    }
}

void EngineClient::copyGrokCode()
{
    const QString code = m_grokLogin.value(QStringLiteral("user_code")).toString();
    if (!code.isEmpty()) {
        QGuiApplication::clipboard()->setText(code);
    }
}

void EngineClient::refresh(const QString &provider)
{
    QJsonObject obj{{QStringLiteral("type"), QStringLiteral("refresh")}};
    if (!provider.isEmpty()) {
        obj.insert(QStringLiteral("provider"), provider);
    }
    sendJson(obj);
}

void EngineClient::requestDashboard(int days)
{
    const int bounded = qBound(7, days, 90);
    if (bounded != m_dashboardDays) {
        clearAnalysis();
    }
    m_dashboardDays = bounded;
    // Without a connection the request would be dropped in silence and the
    // page would keep saying "Loading…" forever; say why instead.
    if (!m_connected) {
        m_dashboardLoading = false;
        m_dashboardError = QStringLiteral("The engine is not running, so there are no numbers to show.");
        emit dashboardChanged();
        return;
    }
    if (!m_dashboardError.isEmpty()) {
        m_dashboardError.clear();
    }
    // The numbers are on their way: the page says so instead of pretending
    // there is nothing to show.
    if (!m_dashboardLoading) {
        m_dashboardLoading = true;
        emit dashboardChanged();
    }
    QJsonObject obj{
        {QStringLiteral("type"), QStringLiteral("get_dashboard")},
        {QStringLiteral("days"), m_dashboardDays},
    };
    if (!m_dashboardSearch.isEmpty()) {
        obj.insert(QStringLiteral("search"), m_dashboardSearch);
    }
    if (!m_dashboardProject.isEmpty()) {
        obj.insert(QStringLiteral("project"), m_dashboardProject);
    }
    if (!m_dashboardSession.isEmpty()) {
        obj.insert(QStringLiteral("session"), m_dashboardSession);
    }
    sendJson(obj);
}

void EngineClient::clearAnalysis()
{
    // Advice belongs to the numbers it was asked about; they changed.
    m_analysisRequest.clear();
    if (!m_analysis.isEmpty()) {
        m_analysis.clear();
        emit analysisChanged();
    }
}

void EngineClient::analyzeUsage(const QString &model)
{
    if (!m_connected) {
        m_analysis = QVariantMap{{QStringLiteral("state"), QStringLiteral("failed")},
                                 {QStringLiteral("model"), model},
                                 {QStringLiteral("text"), QStringLiteral("The engine is not running.")}};
        emit analysisChanged();
        return;
    }
    m_analysisRequest = QUuid::createUuid().toString(QUuid::Id128).left(8);
    QJsonObject obj{
        {QStringLiteral("type"), QStringLiteral("analyze_usage")},
        {QStringLiteral("days"), m_dashboardDays},
        {QStringLiteral("model"), model},
        {QStringLiteral("request"), m_analysisRequest},
    };
    const QList<QPair<QString, QString>> scope = {
        {QStringLiteral("search"), m_dashboardSearch},
        {QStringLiteral("project"), m_dashboardProject},
        {QStringLiteral("session"), m_dashboardSession},
    };
    for (const auto &[key, value] : scope) {
        if (!value.isEmpty()) {
            obj.insert(key, value);
        }
    }
    m_analysis = QVariantMap{{QStringLiteral("state"), QStringLiteral("running")},
                             {QStringLiteral("model"), model}};
    emit analysisChanged();
    sendJson(obj);
}

void EngineClient::setDashboardSession(const QString &session)
{
    if (session == m_dashboardSession) {
        return;
    }
    clearAnalysis();
    m_dashboardSession = session;
    requestDashboard(m_dashboardDays);
}

void EngineClient::setDashboardProject(const QString &project)
{
    if (project == m_dashboardProject) {
        return;
    }
    clearAnalysis();
    m_dashboardProject = project;
    requestDashboard(m_dashboardDays);
}

void EngineClient::searchDashboard(const QString &search)
{
    // As the engine reads it: at most 8 words from 200 characters.
    const QStringList words = search.left(200).toLower().split(QRegularExpression(QStringLiteral("\\s+")),
                                                            Qt::SkipEmptyParts);
    const QString normal = words.mid(0, 8).join(QLatin1Char(' '));
    if (normal == m_dashboardSearch) {
        return;
    }
    clearAnalysis();
    m_dashboardSearch = normal;
    requestDashboard(m_dashboardDays);
}

void EngineClient::openChat(const QVariantMap &chat)
{
    QJsonObject obj{{QStringLiteral("type"), QStringLiteral("open_chat")}};
    for (const char *key : {"provider", "id", "cwd", "title", "surface"}) {
        const QString value = chat.value(QLatin1String(key)).toString();
        if (!value.isEmpty()) {
            obj.insert(QLatin1String(key), value);
        }
    }
    sendJson(obj);
}

void EngineClient::markRead(const QVariantList &chats)
{
    QJsonArray refs;
    for (const QVariant &value : chats) {
        const QVariantMap chat = value.toMap();
        const QString provider = chat.value(QStringLiteral("provider")).toString();
        const QString id = chat.value(QStringLiteral("id")).toString();
        if (chat.value(QStringLiteral("unread")).toBool() && !provider.isEmpty() && !id.isEmpty()) {
            refs.append(QJsonObject{{QStringLiteral("provider"), provider}, {QStringLiteral("id"), id}});
        }
    }
    if (refs.isEmpty()) {
        return;
    }
    // The engine answers with activity_updated, which clears the marks here.
    sendJson(QJsonObject{{QStringLiteral("type"), QStringLiteral("mark_read")},
                         {QStringLiteral("chats"), refs}});
}

void EngineClient::answerPermission(const QString &id, bool allow, bool always)
{
    // The engine answers with permissions_updated, which takes it off here.
    sendJson(QJsonObject{{QStringLiteral("type"), QStringLiteral("answer_permission")},
                         {QStringLiteral("id"), id},
                         {QStringLiteral("allow"), allow},
                         {QStringLiteral("always"), always}});
}

void EngineClient::setAnswersPermissions(bool enabled)
{
    sendJson(QJsonObject{{QStringLiteral("type"), QStringLiteral("set_answer_permissions")},
                         {QStringLiteral("enabled"), enabled}});
}

QStringList EngineClient::unreadLiveChats() const
{
    QStringList ids;
    for (const QVariant &value : m_chats) {
        const QVariantMap chat = value.toMap();
        if (chat.value(QStringLiteral("unread")).toBool() && chat.value(QStringLiteral("live")).toBool()) {
            ids.append(chat.value(QStringLiteral("id")).toString());
        }
    }
    return ids;
}

void EngineClient::windowFocused(qint64 pid, const QString &title)
{
    QJsonObject obj{{QStringLiteral("type"), QStringLiteral("window_focused")},
                    {QStringLiteral("pid"), pid}};
    if (!title.isEmpty()) {
        obj.insert(QStringLiteral("title"), title);
    }
    sendJson(obj);
}

void EngineClient::pushConfig()
{
    if (m_rawConfig.isEmpty()) {
        m_rawConfig = QJsonObject{
            {QStringLiteral("edge"), m_edge},
            {QStringLiteral("edge_position"), m_edgePosition},
            {QStringLiteral("size"), m_sizePreset},
            {QStringLiteral("accent"), QStringLiteral("plasma")},
            {QStringLiteral("peek_seconds"), m_peekSeconds},
            {QStringLiteral("auto_hide"), m_autoHide},
            {QStringLiteral("max_providers"), m_maxProviders},
            {QStringLiteral("idle_size"), m_idleSize},
            {QStringLiteral("idle_color"), m_idleColor},
            {QStringLiteral("nub_working"), m_nubWorking},
            {QStringLiteral("nub_waiting"), m_nubWaiting},
            {QStringLiteral("claude_logo"), m_claudeLogo},
            {QStringLiteral("grok_logo"), m_grokLogo},
            {QStringLiteral("notch_color"), m_notchColor},
            {QStringLiteral("screen"), m_screenName},
            {QStringLiteral("dashboard_palette"), m_dashboardPalette},
            {QStringLiteral("dashboard_colors"), QJsonArray::fromStringList(m_dashboardColors)},
            {QStringLiteral("theme"), m_theme},
            {QStringLiteral("providers"), m_providerStates},
            {QStringLiteral("favorites"), QJsonArray::fromStringList(m_favorites)},
            {QStringLiteral("notch_order"), QJsonArray::fromStringList(m_notchOrder)},
            {QStringLiteral("alerts"),
             QJsonObject{
                 {QStringLiteral("enabled"), m_alertsEnabled},
                 {QStringLiteral("sound"), m_soundEnabled},
                 {QStringLiteral("sound_finished"), m_soundFinished},
                 {QStringLiteral("sound_waiting"), m_soundWaiting},
                 {QStringLiteral("system_notifications"), m_systemNotifications},
                 {QStringLiteral("open_notch"), m_openNotchOnAlert},
                 {QStringLiteral("open_notch_split"), m_openNotchSplit},
                 {QStringLiteral("open_notch_finished"), m_openNotchFinished},
                 {QStringLiteral("open_notch_waiting"), m_openNotchWaiting},
                 {QStringLiteral("open_notch_limits"), m_openNotchLimits},
                 {QStringLiteral("limits"), m_limitAlerts},
                 {QStringLiteral("mute_cursor"), false},
                 {QStringLiteral("mute_claude_code"), false},
                 {QStringLiteral("mute_claude_desktop"), false},
                 {QStringLiteral("mute_copilot"), false},
                 {QStringLiteral("mute_grok_bot"), false},
                 {QStringLiteral("mute_codex"), false},
             }},
        };
    } else {
        m_rawConfig.insert(QStringLiteral("edge"), m_edge);
        m_rawConfig.insert(QStringLiteral("edge_position"), m_edgePosition);
        m_rawConfig.insert(QStringLiteral("size"), m_sizePreset);
        m_rawConfig.insert(QStringLiteral("peek_seconds"), m_peekSeconds);
        m_rawConfig.insert(QStringLiteral("auto_hide"), m_autoHide);
        m_rawConfig.insert(QStringLiteral("max_providers"), m_maxProviders);
        m_rawConfig.insert(QStringLiteral("idle_size"), m_idleSize);
        m_rawConfig.insert(QStringLiteral("idle_color"), m_idleColor);
        m_rawConfig.insert(QStringLiteral("nub_working"), m_nubWorking);
        m_rawConfig.insert(QStringLiteral("nub_waiting"), m_nubWaiting);
        m_rawConfig.insert(QStringLiteral("claude_logo"), m_claudeLogo);
        m_rawConfig.insert(QStringLiteral("grok_logo"), m_grokLogo);
        m_rawConfig.insert(QStringLiteral("notch_color"), m_notchColor);
        m_rawConfig.insert(QStringLiteral("screen"), m_screenName);
        m_rawConfig.insert(QStringLiteral("dashboard_palette"), m_dashboardPalette);
        m_rawConfig.insert(QStringLiteral("dashboard_colors"), QJsonArray::fromStringList(m_dashboardColors));
        m_rawConfig.insert(QStringLiteral("theme"), m_theme);
        m_rawConfig.insert(QStringLiteral("providers"), m_providerStates);
        m_rawConfig.insert(QStringLiteral("favorites"), QJsonArray::fromStringList(m_favorites));
        m_rawConfig.insert(QStringLiteral("notch_order"), QJsonArray::fromStringList(m_notchOrder));
        QJsonObject alerts = m_rawConfig.value(QStringLiteral("alerts")).toObject();
        alerts.insert(QStringLiteral("enabled"), m_alertsEnabled);
        alerts.insert(QStringLiteral("sound"), m_soundEnabled);
        alerts.insert(QStringLiteral("sound_finished"), m_soundFinished);
        alerts.insert(QStringLiteral("sound_waiting"), m_soundWaiting);
        alerts.insert(QStringLiteral("system_notifications"), m_systemNotifications);
        alerts.insert(QStringLiteral("open_notch"), m_openNotchOnAlert);
        alerts.insert(QStringLiteral("open_notch_split"), m_openNotchSplit);
        alerts.insert(QStringLiteral("open_notch_finished"), m_openNotchFinished);
        alerts.insert(QStringLiteral("open_notch_waiting"), m_openNotchWaiting);
        alerts.insert(QStringLiteral("open_notch_limits"), m_openNotchLimits);
        alerts.insert(QStringLiteral("limits"), m_limitAlerts);
        if (!alertsPaused()) {
            alerts.remove(QStringLiteral("paused_until"));
        } else {
            alerts.insert(QStringLiteral("paused_until"),
                          m_alertsPausedUntil.toUTC().toString(Qt::ISODate));
        }
        m_rawConfig.insert(QStringLiteral("alerts"), alerts);
    }

    // Ensure accent is a valid externally-tagged enum for serde.
    if (!m_rawConfig.value(QStringLiteral("accent")).isObject()
        && m_rawConfig.value(QStringLiteral("accent")).toString() == QLatin1String("plasma")) {
        m_rawConfig.insert(QStringLiteral("accent"), QStringLiteral("plasma"));
    }

    sendJson(QJsonObject{
        {QStringLiteral("type"), QStringLiteral("set_config")},
        {QStringLiteral("config"), m_rawConfig},
    });
}

void EngineClient::setEdge(const QString &edge)
{
    m_edge = edge;
    emit configChanged();
    pushConfig();
}

void EngineClient::setEdgePosition(double pos)
{
    m_edgePosition = qBound(0.0, pos, 1.0);
    emit configChanged();
    pushConfig();
}

void EngineClient::setSizePreset(const QString &size)
{
    m_sizePreset = size;
    emit configChanged();
    pushConfig();
}

void EngineClient::setAutoHide(bool hide)
{
    m_autoHide = hide;
    emit configChanged();
    pushConfig();
}

void EngineClient::setMaxProviders(int count)
{
    m_maxProviders = qBound(1, count, 5);
    emit configChanged();
    pushConfig();
}

void EngineClient::setIdleSize(double size)
{
    m_idleSize = qBound(1.0, size, 3.0);
    emit configChanged();
    pushConfig();
}

void EngineClient::setNubWorking(const QString &motion)
{
    m_nubWorking = motion;
    emit configChanged();
    pushConfig();
}

void EngineClient::setNubWaiting(const QString &motion)
{
    m_nubWaiting = motion;
    emit configChanged();
    pushConfig();
}

void EngineClient::setClaudeLogo(const QString &style)
{
    m_claudeLogo = style;
    emit configChanged();
    pushConfig();
}

void EngineClient::setGrokLogo(const QString &style)
{
    m_grokLogo = style;
    emit configChanged();
    pushConfig();
}

void EngineClient::setIdleColor(const QString &color)
{
    if (!isHexColor(color)) {
        return;
    }
    m_idleColor = color.toUpper();
    emit configChanged();
    pushConfig();
}

void EngineClient::setNotchColor(const QString &color)
{
    if (!isHexColor(color)) {
        return;
    }
    m_notchColor = color.toUpper();
    emit configChanged();
    pushConfig();
}

void EngineClient::setDashboardPalette(const QString &name)
{
    static const QStringList known = {QStringLiteral("mono"), QStringLiteral("vivid"),
                                      QStringLiteral("colorblind")};
    if (!known.contains(name)) {
        return;
    }
    m_dashboardPalette = name;
    emit configChanged();
    pushConfig();
}

void EngineClient::setTheme(const QString &name)
{
    if (knownTheme(name) != name) {
        return;
    }
    m_theme = name;
    emit configChanged();
    pushConfig();
}

void EngineClient::setDashboardColor(int index, const QString &color)
{
    // As many series as the engine keeps (`DASHBOARD_SERIES`).
    if (index < 0 || index >= 6 || (!color.isEmpty() && !isHexColor(color))) {
        return;
    }
    while (m_dashboardColors.size() <= index) {
        m_dashboardColors.append(QString());
    }
    m_dashboardColors[index] = color.toUpper();
    while (!m_dashboardColors.isEmpty() && m_dashboardColors.last().isEmpty()) {
        m_dashboardColors.removeLast();
    }
    emit configChanged();
    pushConfig();
}

void EngineClient::setScreenName(const QString &name)
{
    m_screenName = name;
    emit configChanged();
    pushConfig();
}

QVariantList EngineClient::screens() const
{
    QVariantList out;
    const QScreen *primary = QGuiApplication::primaryScreen();
    for (const QScreen *screen : QGuiApplication::screens()) {
        const QString model = screen->model().isEmpty()
            ? screen->manufacturer()
            : screen->manufacturer().isEmpty() || screen->model().startsWith(screen->manufacturer())
                ? screen->model()
                : screen->manufacturer() + QLatin1Char(' ') + screen->model();
        out.push_back(QVariantMap{
            {QStringLiteral("name"), screen->name()},
            {QStringLiteral("model"), model.trimmed()},
            {QStringLiteral("width"), screen->size().width()},
            {QStringLiteral("height"), screen->size().height()},
            {QStringLiteral("primary"), screen == primary},
        });
    }
    return out;
}

void EngineClient::placeOnScreen(QWindow *window)
{
    if (!window) {
        return;
    }
    QScreen *target = nullptr;
    for (QScreen *screen : QGuiApplication::screens()) {
        if (screen->name() == m_screenName) {
            target = screen;
            break;
        }
    }
    if (!target) {
        target = QGuiApplication::primaryScreen();
    }
    LayerShellQt::Window *layer = LayerShellQt::Window::get(window);
    if (!layer) {
        return;
    }
    // Unplugging the output dismisses the surface; keep the window so it can
    // be mapped again on the primary screen instead of quitting the app.
    layer->setCloseOnDismissed(false);
    if (!target || (layer->screen() == target && window->screen() == target)) {
        return;
    }
    // The output is fixed when the layer surface is created, so the surface
    // has to be torn down and mapped again on the new one.
    const bool shown = window->isVisible();
    if (shown) {
        window->hide();
    }
    window->setScreen(target);
    layer->setScreen(target);
    if (shown) {
        window->show();
    }
}

void EngineClient::setProviderEnabled(const QString &id, bool enabled)
{
    if (id.isEmpty()) {
        return;
    }
    m_providerStates.insert(id, enabled);
    emit configChanged();
    pushConfig();
}

QVariantList EngineClient::providers() const
{
    QVariantList list;
    for (const QVariant &entry : m_providerCatalog) {
        QVariantMap map = entry.toMap();
        const QString id = map.value(QStringLiteral("id")).toString();
        if (id.isEmpty()) {
            continue;
        }
        map.insert(QStringLiteral("name"), map.value(QStringLiteral("display_name")));
        map.remove(QStringLiteral("display_name"));
        map.insert(QStringLiteral("enabled"), m_providerStates.value(id).toBool(true));
        const bool favorite = m_favorites.contains(id);
        // An engine that does not say found everything.
        const bool detected = map.value(QStringLiteral("detected"), true).toBool();
        map.insert(QStringLiteral("favorite"), favorite);
        map.insert(QStringLiteral("detected"), detected);
        map.insert(QStringLiteral("group"), favorite ? QStringLiteral("favorites")
                                            : detected ? QStringLiteral("detected")
                                                       : QStringLiteral("other"));
        list.append(map);
    }
    if (!list.isEmpty()) {
        // Popular ones lead their group in their own order; the rest go A to Z.
        std::stable_sort(list.begin(), list.end(), [](const QVariant &a, const QVariant &b) {
            const QVariantMap x = a.toMap(), y = b.toMap();
            const auto rank = [](const QVariantMap &m) {
                const QString group = m.value(QStringLiteral("group")).toString();
                return group == QLatin1String("favorites") ? 0 : group == QLatin1String("detected") ? 1 : 2;
            };
            if (rank(x) != rank(y)) {
                return rank(x) < rank(y);
            }
            const QString xi = x.value(QStringLiteral("id")).toString();
            const QString yi = y.value(QStringLiteral("id")).toString();
            const auto popular = [](const QString &id) {
                const int r = popularRank(id);
                return r < 0 ? INT_MAX : r;
            };
            if (popular(xi) != popular(yi)) {
                return popular(xi) < popular(yi);
            }
            return QString::compare(x.value(QStringLiteral("name")).toString(),
                                    y.value(QStringLiteral("name")).toString(), Qt::CaseInsensitive) < 0;
        });
        return list;
    }
    // An engine old enough not to announce its registry: the config still
    // names what it knows, and readings carry display names.
    for (auto it = m_providerStates.begin(); it != m_providerStates.end(); ++it) {
        list.append(QVariantMap{
            {QStringLiteral("id"), it.key()},
            {QStringLiteral("name"), displayName(it.key())},
            {QStringLiteral("enabled"), it.value().toBool(true)},
            {QStringLiteral("detected"), true},
            {QStringLiteral("group"), QStringLiteral("detected")},
        });
    }
    return list;
}

bool EngineClient::providerEnabled(const QString &id) const
{
    return m_providerStates.value(id).toBool(true);
}

QVariantList EngineClient::notchProviders() const
{
    // The registry's own order, then the user's on top of it.
    QVariantList all;
    for (const QVariant &entry : m_providerCatalog) {
        const QVariantMap map = entry.toMap();
        const QString id = map.value(QStringLiteral("id")).toString();
        if (!id.isEmpty() && m_providerStates.value(id).toBool(true)) {
            all.append(QVariantMap{{QStringLiteral("id"), id},
                                   {QStringLiteral("name"), map.value(QStringLiteral("display_name"))}});
        }
    }
    const auto place = [this](const QVariant &item) {
        const int at = m_notchOrder.indexOf(item.toMap().value(QStringLiteral("id")).toString());
        return at < 0 ? int(m_notchOrder.size()) : at;
    };
    std::stable_sort(all.begin(), all.end(), [&place](const QVariant &a, const QVariant &b) {
        return place(a) < place(b);
    });
    return all;
}

void EngineClient::setFavorite(const QString &id, bool favorite)
{
    if (id.isEmpty() || m_favorites.contains(id) == favorite) {
        return;
    }
    if (favorite) {
        m_favorites.append(id);
    } else {
        m_favorites.removeAll(id);
    }
    emit configChanged();
    pushConfig();
}

void EngineClient::moveInNotch(const QString &id, int by)
{
    QStringList order;
    for (const QVariant &item : notchProviders()) {
        order.append(item.toMap().value(QStringLiteral("id")).toString());
    }
    const int from = order.indexOf(id);
    const int to = qBound(0, from + by, int(order.size()) - 1);
    if (from < 0 || to == from) {
        return;
    }
    order.move(from, to);
    m_notchOrder = order;
    emit configChanged();
    pushConfig();
}

void EngineClient::setAlertsEnabled(bool enabled)
{
    m_alertsEnabled = enabled;
    emit configChanged();
    pushConfig();
}

bool EngineClient::alertsPaused() const
{
    return m_alertsPausedUntil.isValid() && m_alertsPausedUntil > QDateTime::currentDateTimeUtc();
}

QString EngineClient::alertsPausedUntil() const
{
    return alertsPaused() ? m_alertsPausedUntil.toLocalTime().toString(QStringLiteral("HH:mm")) : QString();
}

// Wakes when the pause ends. A minute at a time, because a timer does not
// count the time the computer sleeps.
void EngineClient::followPause()
{
    if (!alertsPaused()) {
        m_pauseTimer.stop();
        return;
    }
    const qint64 left = QDateTime::currentDateTimeUtc().msecsTo(m_alertsPausedUntil) + 50;
    m_pauseTimer.start(int(qMin<qint64>(left, 60 * 1000)));
}

void EngineClient::pauseAlerts(const QDateTime &until)
{
    m_alertsPausedUntil = until;
    followPause();
    emit configChanged();
    pushConfig();
}

void EngineClient::pauseAlertsForAnHour()
{
    pauseAlerts(QDateTime::currentDateTimeUtc().addSecs(3600));
}

void EngineClient::pauseAlertsUntilMorning()
{
    const QDateTime now = QDateTime::currentDateTime();
    const QTime morning(8, 0);
    pauseAlerts(QDateTime(now.time() < morning ? now.date() : now.date().addDays(1), morning));
}

void EngineClient::resumeAlerts()
{
    pauseAlerts(QDateTime());
}

void EngineClient::setSoundEnabled(bool enabled)
{
    m_soundEnabled = enabled;
    emit configChanged();
    pushConfig();
}

void EngineClient::setSystemNotifications(bool enabled)
{
    m_systemNotifications = enabled;
    emit configChanged();
    pushConfig();
}

void EngineClient::setOpenNotchOnAlert(bool open)
{
    m_openNotchOnAlert = open;
    emit configChanged();
    pushConfig();
}

void EngineClient::setOpenNotchSplit(bool split)
{
    // Start from what the single switch said, so nothing changes yet.
    if (split) {
        m_openNotchFinished = m_openNotchOnAlert;
        m_openNotchWaiting = m_openNotchOnAlert;
        m_openNotchLimits = m_openNotchOnAlert;
    }
    m_openNotchSplit = split;
    emit configChanged();
    pushConfig();
}

void EngineClient::setOpenNotchFinished(bool open)
{
    m_openNotchFinished = open;
    emit configChanged();
    pushConfig();
}

void EngineClient::setOpenNotchWaiting(bool open)
{
    m_openNotchWaiting = open;
    emit configChanged();
    pushConfig();
}

void EngineClient::setOpenNotchLimits(bool open)
{
    m_openNotchLimits = open;
    emit configChanged();
    pushConfig();
}

void EngineClient::setLimitAlerts(bool enabled)
{
    m_limitAlerts = enabled;
    emit configChanged();
    pushConfig();
}

void EngineClient::setSoundFinished(const QString &name)
{
    m_soundFinished = name;
    emit configChanged();
    pushConfig();
}

void EngineClient::setSoundWaiting(const QString &name)
{
    m_soundWaiting = name;
    emit configChanged();
    pushConfig();
}

QString EngineClient::displayName(const QString &provider) const
{
    for (const QVariant &item : m_readings) {
        const QVariantMap map = item.toMap();
        if (map.value(QStringLiteral("provider")).toString() == provider) {
            return map.value(QStringLiteral("display_name")).toString();
        }
    }
    return provider;
}

// On Wayland a window mask is the surface's input region: everything outside
// these rectangles lets the pointer through to whatever is underneath.
void EngineClient::setInputRegion(QWindow *window, const QVariantList &rects)
{
    if (!window) {
        return;
    }
    QRegion region;
    for (const QVariant &item : rects) {
        const QRect rect = item.toRectF().toAlignedRect();
        if (!rect.isEmpty()) {
            region += rect;
        }
    }
    // An empty mask means "no mask", which would swallow the whole surface.
    if (region.isEmpty()) {
        region = QRegion(0, 0, 1, 1);
    }
    window->setMask(region);
}

void EngineClient::openSettings()
{
    emit openSettingsRequested();
}

void EngineClient::openDashboard()
{
    emit openDashboardRequested();
}

void EngineClient::triggerPeek(const QString &provider, const QString &label, const QString &kind)
{
    bool open = m_openNotchOnAlert;
    if (m_openNotchSplit) {
        if (kind == QLatin1String("finished")) {
            open = m_openNotchFinished;
        } else if (kind.startsWith(QLatin1String("limit"))) {
            open = m_openNotchLimits;
        } else {
            open = m_openNotchWaiting;
        }
    }
    if (!announces() || !open) {
        return;
    }
    m_peekProvider = provider;
    m_peekLabel = label;
    m_peekKind = kind;
    m_peekOpen = true;
    emit peekOpenChanged();
    m_peekTimer.start(m_peekSeconds * 1000);
}
