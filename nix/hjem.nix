self:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  common = import ./common.nix self { inherit lib pkgs; };
  cfg = config.programs.hikari;
in
{
  options.programs.hikari = common.options;

  config = lib.mkIf cfg.enable {
    packages = [ cfg.package ];
    xdg.config.files."hikari-declared.json" = lib.mkIf (common.hasDeclared cfg.settings) {
      source = common.declaredFile cfg.settings;
    };
    xdg.config.files."user-tmpfiles.d/hikari.conf" = lib.mkIf (cfg.initialSettings != { }) {
      text = common.seed cfg.initialSettings + "\n";
    };
    systemd.services.hikari = lib.mkIf cfg.systemd.enable (common.service cfg.package);
  };
}
