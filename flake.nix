{
  description = "rog-g614: Controlador propio, CLI y GUI Qt6 para ASUS ROG Strix G16 (G614PR)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};

      rog-g614 = pkgs.stdenv.mkDerivation {
        pname = "rog-g614";
        version = "0.1.0";
        src = ./.;
        nativeBuildInputs = [ pkgs.cargo pkgs.rustc ];
        buildPhase = ''
          cargo build --release --offline
        '';
        installPhase = ''
          mkdir -p $out/bin
          cp target/release/rog-g614d target/release/rogctl $out/bin/
        '';
      };

      pythonQt = pkgs.python3.withPackages (ps: [ ps.pyqt6 ]);

      rog-g614-gui = pkgs.stdenv.mkDerivation {
        pname = "rog-g614-gui";
        version = "0.1.0";
        src = ./gui;
        nativeBuildInputs = [ pkgs.qt6.wrapQtAppsHook ];
        buildInputs = [ pkgs.qt6.qtwayland ];
        dontWrapQtApps = true;
        installPhase = ''
          mkdir -p $out/bin $out/share/applications
          cat > $out/bin/rog-gui <<EOF
          #!${pythonQt}/bin/python3
          EOF
          tail -n +2 $src/rog_gui.py >> $out/bin/rog-gui
          chmod +x $out/bin/rog-gui
          wrapQtApp $out/bin/rog-gui

          cat > $out/share/applications/rog-g614-gui.desktop <<EOF
          [Desktop Entry]
          Type=Application
          Name=ROG G614 Control
          Comment=Control de perfiles, ventiladores, potencia y Aura RGB para ASUS ROG Strix G16 G614PR
          Exec=$out/bin/rog-gui
          Icon=preferences-system-power
          Categories=System;Settings;HardwareSettings;
          Terminal=false
          EOF
        '';
      };
    in
    {
      packages.${system} = {
        default = rog-g614;
        rog-g614 = rog-g614;
        rog-gui = rog-g614-gui;
      };

      apps.${system}.gui = {
        type = "app";
        program = "${rog-g614-gui}/bin/rog-gui";
      };

      nixosModules.default = { ... }: {
        imports = [ ./nix/module.nix ];
        services.rog-g614.package = nixpkgs.lib.mkDefault rog-g614;
        services.rog-g614.guiPackage = nixpkgs.lib.mkDefault rog-g614-gui;
      };

      devShells.${system}.default = pkgs.mkShell {
        packages = [ pkgs.cargo pkgs.rustc pythonQt pkgs.qt6.qtwayland ];
      };
    };
}
