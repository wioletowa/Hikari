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
    xdg.config.files."user-tmpfiles.d/hikari.conf" = lib.mkIf (cfg.settings != { }) {
      text = common.seed cfg.settings + "\n";
    };
  };
}
