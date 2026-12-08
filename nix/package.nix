{ lib, rustPlatform, stdenv, fetchurl, autoPatchelfHook, unzip
, pkg-config, cmake, ninja, patchelf, makeWrapper, openssl, fontconfig, sqlite, zstd
, libxkbcommon, libglvnd, wayland, libx11, libxcursor, libxi, libxrandr, libxcb
, ffmpeg, coreutils, xdg-utils, wl-clipboard, xclip, releaseBinary ? null
}:

let
  manifest = builtins.fromTOML (builtins.readFile ../Cargo.toml);

  # Match the CPU runtime pinned in src/backend/files/download.rs.
  onnxruntime = stdenv.mkDerivation {
    pname = "luma-onnxruntime";
    version = "1.31.1";
    src = fetchurl {
      url = "https://files.pythonhosted.org/packages/eb/27/c6a823bac55b2977bea2027c3ec9393a2c1002cb9a09eb40354563e02730/onnxruntime-1.31.1-cp312-cp312-manylinux_2_28_x86_64.whl";
      sha256 = "1f3dea47f2f0e5117c2404cea7d21fd253ae7836a3bf167a501cdfbb2600d536";
    };
    dontUnpack = true;
    nativeBuildInputs = [ autoPatchelfHook unzip ];
    buildInputs = [ stdenv.cc.cc.lib ];
    installPhase = ''
      runHook preInstall
      mkdir -p "$out/lib"
      unzip -j "$src" 'onnxruntime/capi/libonnxruntime.so.1.31.1' -d "$out/lib"
      runHook postInstall
    '';
  };

  guiLibraries = [
    libxkbcommon libglvnd wayland libx11 libxcursor libxi libxrandr libxcb
  ];
  common = {
    pname = "luma";
    inherit (manifest.package) version;
    buildInputs = [ openssl fontconfig sqlite zstd ] ++ guiLibraries;

    postFixup = ''
      # Winit and its rendering backends dlopen these libraries.
      patchelf --add-rpath "${lib.makeLibraryPath guiLibraries}" "$out/bin/luma"
      wrapProgram "$out/bin/luma" \
        --set-default ORT_DYLIB_PATH "${onnxruntime}/lib/libonnxruntime.so.1.31.1" \
        --prefix PATH : "${lib.makeBinPath [ ffmpeg coreutils xdg-utils wl-clipboard xclip ]}"
    '';

    meta = {
      description = "Desktop launcher and local search";
      homepage = "https://github.com/sakurartro/luma";
      license = lib.licenses.gpl3Only;
      mainProgram = "luma";
      platforms = [ "x86_64-linux" ];
    };
  };
in
if releaseBinary == null then
  rustPlatform.buildRustPackage (common // {
    src = lib.fileset.toSource {
      root = ../.;
      fileset = lib.fileset.unions [
        ../Cargo.toml ../Cargo.lock ../build.rs ../LICENSE ../src ../examples
      ];
    };
    cargoLock.lockFile = ../Cargo.lock;

    nativeBuildInputs = [ pkg-config cmake ninja patchelf makeWrapper ];
    dontUseCmakeConfigure = true;
    dontUseNinjaBuild = true;
    dontUseNinjaCheck = true;
    dontUseNinjaInstall = true;

    # Match Cargo's normal build of tokenizers using the bundled Oniguruma.
    preBuild = ''
      unset RUSTONIG_SYSTEM_LIBONIG
    '';

    preCheck = ''
      export HOME="$(mktemp -d)"
      export ORT_DYLIB_PATH="${onnxruntime}/lib/libonnxruntime.so.1.31.1"
    '';
  })
else
  stdenv.mkDerivation (common // {
    nativeBuildInputs = [ patchelf makeWrapper ];
    phases = [ "installPhase" "fixupPhase" ];
    installPhase = ''
      install -Dm755 "${releaseBinary}" "$out/bin/luma"
    '';
  })
