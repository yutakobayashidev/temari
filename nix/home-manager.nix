# Starts automatic Runs on a schedule (ADR 0009). Workspaces, Structures, and
# the permission for Automatic Organization stay in Temari's records; grant it
# per Workspace with `temari auto enable`.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.temari;
  inherit (pkgs.stdenv.hostPlatform) isDarwin isLinux;

  # terminal-notifier takes flags rather than positional arguments.
  terminalNotifier = pkgs.writeShellScript "temari-terminal-notifier" ''
    exec ${lib.getExe pkgs.terminal-notifier} -title "$1" -message "$2"
  '';

  runner = pkgs.writeShellScript "temari-auto" ''
    ${lib.optionalString (cfg.notifyCommand != null) ''
      export TEMARI_NOTIFY_COMMAND=${lib.escapeShellArg cfg.notifyCommand}
    ''}
    ${lib.optionalString (cfg.jevKeyFile != null) ''
      export TEMARI_JEV_KEY_FILE=${lib.escapeShellArg cfg.jevKeyFile}
    ''}
    exec ${lib.getExe cfg.package} run --auto --all
  '';
in
{
  options.services.temari = {
    enable = lib.mkEnableOption "automatic Runs of Temari for every Workspace whose permission is granted";

    package = lib.mkOption {
      type = lib.types.package;
      description = "The Temari package to run.";
    };

    frequency = lib.mkOption {
      type = lib.types.singleLineStr;
      default = "hourly";
      example = "*:0/30";
      description = ''
        How often to start `temari run --auto --all`.

        On Linux this is a string as defined by {manpage}`systemd.time(7)`.

        ${lib.hm.darwin.intervalDocumentation}
      '';
    };

    notifyCommand = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = if isDarwin then "${terminalNotifier}" else "${lib.getExe' pkgs.libnotify "notify-send"}";
      defaultText = lib.literalMD "`notify-send` on Linux, `terminal-notifier` on macOS";
      example = lib.literalExpression ''"''${pkgs.writeShellScript "notify-discord" "..."}"'';
      description = ''
        The command run after an automatic Run that opens new Questions, with
        the title and the message appended as two arguments. It runs through
        `sh`, so it may include its own arguments. A failing command is
        logged and does not fail the Run. With `null`, Temari only logs the
        message.
      '';
    };

    jevKeyFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "/run/agenix/jev-api-key";
      description = ''
        Absolute path of the file holding the Jev API key. It is read when
        the automatic Run starts and is never copied into the Nix store.
      '';
    };
  };

  config = lib.mkIf cfg.enable (
    lib.mkMerge [
      {
        assertions = [ (lib.hm.darwin.assertInterval "services.temari.frequency" cfg.frequency pkgs) ];
      }

      (lib.mkIf isLinux {
        systemd.user.services.temari = {
          Unit.Description = "Temari automatic Runs";
          Service = {
            Type = "oneshot";
            ExecStart = "${runner}";
          };
        };
        systemd.user.timers.temari = {
          Unit.Description = "Temari automatic Runs";
          Timer = {
            OnCalendar = cfg.frequency;
            # A Run missed while the machine was off happens once at the next start.
            Persistent = true;
            Unit = "temari.service";
          };
          Install.WantedBy = [ "timers.target" ];
        };
      })

      (lib.mkIf isDarwin {
        launchd.agents.temari = {
          enable = true;
          config = {
            ProgramArguments = [ "${runner}" ];
            StartCalendarInterval = lib.hm.darwin.mkCalendarInterval cfg.frequency;
            ProcessType = "Background";
            StandardOutPath = "${config.home.homeDirectory}/Library/Logs/temari.log";
            StandardErrorPath = "${config.home.homeDirectory}/Library/Logs/temari.log";
          };
        };
      })
    ]
  );
}
