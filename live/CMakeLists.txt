cmake_minimum_required(VERSION 3.21)
project(openwindow-live VERSION 0.1.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)

# Only LGPL Qt modules.
find_package(Qt6 6.5 REQUIRED COMPONENTS Quick Multimedia ShaderTools)
qt_standard_project_setup(REQUIRES 6.5)

set(LIVE_SOURCES src/main.cpp src/Placement.h)
if(APPLE)
    enable_language(OBJCXX)
    list(APPEND LIVE_SOURCES src/placement_mac.mm)
elseif(WIN32)
    list(APPEND LIVE_SOURCES src/placement_win.cpp)
else()
    list(APPEND LIVE_SOURCES src/placement_linux.cpp)
endif()

qt_add_executable(openwindow-live ${LIVE_SOURCES})

qt_add_qml_module(openwindow-live
    URI OpenWindowLive
    VERSION 1.0
    QML_FILES
        qml/Wallpaper.qml
        qml/MediaWallpaper.qml
        qml/SceneWallpaper.qml
)

qt_add_shaders(openwindow-live "openwindow_live_shaders"
    PREFIX "/OpenWindowLive"
    FILES
        shaders/aurora.frag
        shaders/matrix.frag
        shaders/waves.frag
)

target_link_libraries(openwindow-live PRIVATE Qt6::Quick Qt6::Multimedia)

if(APPLE)
    target_link_libraries(openwindow-live PRIVATE "-framework AppKit")
    set_target_properties(openwindow-live PROPERTIES MACOSX_BUNDLE OFF)
    target_compile_options(openwindow-live PRIVATE $<$<COMPILE_LANGUAGE:OBJCXX>:-fobjc-arc>)
elseif(WIN32)
    target_link_libraries(openwindow-live PRIVATE user32)
    set_target_properties(openwindow-live PROPERTIES WIN32_EXECUTABLE ON)
else()
    find_package(PkgConfig REQUIRED)
    pkg_check_modules(XCB REQUIRED IMPORTED_TARGET xcb)
    target_link_libraries(openwindow-live PRIVATE PkgConfig::XCB)
    # Optional: Wayland wlr-layer-shell through LayerShellQt (KDE).
    find_package(LayerShellQt CONFIG QUIET)
    if(LayerShellQt_FOUND)
        target_link_libraries(openwindow-live PRIVATE LayerShellQt::Interface)
        target_compile_definitions(openwindow-live PRIVATE OPENWINDOW_LIVE_LAYER_SHELL=1)
    endif()
endif()

install(TARGETS openwindow-live RUNTIME DESTINATION bin)
