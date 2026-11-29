{
  description = "Temari CLI development environment and package";
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
    home-manager = {
      url = "github:nix-community/home-manager/release-26.05";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      home-manager,
    }:
    let
      forAllSystems = nixpkgs.lib.genAttrs [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-darwin"
        "x86_64-linux"
      ];
    in
    {
      overlays.default = final: _: {
        temari = final.callPackage ./nix/package.nix { };
      };

      packages = forAllSystems (
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = [ self.overlays.default ];
            # The license is still to be decided, so the package is marked unfree.
            config.allowUnfreePredicate = pkg: nixpkgs.lib.getName pkg == "temari";
          };
        in
        {
          inherit (pkgs) temari;
          default = pkgs.temari;
        }
      );

      # `services.temari`: scheduled automatic Runs (ADR 0009).
      homeManagerModules.default =
        { lib, pkgs, ... }:
        {
          imports = [ ./nix/home-manager.nix ];
          services.temari.package = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system}.temari;
        };

      checks = forAllSystems (system: {
        # Building the package also runs the workspace tests.
        inherit (self.packages.${system}) temari;
        home-manager = import ./nix/tests/home-manager.nix {
          inherit
            self
            nixpkgs
            home-manager
            system
            ;
        };
      });

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              cargo
              clippy
              rustc
              rustfmt
            ];
          };
        }
      );

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt-tree);
    };
}
