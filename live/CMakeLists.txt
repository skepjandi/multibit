cmake_minimum_required(VERSION 3.21)
project(multibit-live VERSION 0.0.2 LANGUAGES CXX)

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

qt_add_executable(multibit-live ${LIVE_SOURCES})

qt_add_qml_module(multibit-live
    URI MultiBitLive
    VERSION 1.0
    QML_FILES
        qml/Wallpaper.qml
        qml/MediaWallpaper.qml
        qml/SceneWallpaper.qml
)

qt_add_shaders(multibit-live "multibit_live_shaders"
    PREFIX "/MultiBitLive"
    FILES
        shaders/aurora.frag
        shaders/matrix.frag
        shaders/waves.frag
)

target_link_libraries(multibit-live PRIVATE Qt6::Quick Qt6::Multimedia)

if(APPLE)
    target_link_libraries(multibit-live PRIVATE "-framework AppKit")
    set_target_properties(multibit-live PROPERTIES MACOSX_BUNDLE OFF)
    target_compile_options(multibit-live PRIVATE $<$<COMPILE_LANGUAGE:OBJCXX>:-fobjc-arc>)
elseif(WIN32)
    target_link_libraries(multibit-live PRIVATE user32)
    set_target_properties(multibit-live PROPERTIES WIN32_EXECUTABLE ON)
else()
    find_package(PkgConfig REQUIRED)
    pkg_check_modules(XCB REQUIRED IMPORTED_TARGET xcb)
    target_link_libraries(multibit-live PRIVATE PkgConfig::XCB)
    # Optional: Wayland wlr-layer-shell through LayerShellQt (KDE).
    find_package(LayerShellQt CONFIG QUIET)
    if(LayerShellQt_FOUND)
        target_link_libraries(multibit-live PRIVATE LayerShellQt::Interface)
        target_compile_definitions(multibit-live PRIVATE MULTIBIT_LIVE_LAYER_SHELL=1)
    endif()
endif()

install(TARGETS multibit-live RUNTIME DESTINATION bin)
