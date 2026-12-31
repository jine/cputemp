# Security

Please report security problems privately, with [Report a vulnerability](https://github.com/jine/msitemp/security/advisories/new), and not as an issue. This is a spare-time project, so an answer can take some days.

Only the newest release gets fixes.

Most interesting are ways for a program without administrator rights to:

- change what is in `C:\Program Files\msitemp` or `C:\ProgramData\msitemp`,
- get the reader or the install scripts, which run as administrator, to do something for it.

How the parts fit together is in [docs/design.md](docs/design.md).
