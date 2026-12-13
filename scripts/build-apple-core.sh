#!/bin/sh
# Build the Rust core for iPhone/iPad (device and simulator) and the Mac (Apple silicon and
# Intel) into apple/Frameworks/ReaderCore.xcframework. Run after any change in core/ or reader-js/.
set -eu
cd "$(dirname "$0")/../core"

TARGETS="aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin x86_64-apple-darwin"
for t in $TARGETS; do
  cargo build --release --lib --target "$t" ${CARGO_FLAGS:-}
done

OUT=../apple/Frameworks
rm -rf "$OUT/ReaderCore.xcframework" "$OUT/tmp"
mkdir -p "$OUT/tmp/headers" "$OUT/tmp/macos"
cp include/reader_core.h "$OUT/tmp/headers/"
cat > "$OUT/tmp/headers/module.modulemap" <<'EOF'
module ReaderCoreFFI {
    header "reader_core.h"
    export *
}
EOF
lipo -create \
  target/aarch64-apple-darwin/release/libreader_core.a \
  target/x86_64-apple-darwin/release/libreader_core.a \
  -output "$OUT/tmp/macos/libreader_core.a"

xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libreader_core.a -headers "$OUT/tmp/headers" \
  -library target/aarch64-apple-ios-sim/release/libreader_core.a -headers "$OUT/tmp/headers" \
  -library "$OUT/tmp/macos/libreader_core.a" -headers "$OUT/tmp/headers" \
  -output "$OUT/ReaderCore.xcframework"
rm -rf "$OUT/tmp"
echo "Built $OUT/ReaderCore.xcframework"
