# Wording of the reasons project-kind detection gives, one line per signal id, and of the
# caveat lines (`detect/...` keys). `{{what}}` is the path, count or name that fired the signal.
# One `key: text` per line. A key without a line is shown as the bare key.
R1: {{what}} SystemVerilog source files
R2: {{what}} Verilog source files
R3: {{what}} VHDL source files
R4: the filelist {{what}} lists HDL files
R5a: a folder for RTL source ({{what}})
R5b: a testbench or verification folder ({{what}})
R5c: a synthesis or formal folder ({{what}})
R6: timing or power constraints ({{what}})
R6b: library or physical design files ({{what}})
R7: a Makefile calls the EDA tool {{what}}
R8: a hardware build file ({{what}})
R9: cocotb testbenches ({{what}})
R10: most source files are HDL ({{what}})
R11: an FPGA project file ({{what}})
D1: a Tauri app config ({{what}})
D2: a Tauri dependency in {{what}}
D3: the Tauri JavaScript API in package.json
D4: an Electron dependency in package.json
D5: a native GUI toolkit ({{what}})
W1: a package.json at the top
W2: a web framework or bundler ({{what}})
W3: an index.html page ({{what}})
W4: a web build config ({{what}})
W5: {{what}} component files (tsx, jsx, vue or svelte)
W6: browser test config ({{what}})
W7: a server-side web framework ({{what}})
T1: a terminal UI library ({{what}})
T2: a program entry point
C1a: a Rust program entry point ({{what}})
C1b: a command-line argument library ({{what}})
C2a: a Python command entry point ({{what}})
C2b: a Python command library or __main__.py ({{what}})
C3a: a Go program entry point ({{what}})
C3b: a Go command library ({{what}})
C4a: a "bin" entry in package.json
C4b: a Node command library ({{what}})
C5: no sign of a graphical app
L1: src/lib.rs and no program entry point
L2: a Python package with no command entry point
L3: package.json exports a module and has no "bin"
L4: go.mod and no main.go
L5: headers in include/ and a CMake library target
L6: a typed Python package or an examples folder
L7: package.json is marked private
E1: platformio.ini
E2: Zephyr project files ({{what}})
E3: ESP-IDF project files ({{what}})
E4: the Raspberry Pi Pico SDK in CMake
E5: a linker script or startup file ({{what}})
E6: a bare-metal Rust setup ({{what}})
E7: a firmware toolchain sign ({{what}})
E8: a debugger or firmware folder sign ({{what}})
K1: kernel source tree layout ({{what}})
K2: an out-of-tree kernel module Makefile (obj-m)
K3: kernel build files ({{what}})
P1: KiCad project files ({{what}})
P2: Altium project files ({{what}})
P3: an Eagle board and schematic pair ({{what}})
P4: {{what}} Gerber or drill files
P5: footprint or symbol library files ({{what}})
M1: OpenSCAD model files ({{what}})
M2: a code-CAD library ({{what}})
M3: a CAD document ({{what}})
M4: model or mesh files ({{what}})
M5: most files are 3D model files ({{what}})
detect/hdl-target: The sv pack targets SystemVerilog for ASIC; VHDL and FPGA projects get its static checks only.
detect/pack-not-available: There is no pack for this kind of project yet; PRISM can still plan the scripts and documents in it.
detect/needs-scope: This is a very large source tree. Choose a scope (prism scope new) before planning.
