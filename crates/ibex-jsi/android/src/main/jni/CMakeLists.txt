cmake_minimum_required(VERSION 3.16)
project(ibexinstancejni LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(ReactAndroid REQUIRED CONFIG)
find_package(fbjni REQUIRED CONFIG)

get_filename_component(IBEX_JSI_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../../.." ABSOLUTE)
set(IBEX_JSI_STATIC_LIB "${IBEX_JSI_DIR}/android/prebuilt/${ANDROID_ABI}/libibex_jsi.a")

if (NOT EXISTS "${IBEX_JSI_STATIC_LIB}")
  message(FATAL_ERROR
    "Missing prebuilt Rust static library: ${IBEX_JSI_STATIC_LIB}. "
    "Run ./crates/ibex-jsi/scripts/build-android.sh --abis ${ANDROID_ABI} first.")
endif ()

add_library(ibex_jsi_core STATIC IMPORTED)
set_target_properties(ibex_jsi_core PROPERTIES
  IMPORTED_LOCATION "${IBEX_JSI_STATIC_LIB}"
)

add_library(ibexinstancejni SHARED
  "${IBEX_JSI_DIR}/cpp/IbexRuntime.cpp"
  "${IBEX_JSI_DIR}/cpp/IbexRuntimeHost.cpp"
  "${IBEX_JSI_DIR}/cpp/IbexRuntimeObjects.cpp"
  "${CMAKE_CURRENT_SOURCE_DIR}/AndroidCollator.cpp"
  "${CMAKE_CURRENT_SOURCE_DIR}/JIbexInstance.cpp"
  "${CMAKE_CURRENT_SOURCE_DIR}/OnLoad.cpp"
)

target_include_directories(ibexinstancejni PRIVATE
  "${IBEX_JSI_DIR}/include"
  "${IBEX_JSI_DIR}/cpp/include"
  "${IBEX_JSI_DIR}/cpp"
  "${CMAKE_CURRENT_SOURCE_DIR}"
)

target_compile_options(ibexinstancejni PRIVATE
  -fexceptions
  -frtti
  -fvisibility=hidden
  -Wall
  -DFOLLY_NO_CONFIG=1
  -DFOLLY_HAVE_CLOCK_GETTIME=1
  -DFOLLY_USE_LIBCPP=1
  -DFOLLY_CFG_NO_COROUTINES=1
  -DFOLLY_MOBILE=1
  -DFOLLY_HAVE_RECVMMSG=1
  -DFOLLY_HAVE_PTHREAD=1
  -DFOLLY_HAVE_XSI_STRERROR_R=1
)

target_link_options(ibexinstancejni PRIVATE
  -Wl,--exclude-libs,ALL
  -Wl,-z,max-page-size=16384
)

target_link_libraries(ibexinstancejni
  PRIVATE
  ibex_jsi_core
  ReactAndroid::reactnative
  ReactAndroid::jsi
  fbjni::fbjni
  android
  log
  m
  dl
)
