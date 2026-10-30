find_package(Vulkan REQUIRED)
find_package(glfw3 3.3 REQUIRED)

find_program(
  SLANGC_EXECUTABLE
  NAMES slangc
  HINTS "$ENV{VULKAN_SDK}/bin" REQUIRED)

file(GLOB ROOT_SOURCES CONFIGURE_DEPENDS "${PROJECT_SOURCE_DIR}/*.cpp")

file(GLOB_RECURSE ENGINE_SOURCES CONFIGURE_DEPENDS
     "${CMAKE_CURRENT_LIST_DIR}/*.cpp" "${CMAKE_CURRENT_LIST_DIR}/*.hpp")

add_executable(${PROJECT_NAME} ${ROOT_SOURCES} ${ENGINE_SOURCES})

target_compile_features(${PROJECT_NAME} PRIVATE cxx_std_20)
set_target_properties(${PROJECT_NAME} PROPERTIES CXX_EXTENSIONS OFF)

target_compile_definitions(
  ${PROJECT_NAME} PRIVATE GLFW_INCLUDE_NONE VULKAN_HPP_NO_STRUCT_CONSTRUCTORS
                          "$<$<PLATFORM_ID:Windows>:NOMINMAX>")

target_include_directories(
  ${PROJECT_NAME} PRIVATE "${PROJECT_SOURCE_DIR}" "${CMAKE_CURRENT_LIST_DIR}"
                          "${CMAKE_CURRENT_LIST_DIR}/vulkan")

target_link_libraries(${PROJECT_NAME} PRIVATE glfw Vulkan::Vulkan
                                              ${CMAKE_DL_LIBS})

set(SHADER_SOURCE_DIR "${PROJECT_SOURCE_DIR}/shaders")
set(SHADER_OUTPUT_DIR "${PROJECT_BINARY_DIR}/shaders")

target_compile_definitions(
  ${PROJECT_NAME}
  PRIVATE "RAYMARCHER_SHADER_DIRECTORY=\"${SHADER_OUTPUT_DIR}\"")

set(SPIRV_FILES)

if(NOT DEFINED SHADER_SOURCES)
  file(GLOB_RECURSE SHADER_SOURCES CONFIGURE_DEPENDS
       "${SHADER_SOURCE_DIR}/*.slang")
endif()

foreach(SHADER IN LISTS SHADER_SOURCES)
  get_filename_component(SHADER "${SHADER}" ABSOLUTE BASE_DIR
                         "${PROJECT_SOURCE_DIR}")

  file(RELATIVE_PATH SHADER_PATH "${SHADER_SOURCE_DIR}" "${SHADER}")

  set(SPIRV "${SHADER_OUTPUT_DIR}/${SHADER_PATH}.spv")
  get_filename_component(OUTPUT_DIRECTORY "${SPIRV}" DIRECTORY)

  add_custom_command(
    OUTPUT "${SPIRV}"
    COMMAND "${CMAKE_COMMAND}" -E make_directory "${OUTPUT_DIRECTORY}"
    COMMAND
      "${SLANGC_EXECUTABLE}" "${SHADER}" -target spirv -profile spirv_1_6
      -fvk-use-scalar-layout -matrix-layout-column-major
      -fvk-use-entrypoint-name "-I${SHADER_SOURCE_DIR}" -depfile "${SPIRV}.d" -o
      "${SPIRV}"
    DEPENDS "${SHADER}"
    DEPFILE "${SPIRV}.d"
    COMMENT "Compiling shader ${SHADER_PATH}"
    VERBATIM)

  list(APPEND SPIRV_FILES "${SPIRV}")
endforeach()

add_custom_target(${PROJECT_NAME}_shaders DEPENDS ${SPIRV_FILES})
add_dependencies(${PROJECT_NAME} ${PROJECT_NAME}_shaders)
