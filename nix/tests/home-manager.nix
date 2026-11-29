# Evaluates the Home Manager module for Linux and macOS, whatever the host is,
# and checks the runner script of the host's own platform.
{
  self,
  nixpkgs,
  home-manager,
  system,
}:

let
  inherit (nixpkgs) lib;
  pkgs = nixpkgs.legacyPackages.${system};

  home =
    hostSystem: settings:
    (home-manager.lib.homeManagerConfiguration {
      pkgs = nixpkgs.legacyPackages.${hostSystem};
      modules = [
        self.homeManagerModules.default
        {
          home.username = "alice";
          home.homeDirectory = if lib.hasSuffix "darwin" hostSystem then "/Users/alice" else "/home/alice";
          home.stateVersion = "26.05";
          services.temari = {
            enable = true;
            jevKeyFile = "/run/secrets/jev key";
          }
          // settings;
        }
      ];
    }).config;

  # Evaluating the activation package also checks the module's assertions.
  evaluates = config: (builtins.tryEval config.home.activationPackage.drvPath).success;

  linux = home "x86_64-linux" { };
  darwin = home "aarch64-darwin" { };

  timer = linux.systemd.user.timers.temari;
  agent = darwin.launchd.agents.temari;

  checks = {
    "the Linux configuration evaluates" = evaluates linux;
    "the timer runs hourly by default" = timer.Timer.OnCalendar == "hourly";
    "a missed Linux run happens at the next start" = timer.Timer.Persistent;
    "the timer is started with the session" = timer.Install.WantedBy == [ "timers.target" ];
    "Linux notifies with notify-send" =
      lib.hasSuffix "/bin/notify-send" linux.services.temari.notifyCommand;
    "Linux has no launchd agent" = !(linux.launchd.agents ? temari);

    "the macOS configuration evaluates" = evaluates darwin;
    "the agent runs hourly by default" =
      map (lib.filterAttrs (_: v: v != null)) agent.config.StartCalendarInterval == [ { Minute = 0; } ];
    "macOS notifies with terminal-notifier" =
      lib.hasSuffix "temari-terminal-notifier" darwin.services.temari.notifyCommand;
    "macOS has no systemd timer" = !(darwin.systemd.user.timers ? temari);
    "a frequency launchd cannot express is refused on macOS" =
      !evaluates (home "aarch64-darwin" { frequency = "*:0/30"; });
    "the same frequency is accepted on Linux" = evaluates (
      home "x86_64-linux" { frequency = "*:0/30"; }
    );
  };

  failed = lib.attrNames (lib.filterAttrs (_: ok: !ok) checks);

  runner =
    if pkgs.stdenv.hostPlatform.isDarwin then
      lib.head (home system { }).launchd.agents.temari.config.ProgramArguments
    else
      lib.head (lib.toList (home system { }).systemd.user.services.temari.Service.ExecStart);
  silent = home system { notifyCommand = null; };
  silentRunner =
    if pkgs.stdenv.hostPlatform.isDarwin then
      lib.head silent.launchd.agents.temari.config.ProgramArguments
    else
      lib.head (lib.toList silent.systemd.user.services.temari.Service.ExecStart);
in
assert lib.assertMsg (
  failed == [ ]
) "Home Manager module checks failed: ${lib.concatStringsSep "; " failed}";
pkgs.runCommand "temari-home-manager-module" { } ''
  grep -F "run --auto --all" ${runner}
  grep -F "export TEMARI_JEV_KEY_FILE='/run/secrets/jev key'" ${runner}
  grep -F "export TEMARI_NOTIFY_COMMAND=" ${runner}
  if grep -F TEMARI_NOTIFY_COMMAND ${silentRunner}; then
    echo "notifyCommand = null must leave the command unset" >&2
    exit 1
  fi
  touch $out
''
