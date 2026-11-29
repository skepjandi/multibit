cmake_minimum_required(VERSION 3.21)
project(multibit-ui VERSION 0.0.2 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

# Only LGPL Qt modules: no Qt Charts / Graphs / other GPL-only components.
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick QuickControls2 Network Widgets)
find_package(Qt6 OPTIONAL_COMPONENTS Test QuickTest)
qt_standard_project_setup(REQUIRES 6.5)

qt_policy(SET QTP0004 NEW)
set_source_files_properties(qml/style/Theme.qml qml/Api.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)

# The client is a library so the unit tests link the same code as the app.
qt_add_library(multibit-client STATIC src/DaemonClient.cpp src/DaemonClient.h)
target_include_directories(multibit-client PUBLIC src)
target_link_libraries(multibit-client PUBLIC Qt6::Quick Qt6::Network)

qt_add_executable(multibit-ui src/main.cpp src/Desktop.h src/Lifecycle.h src/Tray.h)

# The custom Quick Controls style, design tokens and bundled fonts (IBM Plex, SIL OFL 1.1).
qt_add_qml_module(multibit-style
    URI OWStyle
    VERSION 1.0
    STATIC
    QML_FILES
        qml/style/Theme.qml
        qml/style/Button.qml
        qml/style/CheckBox.qml
        qml/style/ComboBox.qml
        qml/style/Dialog.qml
        qml/style/DialogButtonBox.qml
        qml/style/Frame.qml
        qml/style/ItemDelegate.qml
        qml/style/Label.qml
        qml/style/Menu.qml
        qml/style/MenuItem.qml
        qml/style/Pane.qml
        qml/style/ProgressBar.qml
        qml/style/ScrollBar.qml
        qml/style/ScrollView.qml
        qml/style/SpinBox.qml
        qml/style/Switch.qml
        qml/style/TextArea.qml
        qml/style/TextField.qml
        qml/style/ToolButton.qml
        qml/style/ToolTip.qml
    RESOURCES
        qml/style/fonts/IBMPlexMono-Regular.ttf
        qml/style/fonts/IBMPlexMono-Medium.ttf
        qml/style/fonts/IBMPlexMono-SemiBold.ttf
        qml/style/fonts/IBMPlexSans-Regular.ttf
        qml/style/fonts/IBMPlexSans-Medium.ttf
        qml/style/fonts/IBMPlexSans-SemiBold.ttf
        qml/style/fonts/OFL-IBM-Plex.txt
)
target_link_libraries(multibit-style PRIVATE Qt6::Quick Qt6::QuickControls2)

qt_add_qml_module(multibit-ui
    URI MultiBit
    VERSION 1.0
    QML_FILES
        qml/Main.qml
        qml/Onboarding.qml
        qml/onboarding/OnboardingLogic.js
        qml/Dashboard.qml
        qml/Processes.qml
        qml/Ports.qml
        qml/Windows.qml
        qml/Downloads.qml
        qml/Clipboard.qml
        qml/Keyboard.qml
        qml/Wallpapers.qml
        qml/Cleaner.qml
        qml/Settings.qml
        qml/UpdateCard.qml
        qml/update/UpdateLogic.js
        qml/MenuBarPage.qml
        qml/Awake.qml
        qml/awake/AwakeConditionRow.qml
        qml/awake/AwakeDurations.qml
        qml/awake/AwakeLogic.js
        qml/awake/AwakeOptionalSpin.qml
        qml/awake/AwakePicker.qml
        qml/awake/AwakeSession.qml
        qml/awake/AwakeSettings.qml
        qml/awake/AwakeTriggerDialog.qml
        qml/awake/AwakeTriggers.qml
        qml/menubar/MbAppearance.qml
        qml/menubar/MbBehavior.qml
        qml/menubar/MbColorField.qml
        qml/menubar/MbCombo.qml
        qml/menubar/MbHotkeys.qml
        qml/menubar/MbLane.qml
        qml/menubar/MbLayoutEditor.qml
        qml/menubar/MbNotice.qml
        qml/menubar/MbOverview.qml
        qml/menubar/MbPreview.qml
        qml/menubar/MbRow.qml
        qml/menubar/MbSlider.qml
        qml/menubar/MbSpacing.qml
        qml/menubar/MbSpin.qml
        qml/menubar/MbSwitch.qml
        qml/menubar/MbTile.qml
        qml/menubar/MenuBarLogic.js
        qml/MousePage.qml
        qml/mouse/MouseLogic.js
        qml/mouse/MsAppCard.qml
        qml/mouse/MsApps.qml
        qml/mouse/MsAppScroll.qml
        qml/mouse/MsButtons.qml
        qml/mouse/MsCapture.qml
        qml/mouse/MsLabels.qml
        qml/mouse/MsPointer.qml
        qml/mouse/MsRemapEditor.qml
        qml/mouse/MsRemapList.qml
        qml/mouse/MsScroll.qml
        qml/Equalizer.qml
        qml/equalizer/EqAddMenu.qml
        qml/equalizer/EqAnalysis.qml
        qml/equalizer/EqBandSlider.qml
        qml/equalizer/EqDevices.qml
        qml/equalizer/EqDiagnostics.qml
        qml/equalizer/EqDocument.qml
        qml/equalizer/EqEditor.qml
        qml/equalizer/EqFilterFields.qml
        qml/equalizer/EqGraphicFields.qml
        qml/equalizer/EqItemList.qml
        qml/equalizer/EqItemRow.qml
        qml/equalizer/EqLabels.qml
        qml/equalizer/EqNumField.qml
        qml/equalizer/EqRawEditor.qml
        qml/equalizer/EqResponseChart.qml
        qml/equalizer/EqStatus.qml
        qml/equalizer/EqTextField.qml
        qml/equalizer/EqVstFields.qml
        qml/equalizer/EqualizerLogic.js
        qml/Api.qml
        qml/DaemonPoll.qml
        qml/Card.qml
        qml/ErrorNote.qml
        qml/Readout.qml
        qml/PageHeader.qml
        qml/Badge.qml
        qml/LineChart.qml
        qml/DirectionPad.qml
        qml/TrayIcon.qml
        qml/Format.js
    RESOURCES
        qml/icons/tray.png
        qml/icons/tray@2x.png
        qml/icons/multibit-256.png
        qml/icons/multibit-512.png
)

if(WIN32)
    # Embeds the application icon in the .exe (Explorer, taskbar, Alt-Tab).
    target_sources(multibit-ui PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../packaging/windows/multibit.rc)
    set_target_properties(multibit-ui PROPERTIES WIN32_EXECUTABLE TRUE)
endif()

target_link_libraries(multibit-ui PRIVATE multibit-client multibit-styleplugin Qt6::Quick Qt6::QuickControls2 Qt6::Widgets)

if(Qt6Test_FOUND AND Qt6QuickTest_FOUND)
    enable_testing()
    qt_add_executable(tst_client tests/tst_client.cpp)
    target_link_libraries(tst_client PRIVATE multibit-client Qt6::Test)
    add_test(NAME tst_client COMMAND tst_client)

    qt_add_executable(tst_format tests/tst_format.cpp)
    target_compile_definitions(tst_format PRIVATE QUICK_TEST_SOURCE_DIR="${CMAKE_CURRENT_SOURCE_DIR}/tests")
    target_link_libraries(tst_format PRIVATE Qt6::QuickTest Qt6::Quick)
    add_test(NAME tst_format COMMAND tst_format)
endif()
