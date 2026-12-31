import QtQuick
import OmegaNotch

// The logo of a ring. Two tools can share one (Claude Code with Claude, Grok
// Bot with Grok), and then `style` says how both show: "pair" side by side,
// "badge" the second on the first's corner, "single" the first alone. `inline`
// is for a title, where there is room for both at full size.
Item {
    id: root

    property string provider: ""
    property string style: provider === "claude_code" ? Engine.claudeLogo : Engine.grokLogo
    property bool inline: false
    property real size: 17
    property color color: Theme.text
    property color surface: Theme.card

    // An account of its own (`claude_code-work`) is one tool's: no partner.
    readonly property string partner: provider === "claude_code" ? "claude_desktop"
                                      : provider === "grok_bot" ? "grok" : ""
    readonly property string layout: partner.length === 0 ? "single"
                                     : !inline ? style
                                     : style === "badge" ? "single" : "row"

    implicitWidth: layout === "row" ? size * 2.3 : size
    implicitHeight: size

    ProviderGlyph {
        width: root.size * (root.layout === "pair" ? 0.74 : root.layout === "badge" ? 0.88 : 1)
        height: width
        x: root.layout === "row" ? 0
           : (root.width - width) / 2
             - root.size * (root.layout === "pair" ? 0.41 : root.layout === "badge" ? 0.12 : 0)
        y: (root.height - height) / 2 - (root.layout === "badge" ? root.size * 0.12 : 0)
        provider: root.provider
        color: root.color
        surface: root.surface
    }
    // Keeps the badge clear of the mark under it.
    Rectangle {
        visible: root.layout === "badge"
        width: root.size * 0.68
        height: width
        radius: width / 2
        x: (root.width - width) / 2 + root.size * 0.4
        y: (root.height - height) / 2 + root.size * 0.4
        color: root.surface
    }
    ProviderGlyph {
        visible: root.layout !== "single"
        width: root.size * (root.layout === "pair" ? 0.74 : root.layout === "badge" ? 0.52 : 1)
        height: width
        x: root.layout === "row" ? root.size * 1.3
           : (root.width - width) / 2 + root.size * (root.layout === "pair" ? 0.41 : 0.4)
        y: (root.height - height) / 2 + (root.layout === "badge" ? root.size * 0.4 : 0)
        provider: root.partner
        color: root.color
        surface: root.surface
    }
}
