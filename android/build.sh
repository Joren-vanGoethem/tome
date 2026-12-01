#!/usr/bin/env bash
# Builds target/android/tome.apk without Gradle: cargo (NDK clang) for the
# native library, javac + d8 for the two Java classes, aapt2 for the
# manifest and icons, then zipalign + apksigner.
#
# Needs: ANDROID_HOME (SDK with build-tools, a platform and the NDK), a JDK
# (JAVA_HOME or java on PATH), python3, and the Rust targets:
#   rustup target add aarch64-linux-android x86_64-linux-android
#
# Environment:
#   ABIS="arm64-v8a x86_64"   ABIs to include (default: arm64-v8a)
#   PROFILE=release|debug     cargo profile (default: release)
#   KEYSTORE=path             signing key (default: ~/.android/debug.keystore,
#                             created when missing)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
: "${ANDROID_HOME:?set ANDROID_HOME to your Android SDK}"
ABIS="${ABIS:-arm64-v8a}"
PROFILE="${PROFILE:-release}"
MIN_SDK=26
TARGET_SDK=34
KEYSTORE="${KEYSTORE:-$HOME/.android/debug.keystore}"

latest() { ls -d "$@" 2>/dev/null | sort -V | tail -1; }
ndk="${ANDROID_NDK_HOME:-$(latest "$ANDROID_HOME"/ndk/*)}"
build_tools="$(latest "$ANDROID_HOME"/build-tools/*)"
platform="$(latest "$ANDROID_HOME"/platforms/android-*)/android.jar"
[[ -d "$ndk" ]] || { echo "no NDK under $ANDROID_HOME/ndk" >&2; exit 1; }
[[ -f "$platform" ]] || { echo "no platform under $ANDROID_HOME/platforms" >&2; exit 1; }
if [[ -n "${JAVA_HOME:-}" ]]; then PATH="$JAVA_HOME/bin:$PATH"; fi
toolchain="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"

out="$root/target/android"
stage="$out/stage"
rm -rf "$stage"
mkdir -p "$stage/lib" "$stage/classes" "$stage/dex"

rust_target() {
    case "$1" in
        arm64-v8a) echo aarch64-linux-android ;;
        x86_64) echo x86_64-linux-android ;;
        armeabi-v7a) echo armv7-linux-androideabi ;;
        *) echo "unsupported ABI $1" >&2; exit 1 ;;
    esac
}

clang_prefix() {
    case "$1" in
        armv7-linux-androideabi) echo "armv7a-linux-androideabi$MIN_SDK" ;;
        *) echo "$1$MIN_SDK" ;;
    esac
}

build_native() {
    local abi="$1" target prefix env_target
    target="$(rust_target "$abi")"
    prefix="$(clang_prefix "$target")"
    env_target="$(echo "$target" | tr 'a-z-' 'A-Z_')"
    local flag=()
    [[ "$PROFILE" == release ]] && flag=(--release)
    env "CC_${target//-/_}=$toolchain/$prefix-clang" \
        "AR_${target//-/_}=$toolchain/llvm-ar" \
        "CARGO_TARGET_${env_target}_LINKER=$toolchain/$prefix-clang" \
        cargo build "${flag[@]}" -p tome-android --target "$target" \
        --manifest-path "$root/Cargo.toml"
    mkdir -p "$stage/lib/$abi"
    "$toolchain/llvm-strip" --strip-debug \
        -o "$stage/lib/$abi/libtome_android.so" \
        "$root/target/$target/$PROFILE/libtome_android.so"
}

build_java() {
    javac -Xlint:-options --release 11 -classpath "$platform" -d "$stage/classes" \
        "$here"/java/io/github/tome/*.java
    "$build_tools/d8" --min-api "$MIN_SDK" --lib "$platform" --output "$stage/dex" \
        $(find "$stage/classes" -name '*.class')
}

link_apk() {
    local version
    version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
    "$build_tools/aapt2" compile --dir "$here/res" -o "$stage/res.zip"
    "$build_tools/aapt2" link -o "$stage/unaligned.apk" -I "$platform" \
        --manifest "$here/AndroidManifest.xml" \
        --min-sdk-version "$MIN_SDK" --target-sdk-version "$TARGET_SDK" \
        --version-name "$version" "$stage/res.zip"
    python3 "$here/add_to_apk.py" "$stage/unaligned.apk" "$stage"
    "$build_tools/zipalign" -f -P 16 4 "$stage/unaligned.apk" "$stage/aligned.apk"
}

sign_apk() {
    if [[ ! -f "$KEYSTORE" ]]; then
        mkdir -p "$(dirname "$KEYSTORE")"
        keytool -genkeypair -keystore "$KEYSTORE" -storepass android \
            -alias androiddebugkey -keypass android -keyalg RSA -keysize 2048 \
            -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
    fi
    "$build_tools/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:android \
        --key-pass pass:android --out "$out/tome.apk" "$stage/aligned.apk"
}

for abi in $ABIS; do build_native "$abi"; done
build_java
link_apk
sign_apk
echo "Built $out/tome.apk"
