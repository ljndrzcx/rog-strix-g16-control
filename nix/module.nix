{ config, lib, pkgs, ... }:

let
  cfg = config.services.rogd;
  sleepTargets = [ "suspend.target" "hibernate.target" "hybrid-sleep.target" "suspend-then-hibernate.target" ];
  # toJSON escapes quotes and backslashes: a command containing `"` no longer breaks the TOML.
  formatList = xs: "[${lib.concatMapStringsSep ", " toString xs}]";
  # toJSON yields strings and string lists that are valid TOML.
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
  configFile = pkgs.writeText "rogd-config.toml" (''
    socket_path = "/run/rogd.sock"
    socket_group = ${builtins.toJSON cfg.socketGroup}
    state_path = "/var/lib/rogd/state.json"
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
  options.services.rogd = {
    enable = lib.mkEnableOption "the lightweight rogd daemon and rogctl CLI for the ASUS ROG Strix G16 G614PR";

    package = lib.mkOption {
      type = lib.types.package;
      description = "Package providing rogd, rogctl and rog-tui.";
    };

    socketGroup = lib.mkOption {
      type = lib.types.str;
      default = "wheel";
      description = "POSIX group with 0660 access to /run/rogd.sock.";
    };

    acProfile = lib.mkOption {
      type = lib.types.enum [ "quiet" "balanced" "performance" ];
      default = "performance";
      description = "ACPI profile when the charger is plugged in.";
    };

    batteryProfile = lib.mkOption {
      type = lib.types.enum [ "quiet" "balanced" "performance" ];
      default = "quiet";
      description = "ACPI profile when running on battery.";
    };

    chargeLimit = lib.mkOption {
      type = lib.types.ints.between 40 100;
      default = 80;
      description = "Maximum battery charge limit (%).";
    };

    remapCopilotToRightCtrl = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Remap the Copilot key (LSuper+LShift+F23) to Right Ctrl via uinput.";
    };

    m4Keycodes = lib.mkOption {
      type = lib.types.listOf lib.types.int;
      default = [ 203 186 ];
      description = "evdev keycodes associated with the M4 key.";
    };

    m5Keycodes = lib.mkOption {
      type = lib.types.listOf lib.types.int;
      default = [ 202 148 ];
      description = "evdev keycodes associated with the M5 key.";
    };

    m4Action = lib.mkOption {
      type = lib.types.str;
      default = "cycle_profile";
      description = "Action when M4 is pressed (cycle_profile, cycle_brightness, none or a command).";
    };

    m5Action = lib.mkOption {
      type = lib.types.str;
      default = "cycle_brightness";
      description = "Action when M5 is pressed (cycle_profile, cycle_brightness, none or a command).";
    };

    initialAuraColor = lib.mkOption {
      type = lib.types.str;
      default = "";
      description = "Initial RGB hex color (e.g. 'ff0033'); empty to leave it untouched at startup.";
    };

    initialAuraMode = lib.mkOption {
      type = lib.types.enum [ "static" "breathe" "cycle" "wave" "pulse" ];
      default = "static";
      description = "Initial Aura mode.";
    };

    initialKeyboardBrightness = lib.mkOption {
      type = lib.types.ints.between 0 3;
      default = 2;
      description = "Initial keyboard brightness (0..3) via HID 0x5a.";
    };

    rules = lib.mkOption {
      default = [ ];
      description = ''
        Automatic profiles ([[rule]] blocks). Conditions are combined with AND; the last matching
        rule wins and its actions are applied once, when it activates. The daemon does not start if any rule is invalid.
      '';
      example = [
        { name = "juego"; process = [ "steam" ]; actions = [ "profile set performance" ]; }
        { name = "calor"; cpuTempAbove = 95; actions = [ "profile set quiet" ]; }
      ];
      type = lib.types.listOf (lib.types.submodule {
        options = {
          name = lib.mkOption {
            type = lib.types.strMatching "[a-z0-9_-]+";
            description = "Rule name (a-z, 0-9, _ and -).";
          };
          ac = lib.mkOption {
            type = lib.types.nullOr lib.types.bool;
            default = null;
            description = "Condition: charger plugged in (true) or on battery (false).";
          };
          process = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [ ];
            description = "Condition: any of these processes is running (exact name from /proc/<pid>/comm, max 15 characters).";
          };
          cpuTempAbove = lib.mkOption {
            type = lib.types.nullOr (lib.types.ints.between 0 255);
            default = null;
            description = "Condition: CPU temperature (°C) with hysteresis.";
          };
          hysteresis = lib.mkOption {
            type = lib.types.ints.between 0 255;
            default = 5;
            description = "Degrees below cpuTempAbove at which the rule deactivates.";
          };
          actions = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            description = "Protocol commands (e.g. \"profile set performance\"); never shell.";
          };
        };
      });
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];

    # uinput is needed to re-emit Right Ctrl when remapCopilotToRightCtrl = true
    boot.kernelModules = lib.mkIf cfg.remapCopilotToRightCtrl [ "uinput" ];

    systemd.services.rogd = {
      description = "ASUS ROG Strix G16 (G614PR) Control Daemon";
      wantedBy = [ "multi-user.target" ];
      after = [ "systemd-udevd.service" ];
      conflicts = [ "asusd.service" ];
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/rogd --config ${configFile}";
        StateDirectory = "rogd";
        Restart = "on-failure";
        RestartSec = 2;

        # Same settings as dist/rogd.service. No ProtectKernelTunables, PrivateDevices or
        # DevicePolicy=closed: the daemon writes to /sys (asus-armoury, hwmon, power_supply) and /dev (hidraw, uinput, input).
        # m4Action/m5Action commands run with `sh -c` inherit this sandbox (no writes outside ReadWritePaths or $HOME).
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        ProtectHome = "read-only";
        PrivateTmp = true;
        ReadWritePaths = [ "/var/lib/rogd" "/run" ];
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

    systemd.services.rogd-resume = {
      description = "Restore ROG G614PR RGB, charge limit and custom fan curves after suspend";
      # post-resume.target does not exist in systemd: a oneshot with "WantedBy+After" on each
      # sleep target is the standard pattern to run right on wake-up.
      after = sleepTargets ++ [ "rogd.service" ];
      wantedBy = sleepTargets;
      serviceConfig = {
        Type = "oneshot";
        ExecStart = "${cfg.package}/bin/rogctl restore";
        # After leaving s2idle the HID device can take a while to reappear: retry instead of failing.
        Restart = "on-failure";
        RestartSec = 2;
      };
    };
  };
}
