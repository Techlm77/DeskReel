// One stream of pictures, laid out on the monitor. KDE's item keeps a picture's shape and centres
// it, so it is given a place of the film's own shape, and the monitor's edge cuts off the rest.
import QtQuick
import org.kde.pipewire as PipeWire

Item {
    id: root

    property int node: 0
    property size film: Qt.size(16, 9)
    property string fit: "fill"
    // The first picture is there. It stays true when the stream ends: the last picture remains.
    property bool ready: false

    anchors.fill: parent
    clip: true
    // not `visible`: an item that is not visible stops its own stream, and would never be ready
    opacity: ready ? 1 : 0

    readonly property real wide: width / film.width
    readonly property real high: height / film.height
    readonly property real zoom: fit === "fit" ? Math.min(wide, high) : Math.max(wide, high)

    PipeWire.PipeWireSourceItem {
        id: source
        nodeId: root.node
        anchors.centerIn: parent
        width: root.fit === "stretch" ? root.film.width : Math.ceil(root.film.width * root.zoom)
        height: root.fit === "stretch" ? root.film.height : Math.ceil(root.film.height * root.zoom)
        transform: Scale {
            origin.x: source.width / 2
            origin.y: source.height / 2
            xScale: root.fit === "stretch" ? root.wide : 1
            yScale: root.fit === "stretch" ? root.high : 1
        }
        onReadyChanged: if (ready) {
            root.ready = true;
        }
    }
}
