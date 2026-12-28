import QtQuick
import OmegaNotch

// One limit window: what it is, when it resets, and how much is gone.
Column {
    id: root

    property var window
    // Set when the recent pace empties it before the reset.
    property var forecast: null
    property real now: Date.now()
    property real scale_: 1.0
    property bool stale: false

    readonly property real pct: window ? Math.max(0, Math.min(100, Number(window.used_pct) || 0)) : 0

    spacing: 6 * scale_

    Item {
        width: parent.width
        height: name.implicitHeight

        Text {
            id: name
            anchors.left: parent.left
            anchors.right: reset.left
            anchors.rightMargin: 8 * root.scale_
            text: root.window ? (root.window.label || "Usage") : ""
            color: Theme.text
            font.pixelSize: 12.5 * root.scale_
            elide: Text.ElideRight
        }
        Text {
            id: reset
            anchors.right: parent.right
            anchors.baseline: name.baseline
            // An old reading's window may have reset since: its number is history.
            text: !root.window ? ""
                : root.stale && root.window.resets_at && new Date(root.window.resets_at).getTime() <= root.now
                    ? "Has reset since"
                    : Theme.resetsIn(root.window.resets_at, root.now)
            color: Theme.textSecondary
            font.pixelSize: 11.5 * root.scale_
        }
    }

    Rectangle {
        width: parent.width
        height: 4 * root.scale_
        radius: height / 2
        color: Theme.track

        Rectangle {
            width: Math.max(root.pct > 0 ? parent.height : 0, parent.width * root.pct / 100)
            height: parent.height
            radius: height / 2
            color: Theme.usageColor(root.pct)
            Behavior on width { NumberAnimation { duration: 400; easing.type: Easing.OutCubic } }
        }
    }

    Item {
        width: parent.width
        height: used.implicitHeight

        Text {
            id: used
            text: Math.round(root.pct) + "% used"
            color: Theme.textSecondary
            font.pixelSize: 11 * root.scale_
            font.features: { "tnum": 1 }
        }
        Text {
            anchors.right: parent.right
            anchors.left: used.right
            anchors.leftMargin: 8 * root.scale_
            horizontalAlignment: Text.AlignRight
            readonly property var at: root.forecast ? new Date(root.forecast.runs_out_at) : null
            visible: at !== null && !root.stale && at.getTime() > root.now
                     && at < new Date(root.window.resets_at)
            text: at ? "At this pace, out ~" + Qt.formatTime(at, "HH:mm") : ""
            color: Theme.watch
            elide: Text.ElideRight
            font.pixelSize: 11 * root.scale_
            font.features: { "tnum": 1 }
        }
    }
}
