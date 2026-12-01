#!/usr/bin/env bash
# Builds the RGE platformer demo as an Android APK (NativeActivity: no Java,
# Kotlin or Gradle needed) and signs it with a debug key.
#
#   tools/build_android.sh                 # -> dist/android/rge-platformer.apk
#   TARGETS="arm64-v8a" tools/build_android.sh
#
# Needs:
#   rustup target add aarch64-linux-android x86_64-linux-android
#   cargo install cargo-ndk
#   An Android SDK (ANDROID_HOME) with an NDK, build-tools and a platform, e.g.
#   sdkmanager "ndk;30.0.16248370" "build-tools;37.0.0" "platforms;android-37.0"
#   A JDK (for apksigner and keytool).
# Install on a phone: adb install -r dist/android/rge-platformer.apk
set -euo pipefail
cd "$(dirname "$0")/.."

SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
if [ -z "$SDK" ] || [ ! -d "$SDK" ]; then
  echo "Set ANDROID_HOME to your Android SDK." >&2
  exit 1
fi
latest() { find "$1" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1; }
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(latest "$SDK/ndk")}
BUILD_TOOLS=${BUILD_TOOLS:-$(latest "$SDK/build-tools")}
PLATFORM=${ANDROID_PLATFORM:-$(latest "$SDK/platforms")}
MIN_SDK=${MIN_SDK:-26}       # AAudio (sound) needs Android 8.0
TARGET_SDK=${TARGET_SDK:-$(sed -n "s/^AndroidVersion.ApiLevel=//p" "$PLATFORM/source.properties" | cut -d. -f1)}
TARGETS=${TARGETS:-arm64-v8a x86_64}
OUT=dist/android
APK=$OUT/rge-platformer.apk
echo "NDK:         $ANDROID_NDK_HOME"
echo "build-tools: $BUILD_TOOLS"
echo "platform:    $PLATFORM (target SDK $TARGET_SDK, min SDK $MIN_SDK)"

rm -rf "$OUT/apk" "$OUT"/*.apk "$OUT/res.zip"
mkdir -p "$OUT/apk/lib"

# 1. The game as a shared library per ABI: dist/android/apk/lib/<abi>/librge_demo.so
target_args=()
for t in $TARGETS; do target_args+=(-t "$t"); done
cargo ndk "${target_args[@]}" -P "$MIN_SDK" -o "$OUT/apk/lib" \
  build -p rge_android_demo --profile mobile

# 2. Manifest and resources (icon, app name).
"$BUILD_TOOLS/aapt2" compile --dir android/res -o "$OUT/res.zip"
"$BUILD_TOOLS/aapt2" link -o "$OUT/unaligned.apk" \
  --manifest android/AndroidManifest.xml \
  -I "$PLATFORM/android.jar" \
  --min-sdk-version "$MIN_SDK" --target-sdk-version "$TARGET_SDK" \
  "$OUT/res.zip"

# 3. Native libraries, stored uncompressed so Android can map them directly
#    (extractNativeLibs="false"), then aligned to 16 KB pages (Android 15+).
(cd "$OUT/apk" && zip -q -0 -r ../unaligned.apk lib)
"$BUILD_TOOLS/zipalign" -P 16 -f 4 "$OUT/unaligned.apk" "$OUT/aligned.apk"

# 4. Sign with a debug key (create one the first time).
KEYSTORE=${KEYSTORE:-$OUT/debug.keystore}
if [ ! -f "$KEYSTORE" ]; then
  keytool -genkeypair -keystore "$KEYSTORE" -storepass android -keypass android \
    -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Android Debug,O=Android,C=US" >/dev/null 2>&1
fi
"$BUILD_TOOLS/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:android \
  --out "$APK" "$OUT/aligned.apk"
"$BUILD_TOOLS/apksigner" verify "$APK"
rm -f "$OUT/unaligned.apk" "$OUT/aligned.apk" "$APK.idsig"

echo "Done: $APK ($(du -h "$APK" | cut -f1))"
echo "Install with: adb install -r $APK"
