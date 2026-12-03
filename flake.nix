{
  description = "rog-g614: Controlador propio, CLI y TUI en Rust (ratatui) para ASUS ROG Strix G16 (G614PR)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};

      rog-g614 = pkgs.rustPlatform.buildRustPackage {
        pname = "rog-g614";
        version = "0.2.0";
        src = ./.;
        cargoLock.lockFile = ./Cargo.lock;
      };
    in
    {
      packages.${system} = {
        default = rog-g614;
        rog-g614 = rog-g614;
      };

      apps.${system} = {
        default = {
          type = "app";
          program = "${rog-g614}/bin/rog-tui";
        };
        tui = {
          type = "app";
          program = "${rog-g614}/bin/rog-tui";
        };
      };

      nixosModules.default = { ... }: {
        imports = [ ./nix/module.nix ];
        services.rog-g614.package = nixpkgs.lib.mkDefault rog-g614;
      };

      devShells.${system}.default = pkgs.mkShell {
        packages = [ pkgs.cargo pkgs.rustc ];
      };
    };
}
