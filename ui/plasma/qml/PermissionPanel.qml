import QtQuick
import OmegaNotch

// What a Claude Code session asks leave to do, with Allow and Deny. The same
// prompt is open in the terminal; whichever is answered first counts.
Column {
    id: root

    property var requests: []
    property real scale_: 1.0
    // The card fits its window, so none of this is cut off.
    property bool inView: true

    readonly property var request: requests.length > 0 ? requests[0] : null
    readonly property string requestId: request ? request.id : ""
    // A request that just slid under the pointer is not clicked by accident.
    property bool settled: false
    // The end of the text has been on screen. Nothing is allowed unread.
    property bool readToEnd: false
    readonly property bool canAllow: inView && settled && readToEnd && request !== null && request.whole
    readonly property bool canDeny: settled && request !== null

    onRequestIdChanged: rearm()
    onVisibleChanged: rearm()
    function rearm() {
        settled = false
        readToEnd = false
        scroll.contentY = 0
        if (visible && requestId.length > 0)
            settle.restart()
    }
    function checkEnd() {
        if (visible && settled && scroll.contentY + scroll.height >= scroll.contentHeight - 2)
            readToEnd = true
    }
    onSettledChanged: checkEnd()

    Timer {
        id: settle
        interval: 700
        onTriggered: root.settled = true
    }

    spacing: 8 * scale_

    Item {
        width: parent.width
        height: heading.implicitHeight

        Text {
            id: heading
            anchors.left: parent.left
            anchors.right: count.left
            anchors.rightMargin: 8 * root.scale_
            text: root.request ? "Allow " + root.request.tool + (root.request.project ? " in " + root.request.project : "") + "?" : ""
            textFormat: Text.PlainText
            color: Theme.waiting
            font.pixelSize: 12.5 * root.scale_
            font.weight: Font.DemiBold
            elide: Text.ElideRight
        }
        Text {
            id: count
            anchors.right: parent.right
            anchors.baseline: heading.baseline
            text: root.requests.length > 1 ? "1 of " + root.requests.length : ""
            color: Theme.textSecondary
            font.pixelSize: 11 * root.scale_
        }
    }

    Text {
        width: parent.width
        visible: text.length > 0
        text: root.request && root.request.description ? root.request.description : ""
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        color: Theme.textSecondary
        font.pixelSize: 11.5 * root.scale_
    }

    Rectangle {
        width: parent.width
        height: Math.min(detail.implicitHeight, 150 * root.scale_) + 16 * root.scale_
        radius: 8 * root.scale_
        color: Theme.track
        clip: true

        Flickable {
            id: scroll
            anchors.fill: parent
            anchors.margins: 8 * root.scale_
            contentWidth: width
            contentHeight: detail.implicitHeight
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            onContentYChanged: root.checkEnd()
            onHeightChanged: root.checkEnd()

            Text {
                id: detail
                width: scroll.width
                text: root.request ? root.request.detail : ""
                textFormat: Text.PlainText
                wrapMode: Text.WrapAnywhere
                color: Theme.text
                font.family: "monospace"
                font.pixelSize: 11 * root.scale_
            }
        }
    }

    Text {
        width: parent.width
        visible: text.length > 0
        text: !root.request ? ""
            : !root.inView ? "No room to show it whole here. Allow it in the terminal."
            : !root.request.whole ? "Too long to show whole here. Allow it in the terminal."
            : root.settled && !root.readToEnd ? "Scroll to the end to allow it." : ""
        wrapMode: Text.Wrap
        color: Theme.textSecondary
        font.pixelSize: 11 * root.scale_
    }

    // Exactly what "Always" keeps, before it is clicked.
    Text {
        width: parent.width
        visible: always.visible
        text: visible ? "Always allows " + root.request.always + "." : ""
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        color: Theme.textSecondary
        font.pixelSize: 11 * root.scale_
    }

    Row {
        anchors.right: parent.right
        spacing: 8 * root.scale_

        component Choice: Rectangle {
            id: choice
            property string label: ""
            property bool primary: false
            property bool ready: false
            signal picked()

            width: Math.max(76 * root.scale_, choiceLabel.implicitWidth + 28 * root.scale_)
            height: 30 * root.scale_
            radius: 9 * root.scale_
            opacity: ready ? 1 : 0.45
            color: primary ? (choiceHover.hovered && ready ? Qt.lighter(Theme.ample, 1.12) : Theme.ample)
                           : (choiceHover.hovered && ready ? Theme.controlHover : Theme.track)
            Behavior on color { ColorAnimation { duration: 120 } }
            Behavior on opacity { NumberAnimation { duration: 120 } }

            Accessible.role: Accessible.Button
            Accessible.name: label + (root.request ? " " + root.request.tool : "")
            Accessible.onPressAction: if (choice.ready) choice.picked()

            Text {
                id: choiceLabel
                anchors.centerIn: parent
                text: choice.label
                color: choice.primary ? "#000000" : Theme.text
                font.pixelSize: 12 * root.scale_
                font.weight: Font.DemiBold
            }
            HoverHandler {
                id: choiceHover
                cursorShape: choice.ready ? Qt.PointingHandCursor : Qt.ForbiddenCursor
            }
            TapHandler {
                enabled: choice.ready
                onTapped: choice.picked()
            }
        }

        Choice {
            label: "Deny"
            ready: root.canDeny
            onPicked: Engine.answerPermission(root.requestId, false)
        }
        Choice {
            id: always
            label: "Always allow"
            visible: root.request !== null && root.request.whole && !!root.request.always
            ready: root.canAllow
            onPicked: Engine.answerPermission(root.requestId, true, true)
        }
        Choice {
            label: "Allow"
            primary: true
            ready: root.canAllow
            onPicked: Engine.answerPermission(root.requestId, true)
        }
    }
}
