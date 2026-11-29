cmake_minimum_required(VERSION 3.21)
project(multibit-menubar VERSION 0.0.3 LANGUAGES CXX OBJCXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_OBJCXX_STANDARD 17)
set(CMAKE_OSX_DEPLOYMENT_TARGET "14.0" CACHE STRING "")

if(NOT APPLE)
    message(FATAL_ERROR "multibit-menubar is macOS only")
endif()

add_executable(multibit-menubar
    src/main.mm
    src/Server.mm
    src/Settings.mm
    src/Sections.mm
    src/Triggers.mm
    src/Items.mm
    src/ItemsLogic.mm
    src/Spacing.mm
    src/LoginItem.mm
    src/Appearance.mm
    src/IceBar.mm
    src/SearchPanel.mm
    src/PanelKit.mm
    src/DaemonClient.mm
    src/ClipboardLogic.mm
    src/ClipboardPanel.mm
)
target_include_directories(multibit-menubar PRIVATE src)
target_compile_options(multibit-menubar PRIVATE -fobjc-arc -Wall -Wextra -Wno-unused-parameter)
target_link_libraries(multibit-menubar PRIVATE
    "-framework Cocoa" "-framework CoreGraphics" "-framework ApplicationServices"
    "-framework Carbon" "-framework ScreenCaptureKit" "-framework ServiceManagement" "-framework QuartzCore")
# Info.plist embedded in the Mach-O so the helper is an accessory app (no Dock icon) even when
# launched as a bare executable.
target_link_options(multibit-menubar PRIVATE
    "-sectcreate" "__TEXT" "__info_plist" "${CMAKE_CURRENT_SOURCE_DIR}/Info.plist")

# ---- test-only targets (not built by default, not installed) -------------------------------
set(OW_TEST_FLAGS -fobjc-arc -Wall -Wextra -Wno-unused-parameter)

add_executable(ow-fixture EXCLUDE_FROM_ALL test/fixture.mm)
target_compile_options(ow-fixture PRIVATE ${OW_TEST_FLAGS})
target_link_libraries(ow-fixture PRIVATE "-framework Cocoa")

add_executable(ow-items-test EXCLUDE_FROM_ALL test/items_logic_test.mm src/ItemsLogic.mm)
target_include_directories(ow-items-test PRIVATE src)
target_compile_options(ow-items-test PRIVATE ${OW_TEST_FLAGS})
target_link_libraries(ow-items-test PRIVATE "-framework Foundation" "-framework CoreGraphics")

# Pure-logic unit tests: settings merge/validate, colours, spacing validation, login plist.
add_executable(ow-tests EXCLUDE_FROM_ALL test/unit_tests.mm src/Settings.mm src/Spacing.mm src/LoginItem.mm src/ClipboardLogic.mm)
target_include_directories(ow-tests PRIVATE src)
target_compile_options(ow-tests PRIVATE ${OW_TEST_FLAGS})
target_link_libraries(ow-tests PRIVATE "-framework Cocoa")
