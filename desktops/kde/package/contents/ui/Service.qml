// DeskReel's service, as the wallpaper sees it: it is told which monitor wants which file, and it
// answers where the pictures are. Pictures themselves never come this way.
import QtQuick
import org.kde.plasma.workspace.dbus as DBus

Item {
    id: root

    // { monitor, width, height, file, fit }
    required property var wish
    property bool hidden: false

    // The service is there. When it goes, for whatever reason, this turns false at once.
    readonly property bool present: watcher.registered

    // Pictures of the film are in this stream.
    signal film(int node, int width, int height)
    // The file is a still picture: no service is needed to show that.
    signal picture()
    signal nothing()
    signal behind(string file)

    readonly property string name: "io.github.Techlm77.DeskReel"

    visible: false

    function call(member, signature, values, done) {
        DBus.SessionBus.asyncCall({
            service: root.name,
            path: "/io/github/Techlm77/DeskReel",
            iface: root.name + "1",
            member: member,
            arguments: values,
            signature: signature,
        }, done ?? (() => {}), error => console.info("DeskReel:", member, error?.message ?? ""));
    }

    // Asking also starts the service if it is not running: the session bus does that.
    function ask() {
        const wish = root.wish;
        // without a file too: then the answer is only what was here before
        if (!wish.monitor || wish.width < 1) {
            return;
        }
        call("Attach", "(siiss)", [wish.monitor, wish.width, wish.height, wish.file, wish.fit],
             reply => root.behind(String(reply.value ?? "")));
        tell();
    }

    function tell() {
        if (root.present && root.wish.monitor) {
            call("SetHidden", "(sb)", [root.wish.monitor, root.hidden]);
        }
    }

    onWishChanged: soon.restart()
    onHiddenChanged: tell()
    onPresentChanged: soon.restart()
    Component.onCompleted: soon.restart()
    Component.onDestruction: {
        if (root.present) {
            call("Detach", "(s)", [root.wish.monitor]);
        }
    }

    // several things change together at the start; and a service that has just gone is given a
    // moment before it is woken again
    Timer {
        id: soon
        interval: root.present ? 50 : 1000
        onTriggered: root.ask()
    }

    DBus.DBusServiceWatcher {
        id: watcher
        busType: DBus.BusType.Session
        watchedService: root.name
    }

    DBus.SignalWatcher {
        busType: DBus.BusType.Session
        service: root.name
        path: "/io/github/Techlm77/DeskReel"
        iface: root.name + "1"

        function dbusChanged() {
            // for the window, not for us; without this Plasma would complain each time
        }

        function dbusShow(monitor, what, node, width, height) {
            // the bus's own kinds of text and number are never `===` to a script's
            if (String(monitor) !== root.wish.monitor) {
                return;
            }
            if (String(what) === "film") {
                root.film(Number(node), Number(width), Number(height));
            } else if (String(what) === "picture") {
                root.picture();
            } else {
                root.nothing();
            }
        }
    }
}
