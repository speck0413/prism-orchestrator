#!/usr/bin/env python3
"""Build a kernel-shaped Git repository of many small files, for the scoped-work tests.

    make_big_repo.py <dir> [--files 36000] [--bare <dir>]

<dir> becomes a repository with one commit on branch `main`. `--bare <dir>` also makes a bare copy
that allows partial-clone filters (serve it as file:// to try `git clone --filter=blob:none`).
The layout (see the scoped-work design): drivers/usb/serial (40 C files that call each other),
drivers/usb/core, include/linux/usb, fs/ext4, fs/jbd2, scripts/check.py, MAINTAINERS, a top-level
Makefile, a case-only name pair and `aux.c` (so a Windows pre-flight has something to find), and
filler directories (arch/..., drivers/net/...) holding the bulk.

`python scripts/check.py drivers/usb/serial` exits non-zero when `<dir>/DONE` is missing (the change
was not made) or `include/linux/usb/serial.h` is not on disk (the read-only tier is missing).
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

CHECK_PY = '''#!/usr/bin/env python3
"""check.py <dir>: DONE marker in <dir> and the USB headers on disk."""
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
target = sys.argv[1] if len(sys.argv) > 1 else "drivers/usb/serial"
problems = []
if not (root / target / "DONE").is_file():
    problems.append(f"{target}/DONE is missing: the change was not made")
if not (root / "include/linux/usb/serial.h").is_file():
    problems.append("include/linux/usb/serial.h is missing: the read-only headers are not on disk")
if problems:
    print("\\n".join(problems))
    sys.exit(1)
print(f"check passed for {target}")
'''


def build_files(total: int) -> dict[str, str]:
    files: dict[str, str] = {}
    files["Makefile"] = "VERSION = 1\nall:\n\t@echo build\n"
    files["README"] = "A kernel-shaped fixture repository.\n"
    files["scripts/check.py"] = CHECK_PY
    files["include/linux/usb/serial.h"] = (
        "#ifndef LINUX_USB_SERIAL_H\n#define LINUX_USB_SERIAL_H\n"
        "int usb_serial_probe(int port);\n#endif\n"
    )
    files["include/linux/usb/core.h"] = "#ifndef LINUX_USB_CORE_H\n#define LINUX_USB_CORE_H\n#endif\n"
    for n in range(40):
        nxt = (n + 1) % 40
        files[f"drivers/usb/serial/serial{n:02}.c"] = (
            '#include <linux/usb/serial.h>\n'
            f"int serial{nxt:02}_open(int port);\n"
            f"int serial{n:02}_open(int port)\n{{\n    return serial{nxt:02}_open(port + 1);\n}}\n"
        )
    files["drivers/usb/serial/Makefile"] = "obj-y += serial00.o\n"
    for n in range(20):
        files[f"drivers/usb/core/core{n:02}.c"] = f"#include <linux/usb/core.h>\nint core{n:02}(void) {{ return {n}; }}\n"
    for n in range(30):
        files[f"fs/ext4/ext4_{n:02}.c"] = f"int ext4_{n:02}(void) {{ return {n}; }}\n"
        files[f"fs/jbd2/jbd2_{n:02}.c"] = f"int jbd2_{n:02}(void) {{ return {n}; }}\n"
    files["fs/ext4/Kconfig"] = "config EXT4_FS\n\ttristate\n"
    files["fs/jbd2/Kconfig"] = "config JBD2\n\ttristate\n"
    files["net/netfilter/xt_CONNMARK.h"] = "/* upper */\n"
    files["net/netfilter/xt_connmark.h"] = "/* lower */\n"
    files["drivers/misc/aux.c"] = "int aux_device(void) { return 0; }\n"
    files["MAINTAINERS"] = (
        "USB SERIAL SUBSYSTEM\nF:\tdrivers/usb/serial/\nF:\tinclude/linux/usb/serial.h\n\n"
        "EXT4 FILE SYSTEM\nF:\tfs/ext4/\nF:\tfs/jbd2/\n"
    )
    # Filler: the bulk of the tree, ~100 files per directory.
    archs = ["x86", "arm", "arm64", "riscv", "mips", "powerpc", "s390", "sparc"]
    i = 0
    while len(files) < total:
        group = i // 100
        if group % 2 == 0:
            arch = archs[(group // 2) % len(archs)]
            d = f"arch/{arch}/kernel/part{group // 16:03}/g{group:04}"
        else:
            d = f"drivers/net/vendor{group // 16:03}/g{group:04}"
        files[f"{d}/f{i:06}.c"] = f"int filler_{i}(void) {{ return {i}; }}\n"
        i += 1
    return files


def run(args: list[str], cwd: Path | None = None, data: bytes | None = None) -> None:
    subprocess.run(args, cwd=cwd, input=data, check=True, stdout=subprocess.DEVNULL)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("--files", type=int, default=36000)
    ap.add_argument("--bare", help="also make a bare copy here, with partial-clone filters allowed")
    a = ap.parse_args()
    dest = Path(a.dir)
    dest.mkdir(parents=True, exist_ok=True)
    run(["git", "init", "-q", "-b", "main", str(dest)])
    files = build_files(a.files)
    out = bytearray()
    out += b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\n"
    msg = b"fixture: kernel-shaped tree\n"
    out += b"data %d\n" % len(msg) + msg
    for path in sorted(files):
        body = files[path].encode()
        mode = b"100755" if path.endswith(".py") else b"100644"
        out += b"M " + mode + b" inline " + path.encode() + b"\ndata %d\n" % len(body) + body + b"\n"
    run(["git", "fast-import", "--quiet"], cwd=dest, data=bytes(out))
    run(["git", "checkout", "-q", "-f", "main"], cwd=dest)
    for k, v in (("user.name", "Fixture"), ("user.email", "fixture@example.invalid")):
        run(["git", "config", k, v], cwd=dest)
    if a.bare:
        run(["git", "clone", "-q", "--bare", str(dest), a.bare])
        run(["git", "config", "uploadpack.allowFilter", "true"], cwd=Path(a.bare))
        run(["git", "config", "uploadpack.allowAnySHA1InWant", "true"], cwd=Path(a.bare))
    print(f"{len(files)} files in {dest}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
