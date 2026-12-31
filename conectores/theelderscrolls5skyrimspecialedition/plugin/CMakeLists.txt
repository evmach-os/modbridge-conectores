# ModBridge.dll — plugin SKSE64 do ModBridge para o Skyrim SE (fase 8, v0.4).
#
# Uma DLL só: a cola C++20 (src/) + o mb-shim (Rust, staticlib, bridge/crates/mb-shim) + as partes do SKSE64 que o
# plugin usa (classes do jogo e endereços RelocAddr da 1.7.104), compiladas aqui como biblioteca estática.
#
# Dependências (conectores/theelderscrolls5skyrimspecialedition/plugin/.deps, ignorado pelo git):
#   skse64/   código-fonte oficial do SKSE64 2.3.1 (scripts/fetch-deps.ps1)
#   extern/   ianpatt/common instalado (find_package(common))
#   json/     nlohmann/json 3.11.3 (scripts/fetch-json.ps1)
#
# mb_shim.lib: por padrão bridge/target/shim/release/mb_shim.lib
#   (cargo build -p mb-shim --release --target-dir bridge/target/shim, na pasta bridge/). CRT estático (/MT) dos dois
#   lados (o workspace Rust usa +crt-static).
cmake_minimum_required(VERSION 3.24)

# A versão vem da tag (docs/VERSOES.md): "1.2.3-beta.1" inteira nos textos, 1.2.3 nos campos numéricos.
set(MB_VERSAO "$ENV{MODBRIDGE_VERSAO}")
if(MB_VERSAO STREQUAL "")
	set(MB_VERSAO "0.0.0-dev")
endif()
if(NOT MB_VERSAO MATCHES "^[0-9]+\\.[0-9]+\\.[0-9]+")
	message(FATAL_ERROR "MODBRIDGE_VERSAO: use 1.2.3 (veio '${MB_VERSAO}')")
endif()
project(ModBridgeSkse VERSION ${CMAKE_MATCH_0} LANGUAGES CXX RC)

set(MB_DEPS "${CMAKE_CURRENT_SOURCE_DIR}/.deps" CACHE PATH "Pasta das dependências (skse64, extern, json)")
set(MB_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../../modbridge" CACHE PATH "a pasta do ModBridge")
set(MB_SHIM_LIB "${MB_REPO_ROOT}/bridge/target/shim/release/mb_shim.lib" CACHE FILEPATH "mb_shim.lib (staticlib do mb-shim)")

set(SKSE_ROOT "${MB_DEPS}/skse64")
if(NOT EXISTS "${SKSE_ROOT}/skse64/PluginAPI.h")
	message(FATAL_ERROR "SKSE64 não encontrado em ${SKSE_ROOT}. Rode conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-deps.ps1")
endif()
if(NOT EXISTS "${MB_DEPS}/json/nlohmann/json.hpp")
	message(FATAL_ERROR "nlohmann/json não encontrado. Rode conectores/theelderscrolls5skyrimspecialedition/scripts/fetch-json.ps1")
endif()

# Versão do jogo para a qual o plugin é compilado (o SKSE recusa o plugin em outra versão).
include("${SKSE_ROOT}/cmake/versioning.cmake")

set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded$<$<CONFIG:Debug>:Debug>")
set(CMAKE_POSITION_INDEPENDENT_CODE ON)

find_package(common REQUIRED CONFIG PATHS "${MB_DEPS}/extern/lib/cmake/common" NO_DEFAULT_PATH)

# ---- SKSE64 (estático, só o que o plugin usa) ------------------------------------------------------------------------
# O skse64 oficial é uma DLL (skse64_1_7_104.dll) que não exporta as classes do jogo: plugins compilam as fontes do SKSE
# junto (como o projeto de exemplo do SKSE). Os globais do SKSE (gerenciador de plugins, ganchos) NÃO são usados aqui;
# o plugin fala com o SKSE só pelas interfaces de PluginAPI.h.
include("${SKSE_ROOT}/skse64_common/cmake/sourcelist.cmake")
set(skse64_common_sources ${sources})
list(TRANSFORM skse64_common_sources PREPEND "${SKSE_ROOT}/skse64_common/")

include("${SKSE_ROOT}/skse64/cmake/sourcelist.cmake")
set(skse64_sources ${sources})
list(REMOVE_ITEM skse64_sources skse64.cpp)
list(TRANSFORM skse64_sources PREPEND "${SKSE_ROOT}/skse64/")

add_library(mb_skse64 STATIC ${skse64_common_sources} ${skse64_sources})
target_include_directories(mb_skse64 PUBLIC "${SKSE_ROOT}" "${SKSE_ROOT}/xbyak")
target_compile_definitions(mb_skse64 PUBLIC RUNTIME RUNTIME_VERSION=${RUNTIME_VERSION_PACKED} _CRT_SECURE_NO_WARNINGS)
target_compile_features(mb_skse64 PUBLIC cxx_std_17)
target_compile_options(mb_skse64 PRIVATE /MP /W0 /bigobj)
target_link_libraries(mb_skse64 PUBLIC xse::common)

# ---- mb-shim -----------------------------------------------------------------------------------------------------------
add_library(mb_shim_api INTERFACE)
target_include_directories(mb_shim_api INTERFACE "${MB_REPO_ROOT}/bridge/crates/mb-shim/include")
if(NOT EXISTS "${MB_SHIM_LIB}")
	message(FATAL_ERROR "mb_shim.lib não encontrado em ${MB_SHIM_LIB}.\n"
		"Compile: cargo build -p mb-shim --release --target-dir bridge/target/shim (na pasta bridge/), "
		"(mb_shim.h: bridge/crates/mb-shim/include).")
endif()
# Bibliotecas de sistema que a staticlib do Rust pede (bridge/crates/mb-shim/README.md).
target_link_libraries(mb_shim_api INTERFACE "${MB_SHIM_LIB}" kernel32 ntdll userenv ws2_32 dbghelp synchronization)

# ---- ModBridge.dll -----------------------------------------------------------------------------------------------------
file(GLOB MB_SOURCES CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/src/*.cpp" "${CMAKE_CURRENT_SOURCE_DIR}/src/*.h")

configure_file(src/ModBridge.rc.in "${CMAKE_CURRENT_BINARY_DIR}/ModBridge.rc" @ONLY)
add_library(ModBridge SHARED ${MB_SOURCES} "${CMAKE_CURRENT_BINARY_DIR}/ModBridge.rc")
set_target_properties(ModBridge PROPERTIES OUTPUT_NAME "ModBridge")
target_compile_features(ModBridge PRIVATE cxx_std_20)
target_include_directories(ModBridge PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/src" "${MB_DEPS}/json")
target_compile_definitions(ModBridge PRIVATE
	MB_PLUGIN_VERSION_STR="${MB_VERSAO}"
	MB_PLUGIN_VERSION_MAJOR=${PROJECT_VERSION_MAJOR}
	MB_PLUGIN_VERSION_MINOR=${PROJECT_VERSION_MINOR}
	MB_PLUGIN_VERSION_PATCH=${PROJECT_VERSION_PATCH}
	MB_GAME_VERSION_STR="${RUNTIME_VERSION_MAJOR}.${RUNTIME_VERSION_MINOR}.${RUNTIME_VERSION_PATCH}"
	NOMINMAX WIN32_LEAN_AND_MEAN)
# O common força o IPrefix.h como cabeçalho pré-compilado (INTERFACE_PRECOMPILE_HEADERS); a cola C++20 não precisa.
set_target_properties(ModBridge PROPERTIES DISABLE_PRECOMPILE_HEADERS ON)
target_compile_options(ModBridge PRIVATE /MP /W4 /utf-8 /permissive- /Zc:__cplusplus /bigobj
	/wd4100 /wd4201 /wd4245 /wd4244 /wd4267 /wd4389 /wd4458 /wd4996 /wd4505 /wd4127 /wd4324)
target_link_libraries(ModBridge PRIVATE mb_skse64 mb_shim_api version shell32 ole32 xaudio2 delayimp)
# A voz (Voice.cpp) carrega o XAudio2 só ao abrir a saída: sem ele, o plugin entra do mesmo jeito.
target_link_options(ModBridge PRIVATE "/DELAYLOAD:XAUDIO2_9.dll")
target_link_options(ModBridge PRIVATE "$<$<CONFIG:Release>:/DEBUG:FULL;/OPT:REF;/OPT:ICF;/INCREMENTAL:NO>")

# ---- teste isolado do solver de tecido (sem o jogo; scripts/build.ps1 roda depois de compilar) --------------------------
add_executable(cloth_solver_test tests/cloth_solver_test.cpp)
target_compile_features(cloth_solver_test PRIVATE cxx_std_20)
target_include_directories(cloth_solver_test PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/src")
target_compile_options(cloth_solver_test PRIVATE /W4 /utf-8 /permissive-)
set_target_properties(cloth_solver_test PROPERTIES DISABLE_PRECOMPILE_HEADERS ON)
