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
    environment.systemPackages = [ cfg.package ];
    environment.etc."xdg/hikari-declared.json" = lib.mkIf (common.hasDeclared cfg.settings) {
      source = common.declaredFile cfg.settings;
    };
    systemd.user.tmpfiles.rules = lib.mkIf (cfg.initialSettings != { }) [ (common.seed cfg.initialSettings) ];
    systemd.user.services.hikari = lib.mkIf cfg.systemd.enable (common.service cfg.package);
  };
}
