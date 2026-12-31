cmake_minimum_required(VERSION 3.21)
project(omega-notch-plasma VERSION 0.0.10 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
set(CMAKE_AUTORCC ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Quick Qml Network DBus)
find_package(LayerShellQt REQUIRED)
find_package(KF6IdleTime REQUIRED)

qt_standard_project_setup(REQUIRES 6.5)
qt_policy(SET QTP0001 NEW)
qt_policy(SET QTP0004 NEW)

qt_add_executable(omega-notch-plasma
    src/main.cpp
    src/engineclient.cpp
    src/engineclient.h
    src/focuswatcher.cpp
    src/focuswatcher.h
    src/notifications.cpp
    src/notifications.h
    src/updatechecker.cpp
    src/updatechecker.h
)

set_source_files_properties(qml/Theme.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)

qt_add_qml_module(omega-notch-plasma
    URI OmegaNotch
    VERSION 1.0
    QML_FILES
        qml/Main.qml
        qml/Theme.qml
        qml/NotchShape.qml
        qml/NubMotion.qml
        qml/ProviderRing.qml
        qml/ProviderGlyph.qml
        qml/ProviderLogo.qml
        qml/BotAvatar.qml
        qml/DetailCard.qml
        qml/PermissionPanel.qml
        qml/NeedsYouList.qml
        qml/UsageRow.qml
        qml/TokenPanel.qml
        qml/ChatRow.qml
        qml/ToolButton.qml
        qml/DashboardWindow.qml
        qml/DashCard.qml
        qml/FocusRing.qml
        qml/DashSegmented.qml
        qml/DashRing.qml
        qml/DashLimitCard.qml
        qml/DashUsageChart.qml
        qml/DashCostBreakdown.qml
        qml/DashChatRow.qml
        qml/DashModelTable.qml
        qml/DashSessionRow.qml
        qml/SettingsWindow.qml
        qml/SettingsSwitch.qml
        qml/SettingsSegmented.qml
        qml/SettingsButton.qml
        qml/SettingsIcon.qml
        qml/SettingsToggle.qml
        qml/SettingsToolTip.qml
        qml/CopilotSignIn.qml
        qml/GrokSignIn.qml
)

target_compile_definitions(omega-notch-plasma PRIVATE OMEGA_NOTCH_VERSION="${PROJECT_VERSION}")

target_link_libraries(omega-notch-plasma PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Quick
    Qt6::Qml
    Qt6::Network
    Qt6::DBus
    LayerShellQt::Interface
    KF6::IdleTime
)

install(TARGETS omega-notch-plasma RUNTIME DESTINATION bin)
