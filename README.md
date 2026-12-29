# PC Upgrade Advisor 4

A window program for Windows and Linux. No browser, no installation, one file. It shows temperatures and load live, load-tests every part, checks the health of all hardware, rates its speed, and finds the best upgrade for your motherboard.

## Start
| System | Do this |
|---|---|
| Windows 10/11 (64-bit) | Double-click `dist\windows\pc-advisor.exe`. It is not signed, so Windows may show "Windows protected your PC": choose **More info > Run anyway** |
| Linux (64-bit, glibc 2.28 or newer) | `cd dist/linux && chmod +x pc-advisor && ./pc-advisor` |

**Coming from an older version:** close it, then copy every file starting with `advisor.db` from its `data` folder into the `data` folder next to the new program. Your parts, prices and scans carry over.

## CPU temperature on Windows
Windows does not give programs the processor temperature. Open **Settings** and follow three steps (about 2 minutes, once):
1. Install PawnIO, a free, open source, signed driver.
2. Download its signed read modules (one button).
3. Restart the program as administrator (one button). Do this each time you want these values.

Until then the program shows a board sensor if Windows offers one, marked as such. Graphics and drive temperatures need no setup. On Linux the processor temperature works at once; `sudo -E ./pc-advisor` adds voltage and power.

By hand, if step 2 fails: get the archive from https://github.com/namazso/PawnIO.Modules/releases and copy into `data\pawnio`. Intel: `IntelMSR.bin`, `IntelMCHBAR.bin`, `SmbusI801.bin`. AMD: `AMDFamily17.bin`, `SmbusPIIX4.bin`.

## Pages
| Page | What it does |
|---|---|
| Overview | Verdict, live dials, one card per part. **Check everything** measures and tests all parts in about 5 minutes |
| Live monitor | Graphs of temperature and load, every thread, graphics, all sensors with lowest and highest value |
| Load test | See below |
| Health check | Temperatures, heat slowdowns, drive self-check and wear, bad sectors, free space, memory setup, graphics connection and driver age, faulty devices, battery wear, network speed, and 30 days of hardware errors, blue screens and sudden shutdowns from the system log |
| Performance | Measured speed of processor, memory, drive and graphics, rated from Slow to High-end, compared with earlier measurements |
| Hardware | All details: CPU, caches, mainboard, memory, SPD, graphics, storage, system |
| Motherboard | What your board takes: processors, memory (type, slots, largest size, speed), drives, graphics slot, overclocking, cooler. Look up any other board or chipset by name |
| Upgrade | Best parts for the money. Never changes your platform. Green fits, amber needs a check, red does not fit |
| Parts | Add, edit or import parts with full specifications and prices |

## Motherboard support
- Works for the desktop chipsets Intel H61 to Z890 and AMD A320 to X870E.
- Facts come first from the exact board in the parts catalogue (after **Parts > Import parts**), then from what the board reports, then from its chipset. Values marked **typical for** a chipset can differ on your board.
- If a processor needs a newer BIOS than yours, the page says from which month. These months are approximate.
- Always compare with the maker's own support list before you buy. The page has a link that searches for it.

## Load tests
| Test | Finds |
|---|---|
| Processor | General instability |
| Processor, maximum heat | A cooler that is too weak |
| Core by core | One weak core |
| Memory | Bad or unstable sticks |
| Graphics | Wrong pixels, driver crashes, overheating |
| Graphics memory | Bad graphics memory |
| Power supply | A supply that fails at full load |

- Every result is checked. One wrong result means something is unstable.
- You choose the length, threads, load and rest cycles, the temperature that stops the test, and whether to stop at the first error.
- **Save your work first.** A PC with a weak part can restart during a test. Stay near it for the first minutes, above all with the power supply test, and do not run it on a PC you already suspect of a failing supply without a backup.
- The memory test runs inside the system, so it cannot reach memory the system itself uses. For a complete test, start MemTest86+ from a USB stick.
- Laptop with two graphics chips: the test shows which chip it uses. To change it on Windows: Settings > System > Display > Graphics.

## What it cannot see
- Fans and board voltages on Windows.
- Health of SATA drives without administrator rights, and of most USB and RAID drives.
- XMP and EXPO profiles of DDR4/DDR5 sticks on Windows. Reading them needs a write to the stick, and this program never writes to hardware.
- Real hardware from inside a virtual machine.

Ratings and thresholds are judgement, not a maker's guarantee. A clean result does not replace a backup.

## Prices and parts
**Benchmark scores are not included.** Without them the program suggests memory and drives, but not processors or graphics cards. Drop a CSV file with the columns `category,name,score` on the window (`category` is `cpu` or `gpu`; use CPU Mark and G3D Mark values you are allowed to use), or enter scores on the **Parts** page. The level scale, 100 = a current mid-range PC, is set in `src/advisor/performance.rs`.

Prices are typical Indian prices collected on 23 December 2026, each linked to its source. Press **Change** beside a price to enter your own. **Parts > Import parts** downloads about 26,000 parts from BuildCores OpenDB, or drop a CSV file on the window.

New part types without changing code: put `part-types.json` in the `data` folder and restart.
```json
[{"id": "monitor", "label": "Monitors", "fields": [
  {"key": "inches", "label": "Size", "type": "number", "unit": "in"}]}]
```

## Command line
`pc-advisor --help` lists all: `--check`, `--live`, `--load cpu 300`, `--speed`, `--report`, `--scan`, `--board [NAME]`.

## Build from source
Install [Rust](https://rustup.rs) 1.95 or newer (Windows: also the Visual Studio C++ build tools). Then `cargo test` and `cargo build --release`. The finished program is in `target/release`.

| To change | Look in |
|---|---|
| Sensors | `src/hw/sensors.rs`, `win.rs`, `linux.rs`, `nvml.rs` |
| Load tests | `src/load.rs`, `src/gpu_worker.rs` |
| Health rules and ratings | `src/health.rs` |
| Chipsets | `CHIPS` in `src/advisor/boards.rs`, one line per family |
| Fit rules | `RULES` in `src/advisor/compat.rs` |
| Window | `src/ui/` |
| Start prices and parts | `assets/prices-inr.csv`, `assets/seed.csv` |

## Licences: read before selling or publishing
- **The code** is under the MIT licence, see `LICENSE`. The data, fonts and libraries below keep their own terms.
- **BuildCores OpenDB** is CC BY-NC-SA 4.0: non-commercial use, with credit. It is not included; it downloads only after you accept the licence.
- Fonts, the PCI ID list and libraries: see `THIRD-PARTY.md`.
