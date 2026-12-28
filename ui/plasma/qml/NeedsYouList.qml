import QtQuick
import OmegaNotch

// Everything waiting for you, from every tool, in whichever card is open:
// permission requests first, then the sessions stopped the longest.
Column {
    id: root

    property var permissions: []
    // Chats stopped for you. One with no id is a tool that only says it waits.
    property var waiting: []
    property real now: Date.now()
    property real scale_: 1.0

    property bool inView: true

    readonly property int maxRows: permissions.length > 0 ? 2 : 4
    readonly property int count: permissions.length + waiting.length

    spacing: 9 * scale_

    Text {
        text: "NEEDS YOU · " + root.count
        color: Theme.waiting
        font.pixelSize: 10.5 * root.scale_
        font.weight: Font.DemiBold
        font.letterSpacing: 0.6
    }

    PermissionPanel {
        width: parent.width
        visible: root.permissions.length > 0
        requests: root.permissions
        inView: root.inView
        scale_: root.scale_
    }

    Repeater {
        model: root.waiting.slice(0, root.maxRows)
        delegate: Item {
            id: row
            required property var modelData
            readonly property bool opens: !!modelData.id
            readonly property string tool: modelData.tool || ""

            width: root.width
            implicitHeight: title.implicitHeight + sub.implicitHeight + 2 * root.scale_

            Accessible.role: opens ? Accessible.Button : Accessible.StaticText
            Accessible.name: title.text + ", " + sub.text + ", waiting for you"
            Accessible.onPressAction: if (row.opens) Engine.openChat(row.modelData)

            Rectangle {
                anchors.fill: parent
                anchors.margins: -4 * root.scale_
                radius: 6 * root.scale_
                color: Theme.panelHover
                visible: click.containsMouse
            }
            MouseArea {
                id: click
                enabled: row.opens
                anchors.fill: parent
                anchors.margins: -4 * root.scale_
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: Engine.openChat(row.modelData)
            }

            ProviderGlyph {
                id: glyph
                width: 16 * root.scale_
                height: width
                anchors.verticalCenter: title.verticalCenter
                provider: row.modelData.provider
            }
            Text {
                id: title
                anchors.left: glyph.right
                anchors.leftMargin: 9 * root.scale_
                anchors.right: when.left
                anchors.rightMargin: 8 * root.scale_
                text: row.modelData.title || row.tool
                textFormat: Text.PlainText
                color: Theme.text
                font.pixelSize: 12.5 * root.scale_
                font.weight: Font.DemiBold
                elide: Text.ElideRight
            }
            Text {
                id: when
                anchors.right: parent.right
                anchors.baseline: title.baseline
                text: Theme.ago(row.modelData.updated_at, root.now)
                color: Theme.waiting
                font.pixelSize: 11 * root.scale_
                font.features: { "tnum": 1 }
            }
            Text {
                id: sub
                anchors.left: title.left
                anchors.right: parent.right
                anchors.top: title.bottom
                anchors.topMargin: 2 * root.scale_
                text: [row.modelData.title ? row.tool : "Waiting in its own window", row.modelData.project, row.modelData.surface]
                    .filter(part => !!part).join("  ·  ")
                textFormat: Text.PlainText
                color: Theme.textSecondary
                font.pixelSize: 11 * root.scale_
                elide: Text.ElideRight
            }
        }
    }

    Text {
        visible: root.waiting.length > root.maxRows
        text: "+" + (root.waiting.length - root.maxRows) + " more"
        color: Theme.textSecondary
        font.pixelSize: 11 * root.scale_
    }
}
