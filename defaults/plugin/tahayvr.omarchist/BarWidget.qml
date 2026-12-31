// Omarchist's bar widget: a row of buttons that open Omarchist on a page,
// the user's flows to run (or stop, while one runs), and the installed
// version. Installed and kept up to date by Omarchist
// itself (Settings > Bar), which writes the path of its binary into the
// `command` file next to this one.
//
// Every icon is a font glyph (Material Design Nerd Font, and the `omarchy`
// font's logo) so it takes the bar's theme colors like Omarchy's own panels;
// the bar icon itself is Omarchist's logo, drawn as its pixels in the same
// colors (a glyph of the user's choosing replaces it through the "icon"
// setting).
import QtQuick
import QtQuick.Controls
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Ui

Panel {
    id: root
    moduleName: "tahayvr.omarchist"
    ipcTarget: "tahayvr.omarchist"

    // A glyph to show instead of the logo; empty keeps the logo.
    readonly property string icon: root.setting("icon", "")
    readonly property string pluginDir: Quickshell.env("HOME") + "/.config/omarchy/plugins/tahayvr.omarchist"
    readonly property string configDir: Quickshell.env("HOME") + "/.config/omarchist"
    readonly property string flowsDir: root.configDir + "/flows"
    // Every `omarchist flow run` keeps a file here for as long as it runs.
    readonly property string runsDir: Quickshell.env("XDG_RUNTIME_DIR") + "/omarchist/runs"
    // The binary Omarchist was started from; `omarchist` until the file loads.
    property string command: "omarchist"

    readonly property color fg: root.bar ? root.bar.foreground : Color.foreground
    readonly property color dim: Qt.darker(root.fg, 1.4)
    readonly property string face: root.bar && root.bar.fontFamily ? root.bar.fontFamily : Style.font.family

    // "2.0.0" from `omarchist --version`.
    property string version: ""
    // [{ id, name, icon, glyph, steps, running, pinned }] from `omarchist flow list --json`
    property var flows: []
    readonly property var runningFlows: root.flows.filter(function (flow) { return flow.running === true })
    readonly property string barTooltip: root.runningFlows.length === 0 ? "Omarchist"
        : root.runningFlows.length === 1 ? "Omarchist · " + root.titleCase(root.runningFlows[0].name) + " is running"
        : "Omarchist · " + root.runningFlows.length + " flows are running"
    readonly property int viewColumns: 4
    readonly property var views: [
        { label: "Dashboard", view: "dashboard", glyph: "\u{f056e}", font: "" },
        { label: "Themes", view: "themes", glyph: "\u{f03d8}", font: "" },
        { label: "Configuration", view: "config", glyph: "\u{f0493}", font: "" },
        { label: "Keybinds", view: "keybinds", glyph: "\u{f030c}", font: "" },
        { label: "Flows", view: "flows", glyph: "\u{f04aa}", font: "" },
        { label: "Software", view: "software", glyph: "\u{f03d7}", font: "" },
        { label: "Omarchy", view: "omarchy", glyph: "\ue900", font: "omarchy" },
        { label: "Settings", view: "settings", glyph: "\u{f1542}", font: "" }
    ]

    // One keyboard cursor over both sections; the mouse moves it too, so
    // only one item is ever highlighted.
    property bool cursorActive: false
    property bool keyboardCursor: false
    property string section: "views"
    property int viewIndex: 0
    property int flowIndex: 0

    // Flow names are drawn as titles, as Omarchist draws them: every word
    // capitalised but the connectors, the first and last always.
    readonly property var connectors: ["a", "an", "the", "and", "or", "but", "nor", "of", "on", "in", "at", "to", "by", "for", "from", "with", "as", "up", "off", "into", "onto", "per", "via", "vs"]
    function titleCase(name) {
        var words = String(name).split(" ")
        for (var i = 0; i < words.length; i++) {
            var word = words[i]
            if (i !== 0 && i !== words.length - 1 && root.connectors.indexOf(word.toLowerCase()) !== -1) {
                words[i] = word.toLowerCase()
            } else if (!/[A-Z]/.test(word.slice(1))) {
                words[i] = word.charAt(0).toUpperCase() + word.slice(1)
            }
        }
        return words.join(" ")
    }

    function refresh() {
        if (!listProc.running) listProc.running = true
    }
    function refreshVersion() {
        if (!versionProc.running) versionProc.running = true
    }
    // `--trigger` names the bar in the flow's run history.
    function runFlow(id) { close(); Util.execArgv([root.command, "flow", "run", id, "--trigger", "Bar"]) }
    // The panel stays open, so the row is seen going back to idle.
    function stopFlow(id) { Util.execArgv([root.command, "flow", "stop", id]) }
    function activateFlow(flow) {
        if (flow.running === true) root.stopFlow(flow.id)
        else root.runFlow(flow.id)
    }
    function openView(view) {
        close()
        Util.execArgv(view === "" ? [root.command] : [root.command, "--view", view])
    }

    function moveCursor(dx, dy) {
        root.keyboardCursor = true
        if (!root.cursorActive) { root.cursorActive = true; return }
        if (root.section === "views") {
            if (dx !== 0) root.viewIndex = Math.max(0, Math.min(root.views.length - 1, root.viewIndex + dx))
            if (dy !== 0) {
                var nextView = root.viewIndex + dy * root.viewColumns
                if (nextView >= 0 && nextView < root.views.length) {
                    root.viewIndex = nextView
                } else if (dy > 0 && root.flows.length > 0) {
                    root.section = "flows"
                    root.flowIndex = 0
                }
            }
        } else {
            var next = root.flowIndex + dy
            if (next < 0) root.section = "views"
            else root.flowIndex = Math.min(root.flows.length - 1, next)
        }
        scrollToCursor()
    }

    function activateCursor() {
        if (!root.cursorActive) return
        if (root.section === "views") root.openView(root.views[root.viewIndex].view)
        else if (root.flows[root.flowIndex]) root.activateFlow(root.flows[root.flowIndex])
    }

    function hoverView(index) {
        root.keyboardCursor = false
        root.cursorActive = true
        root.section = "views"
        root.viewIndex = index
    }

    function hoverFlow(index) {
        root.keyboardCursor = false
        root.cursorActive = true
        root.section = "flows"
        root.flowIndex = index
    }

    function scrollToCursor() {
        if (root.section !== "flows") { flick.contentY = 0; return }
        var row = flowRepeater.itemAt(root.flowIndex)
        if (!row) return
        var y = row.mapToItem(column, 0, 0).y
        if (y < flick.contentY) flick.contentY = y
        else if (y + row.height > flick.contentY + flick.height)
            flick.contentY = y + row.height - flick.height
    }

    onOpenedChanged: {
        if (!opened) return
        refresh()
        root.cursorActive = false
        root.keyboardCursor = false
        root.section = "views"
        root.viewIndex = 0
        root.flowIndex = 0
        flick.contentY = 0
    }

    implicitWidth: button.implicitWidth
    implicitHeight: button.implicitHeight

    // Watched, so a moved binary (an update) is picked up without a restart.
    FileView {
        path: root.pluginDir + "/command"
        watchChanges: true
        printErrors: false
        onLoaded: {
            var line = text().trim()
            var changed = line !== "" && line !== root.command
            if (changed) root.command = line
            if (changed || root.version === "") root.refreshVersion()
            root.refresh()
        }
        onFileChanged: reload()
    }

    // Fallback when running before a `command` file has been written.
    Timer {
        running: true
        interval: 100
        onTriggered: {
            if (root.version === "") root.refreshVersion()
            if (root.flows.length === 0) root.refresh()
        }
    }

    Process {
        id: listProc
        command: [root.command, "flow", "list", "--json"]
        stdout: StdioCollector {
            waitForEnd: true
            onStreamFinished: {
                try {
                    var parsed = JSON.parse(text)
                    var list = Array.isArray(parsed) ? parsed.slice() : []
                    // Pinned flows sit at the top, keeping alphabetical order within each group.
                    list.sort(function (a, b) {
                        return (a.pinned === true ? 0 : 1) - (b.pinned === true ? 0 : 1)
                    })
                    root.flows = list
                } catch (e) {
                    root.flows = []
                }
                if (root.flowIndex >= root.flows.length) root.flowIndex = Math.max(0, root.flows.length - 1)
                if (root.flows.length === 0 && root.section === "flows") root.section = "views"
            }
        }
    }

    Process {
        id: versionProc
        command: [root.command, "--version"]
        stdout: StdioCollector {
            waitForEnd: true
            onStreamFinished: {
                var words = text.trim().split(/\s+/)
                root.version = words.length > 1 ? "Omarchist " + words[words.length - 1] : ""
            }
        }
    }

    // Flows saved or removed (or pinned in settings.json) show up without reopening.
    Process {
        running: true
        command: ["bash", "-c",
                  "mkdir -p \"$0\" \"$1\"; exec inotifywait -m -q -e close_write,create,delete,move --format %f \"$0\" \"$1\"",
                  root.flowsDir, root.configDir]
        stdout: SplitParser {
            onRead: function (name) {
                if (name === "settings.json" || name.endsWith(".toml")) debounce.restart()
            }
        }
    }
    // A flow that starts or ends, whatever started it, shows up at once.
    Process {
        running: true
        command: ["bash", "-c",
                  "mkdir -p \"$0\"; exec inotifywait -m -q -e create,delete,move --format %f \"$0\"",
                  root.runsDir]
        stdout: SplitParser {
            onRead: function (name) {
                if (!name.endsWith(".tmp")) debounce.restart()
            }
        }
    }
    Timer { id: debounce; interval: 250; onTriggered: root.refresh() }

    // The app icon, one tone: its rectangles on the 256 px canvas of
    // `assets/logo/omarchist.png`, scaled to the button's optical canvas
    // and filled with the color a glyph would take.
    Component {
        id: logo
        // No anchors: the shell's BarIconContent sizes a Canvas it loads
        // (Omarchy 4.6.1 measures its bounds from its own width and height,
        // and the Loader around it has no size to fill).
        Canvas {
            id: mark
            readonly property color tint: button.active && button.useActiveColor ? button.activeColor : button.foreground
            onTintChanged: requestPaint()
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onPaint: {
                var ctx = getContext("2d")
                ctx.reset()
                ctx.fillStyle = mark.tint
                var unit = Math.min(width, height) / 256
                var ox = (width - 256 * unit) / 2
                var oy = (height - 256 * unit) / 2
                var rects = [
                    [7, 27, 23, 202], [95, 27, 23, 202], [21, 14, 84, 23], [21, 219, 84, 23],
                    [138, 27, 23, 202], [226, 27, 23, 202], [151, 14, 84, 23], [151, 219, 84, 23],
                    [185, 14, 16, 228]
                ]
                for (var i = 0; i < rects.length; i++) {
                    var r = rects[i]
                    ctx.fillRect(ox + r[0] * unit, oy + r[1] * unit, r[2] * unit, r[3] * unit)
                }
            }
        }
    }

    BarIconButton {
        id: button
        anchors.fill: parent
        bar: root.bar
        text: root.icon
        iconComponent: root.icon === "" ? logo : null
        // Tinted while a flow runs, like Omarchy's own indicators.
        active: root.runningFlows.length > 0
        tooltipText: root.opened ? "" : root.barTooltip
        onPressed: function (mouseButton) {
            if (mouseButton === Qt.RightButton) root.openView("")
            else root.toggle()
        }
    }

    KeyboardPanel {
        id: panel
        anchorItem: button
        owner: root
        bar: root.bar
        open: root.opened
        focusTarget: keyCatcher
        contentWidth: panel.fittedContentWidth(Style.space(340))
        contentHeight: panel.fittedContentHeight(column.implicitHeight, Style.space(520))

        PanelKeyCatcher {
            id: keyCatcher
            anchors.fill: parent
            onMoveRequested: function (dx, dy) { root.moveCursor(dx, dy) }
            onActivateRequested: root.activateCursor()
            onCloseRequested: root.close()
            onTabRequested: function (direction) { root.switchPanel(direction) }

            Flickable {
                id: flick
                anchors.fill: parent
                contentWidth: width
                contentHeight: column.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                interactive: contentHeight > height
                ScrollBar.vertical: ScrollBar { policy: ScrollBar.AsNeeded }

                Column {
                    id: column
                    width: flick.width
                    spacing: Style.space(14)

                    // ---------- Open a page ----------
                    Grid {
                        id: viewGrid
                        width: parent.width
                        columns: root.viewColumns
                        spacing: Style.space(6)
                        readonly property real cellWidth: (width - spacing * (columns - 1)) / columns

                        Repeater {
                            model: root.views

                            CursorSurface {
                                id: cell
                                required property var modelData
                                required property int index
                                readonly property bool hasFocus: root.cursorActive && root.section === "views"
                                                                 && root.viewIndex === index

                                width: viewGrid.cellWidth
                                height: Style.space(40)
                                bordered: true
                                hasCursor: hasFocus
                                foreground: root.fg

                                Text {
                                    anchors.centerIn: parent
                                    textFormat: Text.PlainText
                                    text: cell.modelData.glyph
                                    color: root.fg
                                    font.family: cell.modelData.font !== "" ? cell.modelData.font : root.face
                                    font.pixelSize: Math.round(Style.font.title * 1.35)
                                }

                                MouseArea {
                                    id: cellMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onContainsMouseChanged: if (containsMouse) root.hoverView(cell.index)
                                    onClicked: root.openView(cell.modelData.view)
                                }

                                PanelToolTip {
                                    visible: cellMouse.containsMouse || (cell.hasFocus && root.keyboardCursor)
                                    text: cell.modelData.label
                                    fontFamily: root.face
                                }
                            }
                        }
                    }

                    PanelSeparator { foreground: root.fg }

                    // ---------- Flows ----------
                    Column {
                        width: parent.width
                        spacing: Style.space(6)

                        PanelSectionHeader {
                            text: "FLOWS"
                            foreground: root.fg
                            fontFamily: root.face
                        }

                        Text {
                            visible: root.flows.length === 0
                            width: parent.width
                            textFormat: Text.PlainText
                            text: "Create one on the Flows page."
                            color: root.dim
                            font.family: root.face
                            font.pixelSize: Style.font.bodySmall
                        }

                        Column {
                            width: parent.width
                            spacing: Style.space(2)

                            Repeater {
                                id: flowRepeater
                                model: root.flows

                                CursorSurface {
                                    id: row
                                    required property var modelData
                                    required property int index
                                    readonly property bool hasFocus: root.cursorActive && root.section === "flows"
                                                                     && root.flowIndex === index
                                    readonly property bool running: modelData.running === true

                                    width: parent.width
                                    height: Style.space(40)
                                    hasCursor: hasFocus
                                    // A running flow stands out as the selected row does.
                                    current: running
                                    foreground: root.fg

                                    Text {
                                        id: flowGlyph
                                        anchors.left: parent.left
                                        anchors.leftMargin: Style.space(10)
                                        anchors.verticalCenter: parent.verticalCenter
                                        width: Style.font.title + Style.space(4)
                                        horizontalAlignment: Text.AlignHCenter
                                        textFormat: Text.PlainText
                                        text: row.modelData.glyph || "\u{f04aa}"
                                        color: root.fg
                                        font.family: root.face
                                        font.pixelSize: Style.font.title
                                    }

                                    Column {
                                        anchors.left: flowGlyph.right
                                        anchors.leftMargin: Style.space(10)
                                        anchors.right: runGlyph.left
                                        anchors.rightMargin: Style.space(8)
                                        anchors.verticalCenter: parent.verticalCenter
                                        spacing: Style.space(1)

                                        Item {
                                            width: parent.width
                                            height: flowName.implicitHeight

                                            Text {
                                                id: flowName
                                                anchors.left: parent.left
                                                anchors.verticalCenter: parent.verticalCenter
                                                width: Math.min(implicitWidth, parent.width - (pinMark.visible ? pinMark.implicitWidth + Style.space(5) : 0))
                                                textFormat: Text.PlainText
                                                text: root.titleCase(row.modelData.name)
                                                color: root.fg
                                                font.family: root.face
                                                font.pixelSize: Style.font.body
                                                elide: Text.ElideRight
                                            }

                                            Text {
                                                id: pinMark
                                                visible: row.modelData.pinned === true
                                                anchors.left: flowName.right
                                                anchors.leftMargin: Style.space(5)
                                                anchors.verticalCenter: parent.verticalCenter
                                                textFormat: Text.PlainText
                                                text: "\u{f0403}"
                                                color: root.dim
                                                font.family: root.face
                                                font.pixelSize: Style.font.caption
                                            }
                                        }

                                        Text {
                                            width: parent.width
                                            textFormat: Text.PlainText
                                            text: row.running ? "RUNNING"
                                                : (row.modelData.steps === 1 ? "1 step" : row.modelData.steps + " steps").toUpperCase()
                                            color: row.running ? root.fg : root.dim
                                            font.family: root.face
                                            font.pixelSize: Style.font.caption
                                            font.bold: true
                                            font.letterSpacing: 1.2
                                        }
                                    }

                                    Text {
                                        id: runGlyph
                                        anchors.right: parent.right
                                        anchors.rightMargin: Style.space(12)
                                        anchors.verticalCenter: parent.verticalCenter
                                        textFormat: Text.PlainText
                                        // Play, or stop while the flow runs.
                                        text: row.running ? "\u{f04db}" : "\u{f040a}"
                                        color: root.fg
                                        opacity: row.hasFocus || row.running ? 1 : 0
                                        font.family: root.face
                                        font.pixelSize: Style.font.title
                                        Behavior on opacity { NumberAnimation { duration: 80 } }
                                    }

                                    MouseArea {
                                        id: rowMouse
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onContainsMouseChanged: if (containsMouse) root.hoverFlow(row.index)
                                        onClicked: root.activateFlow(row.modelData)
                                    }

                                    PanelToolTip {
                                        visible: rowMouse.containsMouse
                                        text: (row.running ? "Stop " : "Run ") + root.titleCase(row.modelData.name)
                                        fontFamily: root.face
                                    }
                                }
                            }
                        }
                    }

                    PanelSeparator {
                        visible: root.version !== ""
                        foreground: root.fg
                    }

                    Text {
                        visible: root.version !== ""
                        width: parent.width
                        textFormat: Text.PlainText
                        text: root.version.toUpperCase()
                        color: root.dim
                        font.family: root.face
                        font.pixelSize: Style.font.caption
                        font.bold: true
                        font.letterSpacing: 1.2
                    }
                }
            }
        }
    }
}
