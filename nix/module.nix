{ config, lib, pkgs, ... }:

let
  cfg = config.services.rog-g614;
  sleepTargets = [ "suspend.target" "hibernate.target" "hybrid-sleep.target" "suspend-then-hibernate.target" ];
  # toJSON escapa comillas y barras: un comando con `"` ya no rompe el TOML.
  formatList = xs: "[${lib.concatMapStringsSep ", " toString xs}]";
  # toJSON da cadenas y listas de cadenas válidas en TOML.
  renderRule = r: ''

    [[rule]]
    name = ${builtins.toJSON r.name}
  '' + lib.optionalString (r.ac != null) ''
    ac = ${lib.boolToString r.ac}
  '' + lib.optionalString (r.process != [ ]) ''
    process = ${builtins.toJSON r.process}
  '' + lib.optionalString (r.cpuTempAbove != null) ''
    cpu_temp_above = ${toString r.cpuTempAbove}
    hysteresis = ${toString r.hysteresis}
  '' + ''
    actions = ${builtins.toJSON r.actions}
  '';
  configFile = pkgs.writeText "rog-g614-config.toml" (''
    socket_path = "/run/rogd.sock"
    socket_group = ${builtins.toJSON cfg.socketGroup}
    state_path = "/var/lib/rog-g614/state.json"
    ac_profile = "${cfg.acProfile}"
    bat_profile = "${cfg.batteryProfile}"
    charge_limit = ${toString cfg.chargeLimit}
    remap_copilot_to_rctrl = ${lib.boolToString cfg.remapCopilotToRightCtrl}
    m4_keycodes = ${formatList cfg.m4Keycodes}
    m5_keycodes = ${formatList cfg.m5Keycodes}
    m4_action = ${builtins.toJSON cfg.m4Action}
    m5_action = ${builtins.toJSON cfg.m5Action}
    initial_aura_color = ${builtins.toJSON cfg.initialAuraColor}
    initial_aura_mode = "${cfg.initialAuraMode}"
    initial_kbd_brightness = ${toString cfg.initialKeyboardBrightness}
  '' + lib.concatMapStrings renderRule cfg.rules);
in
{
  options.services.rog-g614 = {
    enable = lib.mkEnableOption "Demonio ligero rogd y CLI rogctl para ASUS ROG Strix G16 G614PR";

    package = lib.mkOption {
      type = lib.types.package;
      description = "Paquete que provee rogd, rogctl y rog-tui.";
    };

    socketGroup = lib.mkOption {
      type = lib.types.str;
      default = "wheel";
      description = "Grupo POSIX con acceso 0660 a /run/rogd.sock.";
    };

    acProfile = lib.mkOption {
      type = lib.types.enum [ "quiet" "balanced" "performance" ];
      default = "performance";
      description = "Perfil ACPI cuando el cargador está conectado.";
    };

    batteryProfile = lib.mkOption {
      type = lib.types.enum [ "quiet" "balanced" "performance" ];
      default = "quiet";
      description = "Perfil ACPI cuando funciona con batería.";
    };

    chargeLimit = lib.mkOption {
      type = lib.types.ints.between 40 100;
      default = 80;
      description = "Límite máximo de carga de la batería (%).";
    };

    remapCopilotToRightCtrl = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Remapear la tecla Copilot (LSuper+LShift+F23) a Right Ctrl vía uinput.";
    };

    m4Keycodes = lib.mkOption {
      type = lib.types.listOf lib.types.int;
      default = [ 203 186 ];
      description = "Keycodes evdev asociados a la tecla M4.";
    };

    m5Keycodes = lib.mkOption {
      type = lib.types.listOf lib.types.int;
      default = [ 202 148 ];
      description = "Keycodes evdev asociados a la tecla M5.";
    };

    m4Action = lib.mkOption {
      type = lib.types.str;
      default = "cycle_profile";
      description = "Acción al pulsar M4 (cycle_profile, cycle_brightness, none o comando).";
    };

    m5Action = lib.mkOption {
      type = lib.types.str;
      default = "cycle_brightness";
      description = "Acción al pulsar M5 (cycle_profile, cycle_brightness, none o comando).";
    };

    initialAuraColor = lib.mkOption {
      type = lib.types.str;
      default = "";
      description = "Color RGB hex inicial (ej. 'ff0033'), vacío para no modificar al arranque.";
    };

    initialAuraMode = lib.mkOption {
      type = lib.types.enum [ "static" "breathe" "cycle" "wave" "pulse" ];
      default = "static";
      description = "Modo Aura inicial.";
    };

    initialKeyboardBrightness = lib.mkOption {
      type = lib.types.ints.between 0 3;
      default = 2;
      description = "Brillo inicial del teclado (0..3) vía HID 0x5a.";
    };

    rules = lib.mkOption {
      default = [ ];
      description = ''
        Perfiles automáticos (bloques [[rule]]). Condiciones con AND; gana la última regla que
        coincide y sus acciones se aplican una vez al activarse. El daemon no arranca si alguna es inválida.
      '';
      example = [
        { name = "juego"; process = [ "steam" ]; actions = [ "profile set performance" ]; }
        { name = "calor"; cpuTempAbove = 95; actions = [ "profile set quiet" ]; }
      ];
      type = lib.types.listOf (lib.types.submodule {
        options = {
          name = lib.mkOption {
            type = lib.types.strMatching "[a-z0-9_-]+";
            description = "Nombre de la regla (a-z, 0-9, _ y -).";
          };
          ac = lib.mkOption {
            type = lib.types.nullOr lib.types.bool;
            default = null;
            description = "Condición: cargador conectado (true) o en batería (false).";
          };
          process = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "Condición: corre alguno de estos procesos (nombre exacto de /proc/<pid>/comm, máx. 15 caracteres).";
          };
          cpuTempAbove = lib.mkOption {
            type = lib.types.nullOr (lib.types.ints.between 0 255);
            default = null;
            description = "Condición: temperatura de CPU (°C) con histéresis.";
          };
          hysteresis = lib.mkOption {
            type = lib.types.ints.between 0 255;
            default = 5;
            description = "Grados bajo cpuTempAbove para desactivar la regla.";
          };
          actions = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            description = "Comandos del protocolo (p. ej. \"profile set performance\"); nunca shell.";
          };
        };
      });
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];

    # uinput es necesario para reemitir Right Ctrl cuando remapCopilotToRightCtrl = true
    boot.kernelModules = lib.mkIf cfg.remapCopilotToRightCtrl [ "uinput" ];

    systemd.services.rogd = {
      description = "ASUS ROG Strix G16 (G614PR) Control Daemon";
      # Nombre anterior al renombrado: `systemctl status rog-g614d` sigue funcionando. Retirar en la versión siguiente.
      aliases = [ "rog-g614d.service" ];
      wantedBy = [ "multi-user.target" ];
      after = [ "systemd-udevd.service" ];
      conflicts = [ "asusd.service" ];
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/rogd --config ${configFile}";
        StateDirectory = "rog-g614";
        Restart = "on-failure";
        RestartSec = 2;

        # Mismos ajustes que dist/rogd.service. Sin ProtectKernelTunables, PrivateDevices ni
        # DevicePolicy=closed: el daemon escribe en /sys (asus-armoury, hwmon, power_supply) y en /dev (hidraw, uinput, input).
        # Las acciones m4Action/m5Action con `sh -c` heredan este sandbox (sin escritura fuera de ReadWritePaths ni $HOME).
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = "read-only";
        PrivateTmp = true;
        ReadWritePaths = [ "/var/lib/rog-g614" "/run" ];
        RestrictAddressFamilies = [ "AF_UNIX" "AF_NETLINK" ];
        SystemCallFilter = [ "@system-service" ];
        SystemCallArchitectures = "native";
        LockPersonality = true;
        RestrictRealtime = true;
        RestrictSUIDSGID = true;
        RestrictNamespaces = true;
        ProtectControlGroups = true;
        MemoryDenyWriteExecute = true;
      };
    };

    systemd.services.rog-g614-resume = {
      description = "Restore ROG G614PR RGB, charge limit and custom fan curves after suspend";
      # post-resume.target no existe en systemd: un oneshot "WantedBy+After" de cada
      # target de suspensión es el patrón estándar para correr justo al despertar.
      after = sleepTargets ++ [ "rogd.service" ];
      wantedBy = sleepTargets;
      serviceConfig = {
        Type = "oneshot";
        ExecStart = "${cfg.package}/bin/rogctl restore";
        # Al salir de s2idle el HID puede tardar en reaparecer: reintenta en vez de fallar.
        Restart = "on-failure";
        RestartSec = 2;
      };
    };
  };
}
