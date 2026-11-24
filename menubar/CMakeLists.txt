cmake_minimum_required(VERSION 3.21)
project(openwindow-menubar VERSION 0.0.1 LANGUAGES CXX OBJCXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_OBJCXX_STANDARD 17)
set(CMAKE_OSX_DEPLOYMENT_TARGET "14.0" CACHE STRING "")

if(NOT APPLE)
    message(FATAL_ERROR "openwindow-menubar is macOS only")
endif()

add_executable(openwindow-menubar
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
)
target_include_directories(openwindow-menubar PRIVATE src)
target_compile_options(openwindow-menubar PRIVATE -fobjc-arc -Wall -Wextra -Wno-unused-parameter)
target_link_libraries(openwindow-menubar PRIVATE
    "-framework Cocoa" "-framework CoreGraphics" "-framework ApplicationServices"
    "-framework ScreenCaptureKit" "-framework ServiceManagement" "-framework QuartzCore")
# Info.plist embedded in the Mach-O so the helper is an accessory app (no Dock icon) even when
# launched as a bare executable.
target_link_options(openwindow-menubar PRIVATE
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
add_executable(ow-tests EXCLUDE_FROM_ALL test/unit_tests.mm src/Settings.mm src/Spacing.mm src/LoginItem.mm)
target_include_directories(ow-tests PRIVATE src)
target_compile_options(ow-tests PRIVATE ${OW_TEST_FLAGS})
target_link_libraries(ow-tests PRIVATE "-framework Cocoa")
