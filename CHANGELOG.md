# Changelog

What changes for those who use msitemp. The newest version comes first, and the format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- `install.cmd`, to install with a double-click.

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

[Unreleased]: https://github.com/jine/msitemp/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/jine/msitemp/releases/tag/v0.1.0
