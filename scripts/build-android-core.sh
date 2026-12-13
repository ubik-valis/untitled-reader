#!/usr/bin/env bash
# Builds the Rust core for Android (arm64 phones, x86_64 emulators) into the app's jniLibs.
# Needs the Android NDK (ANDROID_NDK_HOME) and: rustup target add aarch64-linux-android x86_64-linux-android
set -euo pipefail
cd "$(dirname "$0")/../core"

NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:-}}"
[ -d "$NDK" ] || { echo "Set ANDROID_NDK_HOME to the Android NDK" >&2; exit 1; }
case "$(uname -s)" in
  Darwin) HOST=darwin-x86_64 ;;
  *) HOST=linux-x86_64 ;;
esac
BIN="$NDK/toolchains/llvm/prebuilt/$HOST/bin"
API=29
OUT=../android/app/src/main/jniLibs

build() {
  local target=$1 abi=$2 clang=$3
  local var
  var="CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_LINKER"
  export "$var=$BIN/${clang}${API}-clang"
  export "CC_${target//-/_}=$BIN/${clang}${API}-clang"
  export "AR_${target//-/_}=$BIN/llvm-ar"
  # 16 KB pages: required by Google Play for apps with native code.
  RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" \
    cargo build ${CARGO_FLAGS:-} --release --features jni --target "$target" --lib
  mkdir -p "$OUT/$abi"
  cp "target/$target/release/libreader_core.so" "$OUT/$abi/"
  "$BIN/llvm-strip" "$OUT/$abi/libreader_core.so"
}

build aarch64-linux-android arm64-v8a aarch64-linux-android
build x86_64-linux-android x86_64 x86_64-linux-android
echo "Built $OUT"
