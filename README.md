# cputemp

CPU temperature, power, fans and the speed of every core on MSI motherboards: in the Windows tray and in WSL.

| Small window | History |
|---|---|
| ![Small window](docs/popup.png) | ![History](docs/history.png) |

*Pictures with made-up data.*

## Why

MSI Center is painfully slow and a nightmare to use. I just wanted something super simple and quick to keep an eye on my PC while it does heavy work in virtual machines (WSL and QEMU).

WSL cannot read the CPU's temperature sensor itself, because Hyper-V hides it. So cputemp takes the numbers that MSI Center's engine already has on Windows, and shows them without its slow window. It adds no kernel driver and opens no network port.

## Does it work on my computer?

It has been tested on **one** computer:

| | |
|---|---|
| CPU | Intel Core i7-13700K (8 P-cores, 8 E-cores) |
| Motherboard | MSI PRO Z790-A WIFI DDR4 (MS-7E07) |
| Windows | Windows 11, with MSI Center |
| WSL | WSL2 with Debian |

**MSI Center must be installed**, since its engine (`CC_Engine_x64`) does the measuring. Other MSI boards may work, but nobody has tried. The way MSI Center shares its numbers is not documented, so an update of it can break cputemp. Whether its engine goes on measuring when MSI Center's own window and tray program are fully closed has not been tested.

## What it does

- **Tray icon**: the temperature, over a bar that is green, orange from 75 °C or red from 90 °C. You get a notification when the CPU has been at 95 °C or more for 30 seconds.
- **Small window** (click the icon): the last 5 minutes, power, fans, and each core. Drag it where you like.
- **Menu** (right-click the icon or the small window): History, Show on top, Opacity, Boost case fans, Start with Windows.
- **History**: graphs of the last 5 minutes, hour, day or week. Click a name to hide its line. "Save CSV" saves everything in the chosen range for a spreadsheet.
- **WSL command**:

```
cputemp          once
cputemp -w [s]   again every s seconds (2), until Ctrl-C
cputemp -n       only the number, for scripts
```

Exit code: 0 fine, 1 the CPU is at 90 °C or more, 2 cannot be read. A reading older than 10 seconds is never shown as new.

## Install

There are no ready-made programs yet. You build both in WSL.

**1. Build (WSL).** You need [rustup](https://rustup.rs) and, on Debian or Ubuntu:

```
sudo apt install gcc-mingw-w64-x86-64
rustup target add x86_64-unknown-linux-musl x86_64-pc-windows-gnu
tools/build.sh
```

This runs the tests and puts everything in `dist/`.

**2. Windows part.** Copy `cputemp.exe`, `install.ps1` and `uninstall.ps1` from `dist/` to a folder on Windows. Open PowerShell as administrator in that folder:

```
powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1
```

Your own Windows account must be an administrator. Run it again to update; the history is kept.

**3. WSL part.**

```
install -Dm755 dist/cputemp ~/.local/bin/cputemp
```

**Remove it**: switch "Boost case fans" and "Start with Windows" off, wait half a minute, then run `uninstall.ps1` in the same way. It deletes the history too.

## Boost case fans

This sets the fans on **SYS_FAN2 and SYS_FAN3** to 100 % through MSI Center, and puts their own curves back when you switch it off. On the computer above it made the CPU about 1 °C cooler at 165 W, so do not expect much.

- It is off after every logon and every update.
- It is only offered when MSI Center calls these fans "SYS Fan 2" and "SYS Fan 3" and gives each a curve with four points, as on the board above. It does not start when they have a fixed speed.
- It switches off MSI Center's own lock on the fans until its engine or Windows starts again.
- MSI Center says "Success" even when it ignores a command. So cputemp looks at the fans' real speed, and goes back to the curves if Boost does not work.

It is the only thing that changes anything on your computer's hardware. If you do not use it, cputemp only reads.

## How it works

```
MSI Center -> cputemp.exe reader (administrator) -> C:\ProgramData\cputemp
                                                      |-> cputemp.exe tray (normal user)
                                                      '-> cputemp (WSL)
```

Only an administrator may read MSI Center's numbers. So a small reader runs as the scheduled task "cputemp reader", and writes files that everybody can read but only administrators can change. The tray and the WSL command have no special rights. A week of history takes about 7 MB.

On the computer above, both Windows processes together used about 0.6 % of one core and 35 MB of memory.

More about the files, the fan commands and the safety rules: [docs/design.md](docs/design.md).

## How it was made

Nothing about how MSI Center shares its numbers is documented, so it had to be found out:

1. **Finding the source.** [REA](https://rea.tools), which lets a coding agent use reverse-engineering tools, was used with [Ghidra](https://github.com/NationalSecurityAgency/ghidra) to look inside MSI Center's engine. Together with its decompiled .NET libraries, that showed the shared memory with all the readings in it. No driver of our own was needed.
2. **Finding the fan commands.** The disassembled engine showed the command pipe, the commands for the fans, and why they did nothing at first: a "fan lock" that is only read from the registry when the engine starts, and one command that opens it.
3. **Not trusting the answer.** The engine said "Success" while the fans did not move. So every fan command was tried for real, with the old curves saved and the speed watched. Boost was built only after a 10-minute test had shown that it helps at all.
4. **Building it.** It is written in Rust, together with [Claude Code](https://claude.com/claude-code).

What was learned about MSI Center is in [docs/design.md](docs/design.md), in case you want to build something of your own.

## Contributing

Reports from other MSI boards and CPUs are very welcome. Please say which board, CPU and version of MSI Center you have. `cputemp.exe once`, run as administrator, prints one reading.

`cargo test` runs in WSL and on Windows. To draw pictures of the windows with made-up data, from WSL:

```
CPUTEMP_PICTURES='C:\some\folder' WSLENV=CPUTEMP_PICTURES cargo test --target x86_64-pc-windows-gnu -- --ignored
```

## Licence

[MIT](LICENSE). Not made, supported or approved by MSI. "MSI" and "MSI Center" belong to Micro-Star International. This repository contains no code or files from MSI. You use it, and above all the fan control, at your own risk.
