import QtQuick
import OmegaNotch

// One click to sign in to Grok: the engine asks x.ai for a code and x.ai's page
// opens with it filled in, so signing in is a look and a confirm. The code is
// on the clipboard too, in case the page asks. Shown only while the Grok ring
// has no working sign-in.
Column {
    id: root

    readonly property var login: Engine.grokLogin
    readonly property string state_: login.state || ""
    readonly property bool needsAuth: {
        const list = Engine.readings
        for (let i = 0; i < list.length; ++i) {
            if (list[i].provider === "grok_bot")
                return list[i].status === "needs_auth"
        }
        return false
    }

    function providerEnabled(id) {
        const list = Engine.providers
        for (let i = 0; i < list.length; ++i) {
            if (list[i].id === id)
                return list[i].enabled
        }
        return true
    }

    // For the card around this: `visible` would not do, since it is false for
    // as long as the card itself is hidden.
    readonly property bool wanted: providerEnabled("grok_bot")
        && (needsAuth || state_ === "starting" || state_ === "pending" || state_ === "failed")

    visible: wanted
    spacing: 8
    topPadding: 2
    bottomPadding: 6

    Text {
        width: parent.width
        visible: root.state_ === "failed"
        text: root.login.message || "Sign-in failed"
        color: Theme.critical
        font.pixelSize: 12
        wrapMode: Text.Wrap
    }

    SettingsButton {
        visible: root.state_ !== "pending"
        text: root.state_ === "starting" ? "Asking x.ai for a code…" : "Sign in to Grok"
        enabled_: Engine.connected && root.state_ !== "starting"
        onClicked: Engine.grokSignIn()
    }

    Rectangle {
        visible: root.state_ === "pending"
        width: parent.width
        height: pending.implicitHeight + 24
        radius: 10
        color: Theme.panelHover

        Column {
            id: pending
            x: 12
            y: 12
            width: parent.width - 24
            spacing: 10

            Text {
                width: parent.width
                text: "Check that the x.ai page that just opened shows this code, then confirm. It is already copied, in case the page asks for it. The ring fills in by itself a few seconds later."
                color: Theme.textSecondary
                font.pixelSize: 12
                wrapMode: Text.Wrap
            }
            Text {
                text: root.login.user_code || ""
                color: Theme.text
                font.pixelSize: 22
                font.weight: Font.DemiBold
                font.letterSpacing: 2
                font.family: "monospace"
            }
            Row {
                spacing: 8
                SettingsButton {
                    text: "Open x.ai"
                    onClicked: Engine.openGrokVerification()
                }
                SettingsButton {
                    text: "Copy code"
                    onClicked: Engine.copyGrokCode()
                }
            }
        }
    }
}
