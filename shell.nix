{ pkgs ? import <nixpkgs> {} }:
let
  # egui/winit dlopen these at runtime
  runtimeLibs = with pkgs; [ wayland libxkbcommon libGL vulkan-loader libx11 libxcursor libxi libxrandr pipewire dbus alsa-lib ];
in pkgs.mkShell {
  nativeBuildInputs = with pkgs; [ cargo rustc pkg-config clang rustPlatform.bindgenHook ];
  buildInputs = with pkgs; [ pipewire dbus alsa-lib ffmpeg.dev ] ++ runtimeLibs;
  packages = [ pkgs.ffmpeg ];
  LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
  # bake dlopen libs into the binary so it runs outside nix-shell (app writes its own .desktop pointing at it)
  shellHook = ''export NIX_LDFLAGS="$NIX_LDFLAGS -rpath ${pkgs.lib.makeLibraryPath runtimeLibs}"'';
}
