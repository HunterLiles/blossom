cmake_minimum_required(VERSION 3.21)
project(Vulkan LANGUAGES CXX)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

include("${CMAKE_CURRENT_SOURCE_DIR}/engine/engine.cmake")

file(GLOB_RECURSE SCRIPT_SOURCES CONFIGURE_DEPENDS
     "${PROJECT_SOURCE_DIR}/scripts/*.cpp"
     "${PROJECT_SOURCE_DIR}/scripts/*.hpp")

target_sources(${PROJECT_NAME} PRIVATE ${SCRIPT_SOURCES})
target_include_directories(${PROJECT_NAME}
                           PRIVATE "${PROJECT_SOURCE_DIR}/scripts")
