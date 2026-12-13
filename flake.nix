{
  description = "rogd: Controlador propio, CLI y TUI en Rust (ratatui) para ASUS ROG Strix G16 (G614PR)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};

      rogd = pkgs.rustPlatform.buildRustPackage {
        pname = "rogd";
        version = "1.0.0";
        src = ./.;
        cargoLock.lockFile = ./Cargo.lock;
      };
    in
    {
      packages.${system} = {
        default = rogd;
        rogd = rogd;
      };

      apps.${system} = {
        default = {
          type = "app";
          program = "${rogd}/bin/rog-tui";
        };
        tui = {
          type = "app";
          program = "${rogd}/bin/rog-tui";
        };
      };

      nixosModules.default = { ... }: {
        imports = [ ./nix/module.nix ];
        services.rogd.package = nixpkgs.lib.mkDefault rogd;
      };

      devShells.${system}.default = pkgs.mkShell {
        packages = [ pkgs.cargo pkgs.rustc ];
      };
    };
}
