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
  options.programs.hikari = common.options // {
    systemd.enable = lib.mkEnableOption "a user service starting hikari with graphical-session.target";
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
    xdg.configFile."hikari-declared.json" = lib.mkIf (common.hasDeclared cfg.settings) {
      source = common.declaredFile cfg.settings;
    };
    systemd.user.tmpfiles.rules = lib.mkIf (cfg.initialSettings != { }) [ (common.seed cfg.initialSettings) ];

    systemd.user.services.hikari = lib.mkIf cfg.systemd.enable {
      Unit = {
        Description = "hikari shell";
        PartOf = [ "graphical-session.target" ];
        After = [ "graphical-session.target" ];
      };
      Service = {
        ExecStart = lib.getExe cfg.package;
        Restart = "on-failure";
      };
      Install.WantedBy = [ "graphical-session.target" ];
    };
  };
}
