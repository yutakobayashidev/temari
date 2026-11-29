{
  description = "Temari CLI development environment and package";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";

  outputs =
    { self, nixpkgs }:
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

      # Building the package also runs the workspace tests.
      checks = forAllSystems (system: { inherit (self.packages.${system}) temari; });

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
