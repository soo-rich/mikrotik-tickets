#!/usr/bin/env bash
# Compile le programme Rust pour chaque type de téléphone, puis fabrique l'APK.
# Il faut : rustup, Java 17 ou plus, et ANDROID_HOME avec un NDK (version 28 ou plus).
set -euo pipefail
cd "$(dirname "$0")"

ndk="${ANDROID_NDK_HOME:?indique le dossier du NDK dans ANDROID_NDK_HOME}"
outils="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
bibliotheques=app/src/main/jniLibs

compiler() { # <cible Rust> <préfixe du compilateur> <dossier Android>
  local variable=${1//-/_}
  export "CC_$variable=$outils/${2}26-clang" "AR_$variable=$outils/llvm-ar"
  export "CARGO_TARGET_${variable^^}_LINKER=$outils/${2}26-clang"
  cargo build --locked --release -p tickets-android --target "$1"
  install -Dm755 "${CARGO_TARGET_DIR:-../target}/$1/release/libtickets_android.so" "$bibliotheques/$3/libtickets_android.so"
}

compiler aarch64-linux-android aarch64-linux-android arm64-v8a
compiler armv7-linux-androideabi armv7a-linux-androideabi armeabi-v7a
compiler x86_64-linux-android x86_64-linux-android x86_64

./gradlew --no-daemon assembleRelease
echo "APK : android/app/build/outputs/apk/release/app-release.apk"
