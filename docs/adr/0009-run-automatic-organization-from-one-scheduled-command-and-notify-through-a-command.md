# Run Automatic Organization from one scheduled command and notify through a command

## Status

Accepted

## Context

ADR 0002 makes Automatic Organization a separate permission per Workspace, granted only after a finished manual Run and withdrawn when an existing Destination is renamed or removed. ADR 0006 gives automatic Runs stricter thresholds. `docs/cli.md` sends one desktop notification after an automatic Run that opens new Questions. Something must start automatic Runs, and Temari must run the same way on Linux and macOS desktops and on headless machines whose Home Manager configuration is applied unattended, for example by comin.

An Item becomes eligible only after it has been seen for a day and left unchanged for ten minutes, so reacting to file system events within seconds would not move anything sooner. Home Manager already describes periodic user jobs for both platforms, as `services.borgmatic` and `nix.gc` do: a systemd user timer on Linux and a launchd agent on macOS.

The Structure, the Workspaces, and the permission change while Temari runs: answering a Question can add a Destination, resolving Structure Drift can rename or remove one, and the permission depends on a manual Run having finished. Home Manager's Syncthing module shows the cost of declaring such state in Nix: by default the declared folders replace those added in the GUI on every activation.

A desktop notification needs a session to deliver it. A headless Linux machine has no D-Bus session bus, and command-line programs on macOS are restricted in posting notifications themselves. The machines this project runs on already notify in different ways: `notify-send` on Linux desktops, `terminal-notifier` on macOS, and Discord webhooks from headless services.

## Decision

Automatic Runs are started by one scheduled command per user, `temari run --auto --all`, run hourly. It organizes every Workspace whose permission is granted and does nothing for the others. There is no resident daemon.

The permission is granted with `temari auto enable` and withdrawn with `temari auto disable`. `enable` refuses, with the reason, until a manual Run has finished, and while Structure Drift is unresolved. `temari status` shows whether Automatic Organization is on and, if not, why.

Workspaces, Structures, and permissions stay in the per-user SQLite database (ADR 0005). Nix declares only what is fixed for a host: the package, the schedule, the notification command, and the path of the file holding the Jev API key. The key file is read at run time and is never copied into the Nix store.

The Home Manager module declares a systemd user timer with `Persistent = true` on Linux, so a run missed while the machine was off happens once at the next start, and a launchd agent with a calendar interval on macOS.

Temari does not deliver notifications itself. After an automatic Run that opens new Questions, it runs a configured notification command with a title and a message as arguments. The Home Manager module defaults the command to `notify-send` on Linux and `terminal-notifier` on macOS; a headless machine sets its own command, such as a script that posts to a Discord webhook. A failing notification command is logged and does not fail the Run. Without a configured command, Temari only logs the message.

## Consequences

The Nix configuration never names a Workspace, so handing a folder over, answering Questions, and granting the permission need no rebuild, and activation never undoes them. Declaring the schedule does not let anyone skip the first manual Run, because the permission is not declared. Every host runs the same binary; only the notification command differs. Automatic moves happen up to an hour after an Item becomes eligible. A headless machine without a configured notification command organizes silently, and its open Questions appear in `temari status`.

## Considered Options

- A resident daemon that watches each Workspace. Rejected because the readiness rules make immediate reaction useless, and a daemon adds a process to keep alive on every host.
- One timer per Workspace declared in Nix, as the previous implementation did. Rejected because adding a Workspace would need a rebuild and the declaration would duplicate the records.
- Declare the Structure or the permission in Nix. Rejected because Temari changes them while running, and activation would replace those changes.
- Deliver notifications from Temari with a library such as `notify-rust`. Rejected because it fails without a session bus on headless Linux and is restricted for unbundled programs on macOS.
