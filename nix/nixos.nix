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
    systemd.user.tmpfiles.rules = lib.mkIf (cfg.settings != { }) [ (common.seed cfg.settings) ];
  };
}
