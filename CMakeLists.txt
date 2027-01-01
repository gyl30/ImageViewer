cmake_minimum_required(VERSION 3.16)

project(ImageViewer VERSION 0.1.0 LANGUAGES CXX
    DESCRIPTION "Lightweight waterfall image viewer"
    HOMEPAGE_URL "https://github.com/gyl30/ImageViewer")

set(IMAGEVIEWER_VERSION "${PROJECT_VERSION}-rc.1")

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
    set(CMAKE_BUILD_TYPE Release CACHE STRING "Build type" FORCE)
endif()

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(CMAKE_AUTOMOC ON)
set(CMAKE_AUTORCC ON)
set(CMAKE_AUTOUIC ON)

find_package(ZLIB REQUIRED)
find_package(Qt6 6.4.2 REQUIRED COMPONENTS Widgets Core Gui Concurrent Svg)

option(IMAGEVIEWER_SANITIZE "使用 ASan 和 UBSan 构建，发现错误立即失败" OFF)
if(IMAGEVIEWER_SANITIZE)
    add_compile_options(-fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
    add_link_options(-fsanitize=address,undefined)
endif()

add_library(imageviewer_core OBJECT
    app_theme.cc
    capture_info.cc
    file_scanner.cc
    file_size_text.cc
    gallery_empty_state.cc
    image_decode.cc
    image_pipeline.cc
    thumbnail_decode.cc
    image_loader.cc
    image_size_store.cc
    image_viewer_window.cc
    jpeg_region_reader.cc
    jpeg_tiles_item.cc
    main_window.cc
    open_dialog.cc
    preview_controller.cc
    preview_toolbar.cc
    shared_preferences.cc
    shortcut_dialog.cc
    system_theme.cc
    thumbnail_disk_cache.cc
    tooltip_text.cc
    waterfall_item.cc
    waterfall_scene.cc
    waterfall_view.cc
    window_title_bar.cc
    resources.qrc
)
target_include_directories(imageviewer_core PUBLIC ${CMAKE_CURRENT_SOURCE_DIR})
target_link_libraries(imageviewer_core PUBLIC Qt6::Widgets Qt6::Core Qt6::Gui Qt6::Concurrent Qt6::Svg ZLIB::ZLIB)
if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    find_package(Qt6 COMPONENTS DBus QUIET)
    if(TARGET Qt6::DBus)
        target_link_libraries(imageviewer_core PUBLIC Qt6::DBus)
    endif()

    option(IMAGEVIEWER_USE_LIBDEFLATE "使用 libdeflate 加速 16 位 PNG 缩略图解码" ON)
    if(IMAGEVIEWER_USE_LIBDEFLATE)
        find_package(PkgConfig QUIET)
        if(PKG_CONFIG_FOUND)
            pkg_check_modules(LIBDEFLATE QUIET IMPORTED_TARGET libdeflate>=1.10)
        endif()
        if(TARGET PkgConfig::LIBDEFLATE)
            target_sources(imageviewer_core PRIVATE png_thumbnail.cc)
            target_compile_definitions(imageviewer_core PRIVATE IMAGEVIEWER_USE_LIBDEFLATE)
            target_link_libraries(imageviewer_core PRIVATE PkgConfig::LIBDEFLATE)
        endif()
    endif()
endif()

option(IMAGEVIEWER_USE_LIBJPEG "使用 libjpeg-turbo 分块显示大幅 JPEG（实验功能）" OFF)
option(IMAGEVIEWER_JPEG_BANDS "使用可用的 libjpeg-turbo 按行读取图库长图" ON)
if(IMAGEVIEWER_USE_LIBJPEG)
    find_package(JPEG REQUIRED)
elseif(IMAGEVIEWER_JPEG_BANDS)
    find_package(JPEG QUIET)
endif()
if(TARGET JPEG::JPEG)
    include(CheckCXXSourceCompiles)
    set(CMAKE_REQUIRED_LIBRARIES JPEG::JPEG)
    # 原版 libjpeg 没有跳行接口和扩展像素格式。
    check_cxx_source_compiles("#include <cstdio>
#include <jpeglib.h>
int main() { jpeg_decompress_struct info{}; info.out_color_space = JCS_EXT_BGRX; return jpeg_skip_scanlines(&info, 0); }"
        IMAGEVIEWER_HAS_JPEG_SKIP)
    unset(CMAKE_REQUIRED_LIBRARIES)
    if(IMAGEVIEWER_JPEG_BANDS AND IMAGEVIEWER_HAS_JPEG_SKIP)
        set(CMAKE_REQUIRED_LIBRARIES JPEG::JPEG)
        check_cxx_source_compiles("#include <cstdio>
#include <jpeglib.h>
int main() { jpeg_decompress_struct info{}; unsigned char* profile{}; unsigned len{};
return jpeg_read_icc_profile(&info, &profile, &len); }" IMAGEVIEWER_HAS_JPEG_ICC)
        unset(CMAKE_REQUIRED_LIBRARIES)
        if(IMAGEVIEWER_HAS_JPEG_ICC)
            target_sources(imageviewer_core PRIVATE jpeg_band.cc jpeg_spectral.cc jpeg_scan.cc jpeg_rows.cc)
            target_compile_definitions(imageviewer_core PUBLIC IMAGEVIEWER_JPEG_BANDS)
            target_link_libraries(imageviewer_core PRIVATE JPEG::JPEG)
        endif()
    endif()
endif()
if(IMAGEVIEWER_USE_LIBJPEG)
    if(NOT IMAGEVIEWER_HAS_JPEG_SKIP)
        message(FATAL_ERROR "IMAGEVIEWER_USE_LIBJPEG 需要支持跳行解码的 libjpeg-turbo")
    endif()
    target_compile_definitions(imageviewer_core PRIVATE IMAGEVIEWER_USE_LIBJPEG)
    target_link_libraries(imageviewer_core PRIVATE JPEG::JPEG)
endif()

option(IMAGEVIEWER_HARDENING "在优化构建中启用编译器和链接器加固" ON)
if(IMAGEVIEWER_HARDENING AND NOT IMAGEVIEWER_SANITIZE)
    include(cmake/Hardening.cmake)
    imageviewer_enable_hardening()
endif()

if(WIN32)
    qt_add_executable(ImageViewer WIN32 main.cc)
else()
    qt_add_executable(ImageViewer main.cc)
endif()

if(APPLE)
    set_target_properties(ImageViewer PROPERTIES
        MACOSX_BUNDLE TRUE
        MACOSX_BUNDLE_GUI_IDENTIFIER "io.github.gyl30.ImageViewer"
        MACOSX_BUNDLE_BUNDLE_NAME "ImageViewer"
        MACOSX_BUNDLE_SHORT_VERSION_STRING "${PROJECT_VERSION}"
        MACOSX_BUNDLE_BUNDLE_VERSION "${PROJECT_VERSION}"
    )
endif()

target_link_libraries(ImageViewer PRIVATE imageviewer_core)
target_compile_definitions(ImageViewer PRIVATE IMAGEVIEWER_VERSION="${IMAGEVIEWER_VERSION}")

include(GNUInstallDirs)
if(APPLE)
    install(TARGETS ImageViewer BUNDLE DESTINATION .)
else()
    install(TARGETS ImageViewer RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
endif()
if(WIN32)
    get_filename_component(QT_INSTALL_PREFIX "${Qt6_DIR}/../../.." ABSOLUTE)
    configure_file(cmake/DeployQt.cmake.in ${CMAKE_CURRENT_BINARY_DIR}/DeployQt.cmake @ONLY)
    install(SCRIPT ${CMAKE_CURRENT_BINARY_DIR}/DeployQt.cmake)
elseif(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    install(FILES packaging/io.github.gyl30.ImageViewer.desktop
        DESTINATION ${CMAKE_INSTALL_DATAROOTDIR}/applications)
    install(FILES icons/app.svg
        DESTINATION ${CMAKE_INSTALL_DATAROOTDIR}/icons/hicolor/scalable/apps
        RENAME io.github.gyl30.ImageViewer.svg)
    install(FILES packaging/copyright
        DESTINATION ${CMAKE_INSTALL_DATAROOTDIR}/doc/imageviewer)
endif()

include(CTest)
if(BUILD_TESTING)
    find_package(Qt6 REQUIRED COMPONENTS Test)
    function(imageviewer_add_test name target)
        if(WIN32)
            set(log_options -v1 -o -,txt -o "${name}-tests.txt,txt")
        endif()
        add_test(NAME ${name} COMMAND ${target} ${log_options})
        set_tests_properties(${name} PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen" TIMEOUT 90)
    endfunction()

    add_executable(imageviewer_tests tests/correctness_test.cc)
    target_link_libraries(imageviewer_tests PRIVATE imageviewer_core Qt6::Test)
    imageviewer_add_test(correctness imageviewer_tests)

    if(IMAGEVIEWER_JPEG_BANDS AND IMAGEVIEWER_HAS_JPEG_SKIP AND IMAGEVIEWER_HAS_JPEG_ICC AND TARGET JPEG::JPEG)
        add_executable(spectral_test tests/spectral_test.cc)
        target_link_libraries(spectral_test PRIVATE imageviewer_core Qt6::Test JPEG::JPEG)
        imageviewer_add_test(spectral spectral_test)
        add_dependencies(imageviewer_tests spectral_test)
    endif()

    foreach(test_name capture_info gallery viewer window)
        add_executable(${test_name}_test tests/${test_name}_test.cc)
        target_link_libraries(${test_name}_test PRIVATE imageviewer_core Qt6::Test)
        imageviewer_add_test(${test_name} ${test_name}_test)
        # 发布脚本只构建 imageviewer_tests，随后运行全部 ctest。
        add_dependencies(imageviewer_tests ${test_name}_test)
    endforeach()

    if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
        add_executable(imageviewer_benchmark tools/performance_probe.cc)
        target_link_libraries(imageviewer_benchmark PRIVATE imageviewer_core Qt6::Test)
    endif()
endif()

if(WIN32 OR CMAKE_SYSTEM_NAME STREQUAL "Linux")
    include(cmake/Packaging.cmake)
endif()
