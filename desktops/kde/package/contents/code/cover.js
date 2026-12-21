.pragma library

// Whether windows hide a whole monitor. Plain arithmetic, so that it can be tested without Plasma:
// see tests/kde/tst_cover.qml.

// What is left of rectangle `a` when `b` lies over it: up to four pieces.
function without(a, b) {
    const left = Math.max(a.x, b.x);
    const right = Math.min(a.x + a.width, b.x + b.width);
    const top = Math.max(a.y, b.y);
    const bottom = Math.min(a.y + a.height, b.y + b.height);
    if (left >= right || top >= bottom) {
        return [a];
    }
    const pieces = [];
    const add = (x, y, width, height) => {
        if (width > 0 && height > 0) {
            pieces.push({x, y, width, height});
        }
    };
    add(a.x, a.y, a.width, top - a.y);
    add(a.x, bottom, a.width, a.y + a.height - bottom);
    add(a.x, top, left - a.x, bottom - top);
    add(right, top, a.x + a.width - right, bottom - top);
    return pieces;
}

// The gaps that count as covered: the panel's strip and the thin lines that tiling leaves. A
// wallpaper that moves only there is not worth a decoder.
function isSliver(piece, monitor) {
    const thin = Math.min(piece.width, piece.height);
    return thin <= Math.max(16, Math.min(monitor.width, monitor.height) * 0.07);
}

// `windows` are the windows on this monitor and desktop that are not minimised, each with its
// rectangle and whether it is maximised or fullscreen.
function isCovered(monitor, windows) {
    if (windows.some(window => window.full)) {
        return true;
    }
    let open = [{x: monitor.x, y: monitor.y, width: monitor.width, height: monitor.height}];
    for (const window of windows) {
        // (the script engine of Qt has no flatMap)
        open = open.reduce((list, piece) => list.concat(without(piece, window)), []);
        // many small windows make many pieces; then it is certainly not covered yet
        if (open.length > 200) {
            return false;
        }
    }
    return open.every(piece => isSliver(piece, monitor));
}
