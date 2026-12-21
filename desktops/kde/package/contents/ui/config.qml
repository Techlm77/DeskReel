// DeskReel's page in Plasma's wallpaper settings.
import QtCore
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Kirigami.FormLayout {
    id: root

    property string cfg_File
    property string cfg_Fit
    property string cfg_Behind
    property alias formLayout: root

    twinFormLayouts: typeof parentLayout === "undefined" ? [] : parentLayout

    RowLayout {
        Kirigami.FormData.label: "Video or picture:"

        Controls.Label {
            Layout.maximumWidth: Kirigami.Units.gridUnit * 18
            elide: Text.ElideMiddle
            text: root.cfg_File ? root.cfg_File.split("/").pop() : "None chosen yet"
        }
        Controls.Button {
            icon.name: "document-open"
            text: "Choose…"
            onClicked: dialog.open()
        }
    }

    Controls.ComboBox {
        Kirigami.FormData.label: "Positioning:"
        textRole: "text"
        valueRole: "value"
        model: [
            { text: "Fill the screen", value: "fill" },
            { text: "Show all of it", value: "fit" },
            { text: "Stretch", value: "stretch" },
        ]
        Component.onCompleted: currentIndex = Math.max(0, indexOfValue(root.cfg_Fit))
        onActivated: root.cfg_Fit = currentValue
    }

    Dialogs.FileDialog {
        id: dialog
        title: "Choose a video or a picture"
        currentFolder: StandardPaths.writableLocation(StandardPaths.MoviesLocation)
        nameFilters: [
            "Videos and pictures (*.mp4 *.m4v *.mov *.mkv *.webm *.avi *.ts *.ogv *.gif *.jpg *.jpeg *.png *.webp *.bmp *.tiff)",
            "All files (*)",
        ]
        onAccepted: root.cfg_File = decodeURIComponent(selectedFile.toString().replace(/^file:\/\//, ""))
    }
}
