# общее для трёх модулей: опции programs.hikari
self:
{ lib, pkgs }:
let
  inherit (lib) types mkOption;
  json = pkgs.formats.json { };

  kinds = {
    bool = types.bool;
    str = types.str;
    number = types.number;
    int = types.int;
    unsigned = types.ints.unsigned;
    strings = types.listOf types.str;
    stringMap = types.attrsOf types.str;
    boolMap = types.attrsOf types.bool;
    list = types.listOf json.type;
    attrs = types.attrsOf json.type;
    any = json.type;
  };

  # список собирает из настроек шелла тест src/nix_options.rs, руками не правится
  known = builtins.fromJSON (builtins.readFile ./options.json);

  option =
    _: o:
    mkOption {
      type = types.nullOr kinds.${o.type};
      default = null;
      description = ''
        ${o.description}

        null leaves it to the settings window. Shell default: `${builtins.toJSON o.default}`.
      '';
    };

  settingsType = types.submodule {
    # чего нет в списке, всё равно можно задать
    freeformType = json.type;
    options = lib.mapAttrs option known;
  };

  declared = lib.filterAttrs (_: v: v != null);
in
rec {
  options = {
    enable = lib.mkEnableOption "hikari, a Wayland shell";

    systemd.enable = lib.mkEnableOption "a user service starting hikari with graphical-session.target";

    package = mkOption {
      type = types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "hikari.packages.\${system}.default";
      description = "hikari package; pick the variant for your compositor.";
    };

    settings = mkOption {
      type = settingsType;
      default = { };
      example = lib.literalExpression ''
        {
          lang = "en";
          barPos = "bottom";
          barRight = [ "tray" "net" "vol" "bat" "calc" "shade" ];
          glass = 0.6;
        }
      '';
      description = ''
        Declared settings, with the same keys as ~/.config/hikari/settings.json. They always win:
        the settings window cannot change them, everything else stays editable there. Nested sets are
        merged by key, lists are replaced. A running shell picks up changes by itself.

        The values end up in the world-readable Nix store: do not put `wallhavenKey` here.
      '';
    };

    initialSettings = mkOption {
      type = json.type;
      default = { };
      description = ''
        Starting point for ~/.config/hikari/settings.json. Copied only when the file does not exist:
        after that it belongs to the shell and its settings window.
      '';
    };
  };

  # служба для NixOS и hjem: формат systemd.services у них общий, у Home Manager свой (home.nix)
  service = package: {
    description = "hikari shell";
    partOf = [ "graphical-session.target" ];
    after = [ "graphical-session.target" ];
    wantedBy = [ "graphical-session.target" ];
    # иначе PATH службы — только coreutils, и шелл не найдёт программы пользователя
    enableDefaultPath = false;
    serviceConfig = serviceConfig package;
  };

  serviceConfig = package: {
    ExecStart = lib.getExe package;
    Restart = "on-failure";
    # программы, открытые из шелла, живут в его же группе: перезапуск шелла их не закрывает
    KillMode = "process";
  };

  # файл объявленных настроек; шелл накладывает его поверх settings.json (src/config.rs)
  hasDeclared = settings: declared settings != { };
  declaredFile = settings: json.generate "hikari-declared.json" (declared settings);

  # правило tmpfiles: `C` копирует, только если файла ещё нет
  seed =
    settings:
    "C %h/.config/hikari/settings.json 0644 - - - ${json.generate "hikari-settings.json" settings}";
}
