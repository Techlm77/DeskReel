// DeskReel as a Plasma wallpaper. It decides nothing and decodes nothing: it shows the pictures
// that the service's player makes, and the wallpaper that was here before whenever there are none.
import QtQuick
import QtQuick.Window
import org.kde.plasma.plasmoid

WallpaperItem {
    id: root

    readonly property string file: root.configuration.File ?? ""
    readonly property string fit: root.configuration.Fit ?? "fill"

    // The file is a still picture.
    property bool still: false
    // The film on show, and one that is about to take its place.
    property Film now: null
    property Film next: null

    Rectangle {
        anchors.fill: parent
        color: "black"
    }

    // What was here before. It is loaded only while it is needed.
    Image {
        anchors.fill: parent
        visible: !root.now && !root.still
        source: visible && root.configuration.Behind ? "file://" + encodeURI(root.configuration.Behind) : ""
        fillMode: Image.PreserveAspectCrop
        sourceSize: Qt.size(width * Screen.devicePixelRatio, height * Screen.devicePixelRatio)
        asynchronous: true
    }

    Image {
        anchors.fill: parent
        visible: root.still
        source: root.still ? "file://" + encodeURI(root.file).replace(/#/g, "%23").replace(/\?/g, "%3F") : ""
        fillMode: root.fit === "fit" ? Image.PreserveAspectFit
            : root.fit === "stretch" ? Image.Stretch : Image.PreserveAspectCrop
        sourceSize: Qt.size(width * Screen.devicePixelRatio, height * Screen.devicePixelRatio)
        autoTransform: true
        asynchronous: true
    }

    Item {
        id: films
        anchors.fill: parent
    }

    Component {
        id: filmComponent
        Film {
            fit: root.fit
        }
    }

    function clear() {
        for (const film of [root.now, root.next]) {
            film?.destroy();
        }
        root.now = null;
        root.next = null;
    }

    // The new film takes over with its first picture, so there is never a black one in between.
    Connections {
        target: root.next
        function onReadyChanged() {
            root.now?.destroy();
            root.now = root.next;
            root.next = null;
            root.still = false;
        }
    }

    Windows {
        id: windows
        monitor: Qt.rect(Screen.virtualX, Screen.virtualY, Screen.width, Screen.height)
    }

    Service {
        id: service
        wish: ({
            monitor: Screen.name,
            width: Math.round(Screen.width * Screen.devicePixelRatio),
            height: Math.round(Screen.height * Screen.devicePixelRatio),
            file: root.file,
            fit: root.fit,
        })
        hidden: windows.covered

        onFilm: (node, width, height) => {
            if (root.next?.node === node || root.now?.node === node) {
                return;
            }
            root.next?.destroy();
            root.next = filmComponent.createObject(films, {node: node, film: Qt.size(width, height)});
        }
        onPicture: {
            root.still = true;
            root.clear();
        }
        onNothing: {
            root.still = false;
            root.clear();
        }
        onBehind: file => {
            if (file && root.configuration.Behind !== file) {
                root.configuration.Behind = file;
                root.configuration.writeConfig();
            }
        }
        // the player ends with the service: show what was here before, at once
        onPresentChanged: if (!present) {
            root.clear();
        }
    }
}
