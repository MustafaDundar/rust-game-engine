#!/usr/bin/env bash
# Builds an RGE example as an iOS app (needs a Mac with Xcode).
#
#   tools/build_ios.sh                     # platformer for the simulator -> dist/ios/platformer.app
#   tools/build_ios.sh ui --run            # build, boot a simulator, install and launch
#   tools/build_ios.sh platformer --device # an iPhone/iPad build (aarch64-apple-ios)
#   tools/build_ios.sh --boot              # just start booting the simulator
#
# Needs:
#   rustup target add aarch64-apple-ios-sim aarch64-apple-ios
#   Xcode 26 (see the note below about Xcode 27).
#
# Options (environment variables):
#   BUNDLE_ID                   app id (default io.github.rge.<example>)
#   IPHONEOS_DEPLOYMENT_TARGET  oldest iOS version (default 15.0)
#   PROFILE                     cargo profile (default mobile: small and fast; dev builds quicker)
#   SIM_DEVICE                  simulator to use with --run (default: the newest iPhone)
#   SIM_LOG                     --run: write the game's output to this file
#   CODESIGN_IDENTITY           --device: e.g. "Apple Development: you@example.com (TEAMID)"
#   PROVISIONING_PROFILE        --device: path to a .mobileprovision for BUNDLE_ID
#
# Install a signed device build with
#   xcrun devicectl device install app --device <id> dist/ios/<example>.app
#
# Xcode 27: apps built with the iOS 27 SDK must use UIKit's scene life cycle or
# they do not launch. winit 0.30 does not yet, so build with Xcode 26 for now
# (select it with DEVELOPER_DIR=/Applications/Xcode_26.x.app/Contents/Developer).
# Apps built that way keep running on iOS 27.
set -euo pipefail
cd "$(dirname "$0")/.."

# The named simulator (SIM_DEVICE), or the newest available iPhone.
pick_simulator() {
  local udid
  udid=$(xcrun simctl list devices available --json | python3 -c '
import json, sys
want = sys.argv[1]
found = []
for runtime, devices in json.load(sys.stdin)["devices"].items():
    if "iOS" not in runtime:
        continue
    for d in devices:
        if (want and d["name"] == want) or (not want and d["name"].startswith("iPhone")):
            found.append((runtime, d["name"], d["udid"]))
if found:
    print(sorted(found)[-1][2])
' "${SIM_DEVICE:-}")
  if [ -z "$udid" ]; then
    echo "no iPhone simulator found; create one in Xcode or with xcrun simctl create" >&2
    exit 1
  fi
  echo "$udid"
}

EXAMPLE=platformer
DEVICE=0
RUN=0
for arg in "$@"; do
  case $arg in
    --device) DEVICE=1 ;;
    --simulator) DEVICE=0 ;;
    --run) RUN=1 ;;
    --boot)
      # Only start booting the simulator (it takes a while the first time),
      # e.g. while the game builds.
      UDID=$(pick_simulator)
      echo "Booting simulator $UDID"
      xcrun simctl boot "$UDID" 2> /dev/null || true
      exit 0
      ;;
    -h | --help)
      sed -n '2,30p' "$0"
      exit 0
      ;;
    -*)
      echo "unknown option $arg" >&2
      exit 1
      ;;
    *) EXAMPLE=$arg ;;
  esac
done
if [ "$DEVICE" = 1 ] && [ "$RUN" = 1 ]; then
  echo "--run starts a simulator; install device builds with xcrun devicectl" >&2
  exit 1
fi
if [ ! -f "crates/rge/examples/$EXAMPLE.rs" ]; then
  echo "no example called $EXAMPLE (see crates/rge/examples)" >&2
  exit 1
fi

if [ "$DEVICE" = 1 ]; then
  TARGET=aarch64-apple-ios
  SDK=iphoneos
  PLATFORM=iPhoneOS
else
  TARGET=aarch64-apple-ios-sim
  SDK=iphonesimulator
  PLATFORM=iPhoneSimulator
fi
export IPHONEOS_DEPLOYMENT_TARGET=${IPHONEOS_DEPLOYMENT_TARGET:-15.0}
SDK_VERSION=$(xcrun --sdk "$SDK" --show-sdk-version)
if [ "${SDK_VERSION%%.*}" -ge 27 ]; then
  echo "warning: the iOS $SDK_VERSION SDK requires the UIKit scene life cycle, which" >&2
  echo "winit 0.30 does not use yet, so the app may not launch. Use Xcode 26." >&2
fi
# Bundle ids allow letters, digits, '-' and '.'.
BUNDLE_ID=${BUNDLE_ID:-io.github.rge.${EXAMPLE//_/-}}
# "animation_tree" -> "Animation Tree"
TITLE="RGE $(echo "$EXAMPLE" | tr '_' ' ' | awk '{for (i = 1; i <= NF; i++) $i = toupper(substr($i, 1, 1)) substr($i, 2)} 1')"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=dist/ios
APP=$OUT/$EXAMPLE.app
echo "Building $TITLE ($BUNDLE_ID) for $TARGET, iOS $IPHONEOS_DEPLOYMENT_TARGET+ (SDK $SDK_VERSION)"

PROFILE=${PROFILE:-mobile}
BUILD=(cargo build -p rge --example "$EXAMPLE" --target "$TARGET" --profile "$PROFILE")
if [ "$DEVICE" = 0 ] && grep -A1 '^name = "wgpu-hal"$' Cargo.lock | grep -q '^version = "31\.0\.1"$'; then
  # wgpu-hal 31.0.1 tries out a Metal feature that the simulator lacks, and the
  # app stops as soon as it starts (gfx-rs/wgpu#11504). Until a release has the
  # fix, the simulator gets a copy without that trial. Devices are not affected.
  cargo fetch --locked --target "$TARGET"
  HAL=$(cargo metadata --locked --format-version 1 --filter-platform "$TARGET" | python3 -c '
import json, os, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == "wgpu-hal":
        print(os.path.dirname(p["manifest_path"]))
')
  COPY=$PWD/target/wgpu-hal-simulator
  rm -rf "$COPY"
  mkdir -p target
  cp -R "$HAL" "$COPY"
  python3 - "$COPY/src/metal/adapter.rs" <<'PATCH'
import sys
path = sys.argv[1]
with open(path) as file:
    text = file.read()
old = "    !is_virtual && !tier1_mac\n"
if text.count(old) != 1:
    sys.exit("wgpu-hal 31.0.1 does not look as expected: " + path)
with open(path, "w") as file:
    file.write(text.replace(old, '    !cfg!(target_abi = "sim") && !is_virtual && !tier1_mac\n'))
PATCH
  # Cargo notes the copy in Cargo.lock; take that back afterwards.
  LOCK=$(mktemp)
  cp Cargo.lock "$LOCK"
  trap 'cp "$LOCK" Cargo.lock; rm -f "$LOCK"' EXIT
  "${BUILD[@]}" --config "patch.crates-io.wgpu-hal.path = '$COPY'"
  cp "$LOCK" Cargo.lock
  rm -f "$LOCK"
  trap - EXIT
else
  "${BUILD[@]}"
fi
[ "$PROFILE" = dev ] && PROFILE_DIR=debug || PROFILE_DIR=$PROFILE

rm -rf "$APP"
mkdir -p "$APP"
cp "target/$TARGET/$PROFILE_DIR/examples/$EXAMPLE" "$APP/$EXAMPLE"

# The app icon (the Android launcher icon, scaled for iPhone and iPad).
ICON=android/res/mipmap-xxxhdpi/ic_launcher.png
for spec in "60x60@2x 120" "60x60@3x 180" "76x76@2x 152"; do
  set -- $spec
  sips -z "$2" "$2" "$ICON" --out "$APP/AppIcon$1.png" > /dev/null
done

cat > "$APP/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleExecutable</key><string>$EXAMPLE</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>$TITLE</string>
  <key>CFBundleDisplayName</key><string>$TITLE</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleSupportedPlatforms</key><array><string>$PLATFORM</string></array>
  <key>CFBundleIcons</key>
  <dict>
    <key>CFBundlePrimaryIcon</key>
    <dict><key>CFBundleIconFiles</key><array><string>AppIcon60x60</string></array></dict>
  </dict>
  <key>CFBundleIcons~ipad</key>
  <dict>
    <key>CFBundlePrimaryIcon</key>
    <dict><key>CFBundleIconFiles</key><array><string>AppIcon60x60</string><string>AppIcon76x76</string></array></dict>
  </dict>
  <key>DTPlatformName</key><string>$SDK</string>
  <key>DTSDKName</key><string>$SDK$SDK_VERSION</string>
  <key>LSRequiresIPhoneOS</key><true/>
  <key>MinimumOSVersion</key><string>$IPHONEOS_DEPLOYMENT_TARGET</string>
  <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
  <key>UILaunchScreen</key><dict/>
  <key>UIRequiresFullScreen</key><true/>
  <key>UIStatusBarHidden</key><true/>
  <key>UIViewControllerBasedStatusBarAppearance</key><false/>
  <key>UISupportedInterfaceOrientations</key>
  <array>
    <string>UIInterfaceOrientationLandscapeRight</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
  </array>
  <key>UISupportedInterfaceOrientations~ipad</key>
  <array>
    <string>UIInterfaceOrientationLandscapeRight</string>
    <string>UIInterfaceOrientationLandscapeLeft</string>
  </array>
</dict>
</plist>
PLIST
plutil -lint "$APP/Info.plist" > /dev/null
printf 'APPL????' > "$APP/PkgInfo"

# Signing: ad hoc for the simulator; a real identity and profile for devices.
if [ "$DEVICE" = 0 ]; then
  codesign --force --sign - --timestamp=none "$APP"
elif [ -n "${CODESIGN_IDENTITY:-}" ] && [ -n "${PROVISIONING_PROFILE:-}" ]; then
  cp "$PROVISIONING_PROFILE" "$APP/embedded.mobileprovision"
  security cms -D -i "$PROVISIONING_PROFILE" > "$OUT/profile.plist"
  /usr/libexec/PlistBuddy -x -c 'Print :Entitlements' "$OUT/profile.plist" > "$OUT/entitlements.plist"
  codesign --force --sign "$CODESIGN_IDENTITY" --entitlements "$OUT/entitlements.plist" \
    --timestamp=none "$APP"
else
  echo "warning: not signed; set CODESIGN_IDENTITY and PROVISIONING_PROFILE to install on a device" >&2
fi
echo "Built $APP"

if [ "$RUN" = 1 ]; then
  UDID=$(pick_simulator)
  echo "Simulator: $UDID"
  xcrun simctl boot "$UDID" 2> /dev/null || true # already booted is fine
  xcrun simctl bootstatus "$UDID" -b > /dev/null
  open -a Simulator --args -CurrentDeviceUDID "$UDID" 2> /dev/null || true
  xcrun simctl install "$UDID" "$APP"
  if [ -n "${SIM_LOG:-}" ]; then
    case $SIM_LOG in /*) LOG=$SIM_LOG ;; *) LOG=$PWD/$SIM_LOG ;; esac
    : > "$LOG"
    xcrun simctl launch --stdout="$LOG" --stderr="$LOG" "$UDID" "$BUNDLE_ID"
  else
    xcrun simctl launch "$UDID" "$BUNDLE_ID"
  fi
fi
