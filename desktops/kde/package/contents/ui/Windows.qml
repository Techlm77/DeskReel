// Watches the windows on one monitor and says when they cover the wallpaper. Plasma offers this
// list to its own parts, so nobody has to be asked for a permission.
import QtQuick
import org.kde.taskmanager as TaskManager

import "../code/cover.js" as Cover

Item {
    id: root

    required property rect monitor
    readonly property bool covered: state.covered

    visible: false

    QtObject {
        id: state
        property bool covered: false
    }

    TaskManager.VirtualDesktopInfo {
        id: desktops
    }
    TaskManager.ActivityInfo {
        id: activities
    }
    TaskManager.TasksModel {
        id: tasks
        screenGeometry: root.monitor
        virtualDesktop: desktops.currentDesktop
        activity: activities.currentActivity
        filterByScreen: true
        filterByVirtualDesktop: true
        filterByActivity: true
        filterMinimized: true
        groupMode: TaskManager.TasksModel.GroupDisabled
        onDataChanged: later.restart()
        onRowsInserted: later.restart()
        onRowsRemoved: later.restart()
        onModelReset: later.restart()
        onLayoutChanged: later.restart()
    }
    onMonitorChanged: later.restart()
    Component.onCompleted: later.restart()

    // moving a window tells of each step; one look after it has settled is enough
    Timer {
        id: later
        interval: 150
        onTriggered: root.look()
    }

    function look() {
        const windows = [];
        const roles = TaskManager.AbstractTasksModel;
        for (let row = 0; row < tasks.count; ++row) {
            const index = tasks.index(row, 0);
            if (!tasks.data(index, roles.IsWindow) || tasks.data(index, roles.IsMinimized)) {
                continue;
            }
            const place = tasks.data(index, roles.Geometry);
            windows.push({
                x: place.x,
                y: place.y,
                width: place.width,
                height: place.height,
                full: tasks.data(index, roles.IsMaximized) || tasks.data(index, roles.IsFullScreen),
            });
        }
        state.covered = Cover.isCovered(root.monitor, windows);
    }
}
