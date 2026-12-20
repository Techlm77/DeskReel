// The arithmetic of "covered", without Plasma. Run with Qt's qmltestrunner: tests/kde/run.sh
import QtQuick
import QtTest

import "../../desktops/kde/package/contents/code/cover.js" as Cover

TestCase {
    name: "Cover"

    // the second of two monitors, so that nothing depends on starting at zero
    readonly property var monitor: ({x: 1920, y: 0, width: 1920, height: 1080})

    function at(x, y, width, height, full = false) {
        return {x: 1920 + x, y, width, height, full};
    }

    function test_an_empty_desktop_is_seen() {
        verify(!Cover.isCovered(monitor, []));
    }

    function test_a_maximised_window_covers() {
        // the panel's strip stays free, and the window says itself that it is maximised
        verify(Cover.isCovered(monitor, [at(0, 0, 1920, 1030, true)]));
    }

    function test_an_ordinary_window_does_not() {
        verify(!Cover.isCovered(monitor, [at(200, 100, 1200, 800)]));
        verify(!Cover.isCovered(monitor, [at(0, 0, 960, 1080)]));
    }

    function test_tiled_windows_cover_together() {
        verify(Cover.isCovered(monitor, [at(0, 0, 960, 1080), at(960, 0, 960, 1080)]));
        // with gaps of eight pixels and a panel of 44
        verify(Cover.isCovered(monitor, [at(8, 8, 948, 1020), at(964, 8, 948, 506), at(964, 522, 948, 506)]));
    }

    function test_a_hole_is_seen() {
        verify(!Cover.isCovered(monitor, [at(0, 0, 1920, 400), at(0, 400, 800, 680), at(1200, 400, 720, 680)]));
    }

    function test_windows_on_the_other_monitor_do_not_count() {
        verify(!Cover.isCovered(monitor, [at(-1920, 0, 1920, 1080)]));
    }

    function test_overlapping_windows_are_not_counted_twice() {
        verify(!Cover.isCovered(monitor, [at(0, 0, 1000, 1080), at(0, 0, 1000, 1080)]));
        verify(Cover.isCovered(monitor, [at(0, 0, 1200, 1080), at(700, 0, 1220, 1080)]));
    }
}
