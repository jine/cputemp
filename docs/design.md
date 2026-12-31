# Design

Observed on an i7-13700K and an MSI PRO Z790-A WIFI DDR4 in December 2026. None of what MSI Center does is documented.

## Where the numbers come from

MSI Center's engine `CC_Engine_x64` writes JSON, about 88 kB, to the shared memory `Global\SharedMemory_CC_Engine` about once a second. An administrator may open it for reading, a normal user may not.

| Field | Meaning |
|---|---|
| `CurrentTick` | Unix time in ms |
| `CurTempID`, `TemperatureValue` | 1 CPU, 3 system, 4 MOS, 5 PCH |
| `CurT` | each core |
| `CurFanID`, `CurFanSpeed`, `CurFanDuty`, `FanName` | the fans; 5 and 6 are SYS_FAN2 and SYS_FAN3 |
| `SmartFAN_Info`, `DefFan_TempID` | each fan's curve, and the sensor it follows |
| `CurCPUPower` | watts |

The engine may write while the memory is copied, so a reading counts only when it is the same twice in a row. The speed of the cores comes from Windows' counter `Processor Information(*)\Actual Frequency`.

The order of the P-cores was checked by quieting one core at a time. That of the E-cores could not be, so MSI Center's order is used.

## Files in `C:\ProgramData\msitemp`

- `now.json`: the last reading. `time` is MSI Center's own, so a stopped engine shows as old. A value that is missing or impossible is `null`, never 0.
- `error.txt`: why there is no reading, while there is none.
- `hour-<Unix hour>.txt`: every reading. This hour and the one before are kept.
- `day-<Unix day>.txt`: average and highest of each minute. Today and the seven days before are kept.
- `fans.json`: the case fans' own curves, only while Boost is on.

In the history, `#["T CPU","W Power",...];` names the columns that follow. `<time> <value> ...;` is a reading, `-` a missing value, and `average/highest` a value in the day files. A line without its `;` was cut off and does not count.

## Boost

The engine takes commands on the pipe `\\.\pipe\MSI_CC_Engine`, as UTF-16 messages without a zero at the end. The reader sends these, and no others:

| Command | Meaning |
|---|---|
| `SetUnlockFan;` | MSI Center's lock on the fans off, until its engine starts again |
| `SetManualFAN;<fan>;100;` | full speed |
| `SetSmartFAN;<fan>;<degrees>;<percent>;...` | the fan's own curve back, four points |

- The answer is "Success" also when nothing is done, and the shared memory goes on showing the old curve during a fixed speed. Only the measured speed tells the truth.
- The own curves are saved before anything changes. They are forgotten only when they have been sent back and the fans are seen to follow them. While a curve asks for about full speed, that cannot be seen, so they are kept.
- Every start of the reader goes back to the own curves. `uninstall.ps1` refuses until the curves are back, unless it gets `-Force`.

## Safety rules

- Only administrators may write to `C:\Program Files\msitemp` and `C:\ProgramData\msitemp`. Otherwise any program could swap a file and become administrator.
- The tray never has administrator rights. All that it tells the reader is one yes or no for Boost, in `HKCU\Software\msitemp`.
- The pipe is opened so that a false server cannot act with the reader's rights.
- No kernel driver, no network port, no code from MSI.
