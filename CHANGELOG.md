# Changelog

What changes for those who use msitemp. The newest version comes first, and the format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- Select a time in the history: drag over a graph with the left mouse button, and all graphs show only that time. A right-click goes back one step. "Show all", Esc or a click on a range shows the whole range again. "Save CSV" saves only the selected time.

## [0.2.1] - 2027-01-01

### Added

- The setup says what it will change before it starts.
- Name and version in the file properties of `msitemp.exe`.
- What msitemp does with data, in the README.
- msitemp can be installed with winget: `winget install jine.msitemp`.

## [0.2.0] - 2026-12-31

### Added

- `msitemp-setup.exe`, which installs msitemp and puts it in the Windows list of installed apps, where it can also be removed. `/S` installs silently.
- `install.cmd`, to install from the zip file with a double-click.

### Security

- The install scripts load PowerShell modules only from Windows itself.

## [0.1.0] - 2026-12-31

The first release. Tested on an Intel Core i7-13700K and an MSI PRO Z790-A WIFI DDR4.

### Added

- Tray icon with the CPU temperature, and a notification when the CPU stays at 95 °C or more for 30 seconds.
- Small window with power, fans, and the temperature and speed of each core. It can stay on top and be faded.
- History of the last 5 minutes, hour, day or week, which can be saved as CSV.
- "Boost case fans": SYS Fan 2 and 3 at 100 %, and back to their own curves.
- `msitemp` command for WSL, also for scripts.
- Installer that keeps the history when it updates, and an uninstaller.
- Signed downloads.

[Unreleased]: https://github.com/jine/msitemp/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/jine/msitemp/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/jine/msitemp/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/jine/msitemp/releases/tag/v0.1.0
