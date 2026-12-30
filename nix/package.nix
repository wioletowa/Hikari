{
  lib,
  rustPlatform,
  pkg-config,
  makeWrapper,
  linux-pam,
  libxkbcommon,
  wayland,
  bat,
  bubblewrap,
  curl,
  ffmpeg,
  ffmpegthumbnailer,
  fontconfig,
  glib,
  grim,
  gst_all_1,
  imagemagick,
  networkmanager,
  onnxruntime,
  pipewire,
  playerctl,
  procps,
  pulseaudio,
  sqlite,
  tesseract,
  util-linux,
  wireplumber,
  wl-clipboard,
  wlsunset,
  wtype,
  xdg-user-dirs,
  xdg-utils,
  zbar,
  compositor ? "niri",
  features ? [ "full" ],
  commit ? "",
}:

assert lib.assertOneOf "compositor" compositor [
  "niri"
  "sway"
  "hyprland"
  "umbriel"
  "labwc"
];

let
  manifest = lib.importTOML ../Cargo.toml;
  buildFeatures' = features ++ lib.optional (compositor != "niri") compositor;
  weather = builtins.elem "weather" features || builtins.elem "full" features;
  gst = with gst_all_1; [
    gstreamer
    gst-plugins-base
    gst-plugins-good
    gst-plugins-bad
    gst-libav
  ];
  runtime = [
    bat
    bubblewrap
    curl
    ffmpeg
    ffmpegthumbnailer
    fontconfig
    glib
    grim
    gst_all_1.gstreamer
    imagemagick
    networkmanager
    pipewire
    playerctl
    procps
    pulseaudio
    sqlite
    tesseract
    util-linux
    wireplumber
    wl-clipboard
    wlsunset
    wtype
    xdg-user-dirs
    xdg-utils
    zbar
  ];
in
rustPlatform.buildRustPackage {
  pname = "hikari";
  inherit (manifest.package) version;

  src = lib.cleanSource ../.;
  cargoLock.lockFile = ../Cargo.lock;
  buildFeatures = buildFeatures';
  env.HIKARI_COMMIT = commit;

  nativeBuildInputs = [
    pkg-config
    makeWrapper
  ];
  buildInputs = [
    linux-pam
    libxkbcommon
    wayland
  ];

  # тестам нужны шрифты и окружение
  doCheck = false;

  # бинарник лежит в libexec под своим именем: шелл узнаёт свои процессы по имени `hikari`,
  # а wrapProgram переименовал бы его в .hikari-wrapped
  postInstall = ''
    install -Dm644 assets/hikari.desktop $out/share/applications/hikari.desktop
    install -Dm644 assets/hikari.svg $out/share/icons/hicolor/scalable/apps/hikari.svg

    mkdir -p $out/libexec/hikari
    mv $out/bin/hikari $out/libexec/hikari/hikari
    makeWrapper $out/libexec/hikari/hikari $out/bin/hikari \
      --suffix PATH : ${lib.makeBinPath runtime} \
      --suffix GST_PLUGIN_SYSTEM_PATH_1_0 : ${lib.makeSearchPathOutput "lib" "lib/gstreamer-1.0" gst} \
      ${lib.optionalString weather "--set-default ORT_DYLIB_PATH ${onnxruntime}/lib/libonnxruntime.so"}
  '';

  meta = {
    description = manifest.package.description;
    homepage = "https://github.com/wioletowa/Hikari";
    license = lib.licenses.mit;
    mainProgram = "hikari";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
    ];
  };
}
