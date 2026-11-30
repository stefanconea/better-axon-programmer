#!/usr/bin/env bash
# Builds the Android app (an APK) without Gradle: the Rust program as a native library, the small Java activity, and the
# manifest and resources, packed and signed with aapt2, d8, zipalign and apksigner from the Android SDK.
#
#   android/build.sh            release build for 64-bit ARM phones (arm64-v8a) -> android/build/axon-programmer.apk
#   ABIS="arm64-v8a x86_64" android/build.sh     also build for the x86_64 emulator
#
# Needs: the Android SDK with an NDK, a JDK (17), rustup with the Android targets, and cargo-ndk:
#   rustup target add aarch64-linux-android x86_64-linux-android && cargo install cargo-ndk
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/.." && pwd)"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$sdk"/ndk/* | sort -V | tail -1)}"
build_tools="$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)"
platform="$sdk/platforms/android-34"
[ -d "$platform" ] || platform="$(ls -d "$sdk"/platforms/android-* | sort -V | tail -1)"
android_jar="$platform/android.jar"
abis="${ABIS:-arm64-v8a}"
min_sdk=26
out="$here/build"

# rustup's cargo first, so the Android targets installed by rustup are found (a Homebrew rustc would not see them).
export PATH="$HOME/.cargo/bin:$PATH"

rm -rf "$out"
mkdir -p "$out/classes" "$out/dex" "$out/apk"

echo "== Rust library"
target_args=()
for abi in $abis; do target_args+=(-t "$abi"); done
(cd "$root" && cargo ndk "${target_args[@]}" -P "$min_sdk" -o "$out/stage/lib" build --release -p axon-gui --lib ${FEATURES:+--features $FEATURES})

echo "== Java"
javac --release 8 -Xlint:-options -classpath "$android_jar" -d "$out/classes" "$here"/java/eu/qrobotics/axon/*.java
"$build_tools/d8" --lib "$android_jar" --min-api "$min_sdk" --output "$out/dex" $(find "$out/classes" -name '*.class')

echo "== Resources and manifest"
"$build_tools/aapt2" compile --dir "$here/res" -o "$out/res.zip"
"$build_tools/aapt2" link -o "$out/base.apk" -I "$android_jar" --manifest "$here/AndroidManifest.xml" \
    --min-sdk-version "$min_sdk" --target-sdk-version 34 --version-code 1 --version-name 0.1.0 "$out/res.zip"

echo "== Package"
cp "$out/base.apk" "$out/apk/unsigned.apk"
(cd "$out/dex" && zip -q "$out/apk/unsigned.apk" classes.dex)
(cd "$out/stage" && zip -q -r "$out/apk/unsigned.apk" lib)
"$build_tools/zipalign" -f -p 4 "$out/apk/unsigned.apk" "$out/apk/aligned.apk"

keystore="$here/debug.keystore"
if [ ! -f "$keystore" ]; then
  keytool -genkeypair -keystore "$keystore" -storepass android -keypass android -alias axon -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Axon Programmer"
fi
"$build_tools/apksigner" sign --ks "$keystore" --ks-pass pass:android --key-pass pass:android --out "$out/axon-programmer.apk" "$out/apk/aligned.apk"
echo "== Done: $out/axon-programmer.apk"
