{
  description = "Hikari: a Wayland shell in the spirit of Nothing OS";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      variants =
        pkgs:
        let
          build =
            compositor:
            pkgs.callPackage ./nix/package.nix {
              inherit compositor;
              commit = self.rev or "";
            };
        in
        rec {
          hikari = build "niri";
          default = hikari;
          hikari-sway = build "sway";
          hikari-hyprland = build "hyprland";
          hikari-umbriel = build "umbriel";
          hikari-labwc = build "labwc";
        };
    in
    {
      packages = forAll variants;

      overlays.default = final: _: removeAttrs (variants final) [ "default" ];

      nixosModules.default = import ./nix/nixos.nix self;
      homeModules.default = import ./nix/home.nix self;
      hjemModules.default = import ./nix/hjem.nix self;

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
          ];
        };
      });

      checks = forAll (pkgs: {
        package = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        nixos-module = pkgs.testers.runNixOSTest {
          name = "hikari-nixos-module";
          nodes.machine = {
            imports = [ self.nixosModules.default ];
            programs.hikari = {
              enable = true;
              systemd.enable = true;
              settings.lang = "en";
              initialSettings.glass = 0.5;
            };
            users.users.alice = {
              isNormalUser = true;
              linger = true;
            };
          };
          testScript = ''
            machine.wait_for_unit("multi-user.target")
            machine.succeed("hikari version")
            machine.wait_until_succeeds("grep -q glass /home/alice/.config/hikari/settings.json")
            machine.succeed("su - alice -c 'hikari config get lang' | grep -q en")
            unit = machine.succeed("cat /etc/systemd/user/hikari.service")
            assert "ExecStart=" in unit and "PATH=" not in unit, unit
            machine.succeed("test -e /etc/systemd/user/graphical-session.target.wants/hikari.service")
          '';
        };
      });
    };
}
