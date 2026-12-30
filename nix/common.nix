# общее для трёх модулей: опции programs.hikari
self:
{ lib, pkgs }:
let
  json = pkgs.formats.json { };
in
{
  options = {
    enable = lib.mkEnableOption "hikari, a Wayland shell";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "hikari.packages.\${system}.default";
      description = "hikari package; pick the variant for your compositor.";
    };

    settings = lib.mkOption {
      type = json.type;
      default = { };
      description = ''
        Initial ~/.config/hikari/settings.json. Copied only when the file does not exist:
        after that the shell owns it and writes it from its settings window.
      '';
    };
  };

  # правило tmpfiles: `C` копирует, только если файла ещё нет
  seed =
    settings:
    "C %h/.config/hikari/settings.json 0644 - - - ${json.generate "hikari-settings.json" settings}";
}
