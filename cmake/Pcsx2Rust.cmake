# Builds the Rust crate in rust/pcsx2-rs with cargo and exposes it as the
# imported static library target `pcsx2-rs` (Linux only).
#
# Consumers get:
#   - include directory rust/pcsx2-rs/include (pcsx2_rs.h)
#   - PCSX2_RUST=1, PCSX2_RUST_PIPEWIRE=1, PCSX2_RUST_EVDEV=1, PCSX2_RUST_PERF=1 and PCSX2_RUST_DISC=1
#   - the native libraries the Rust std/static lib needs

if(NOT LINUX)
	message(FATAL_ERROR "The Rust components are only supported on Linux.")
endif()

find_program(CARGO_EXECUTABLE cargo HINTS "$ENV{CARGO_HOME}/bin" "$ENV{HOME}/.cargo/bin")
if(NOT CARGO_EXECUTABLE)
	message(FATAL_ERROR "cargo not found. Install Rust (https://rustup.rs) or configure with -DUSE_RUST=OFF.")
endif()

find_package(PkgConfig REQUIRED)
find_package(Threads REQUIRED)
# 0.3.49: pw_buffer.requested and PW_KEY_TARGET_OBJECT (see rust/pcsx2-rs/Cargo.toml).
pkg_check_modules(PIPEWIRE REQUIRED IMPORTED_TARGET libpipewire-0.3>=0.3.49)

set(PCSX2_RUST_DIR "${CMAKE_SOURCE_DIR}/rust")
set(PCSX2_RUST_TARGET_DIR "${CMAKE_BINARY_DIR}/rust-target")

if(CMAKE_BUILD_TYPE STREQUAL "Debug")
	set(PCSX2_RUST_PROFILE_ARG "")
	set(PCSX2_RUST_PROFILE_DIR "debug")
else()
	set(PCSX2_RUST_PROFILE_ARG "--release")
	set(PCSX2_RUST_PROFILE_DIR "release")
endif()

set(PCSX2_RUST_LIB "${PCSX2_RUST_TARGET_DIR}/${PCSX2_RUST_PROFILE_DIR}/libpcsx2_rs.a")

# Cargo tracks its own dependencies, so always invoke it and let it decide what to rebuild.
add_custom_target(pcsx2-rs-cargo
	COMMAND ${CMAKE_COMMAND} -E env "CARGO_TARGET_DIR=${PCSX2_RUST_TARGET_DIR}"
		"${CARGO_EXECUTABLE}" build --locked -p pcsx2-rs --lib ${PCSX2_RUST_PROFILE_ARG}
	WORKING_DIRECTORY "${PCSX2_RUST_DIR}"
	BYPRODUCTS "${PCSX2_RUST_LIB}"
	COMMENT "Building Rust crate pcsx2-rs (${PCSX2_RUST_PROFILE_DIR})"
	USES_TERMINAL
	VERBATIM
)

add_library(pcsx2-rs STATIC IMPORTED GLOBAL)
add_dependencies(pcsx2-rs pcsx2-rs-cargo)
set_target_properties(pcsx2-rs PROPERTIES
	IMPORTED_LOCATION "${PCSX2_RUST_LIB}"
	INTERFACE_INCLUDE_DIRECTORIES "${PCSX2_RUST_DIR}/pcsx2-rs/include"
	INTERFACE_COMPILE_DEFINITIONS "PCSX2_RUST=1;PCSX2_RUST_PIPEWIRE=1;PCSX2_RUST_EVDEV=1;PCSX2_RUST_PERF=1;PCSX2_RUST_DISC=1"
)
# From `cargo rustc -- --print native-static-libs`.
target_link_libraries(pcsx2-rs INTERFACE PkgConfig::PIPEWIRE Threads::Threads gcc_s util rt m ${CMAKE_DL_LIBS})

message(STATUS "Rust components enabled: ${CARGO_EXECUTABLE}, libpipewire ${PIPEWIRE_VERSION}")
