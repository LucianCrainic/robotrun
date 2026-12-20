#!/usr/bin/env python3
"""Let shared libraries built against glibc 2.35+ load on glibc 2.34 (RHEL 9).

glibc 2.35 gave `hypot` and `hypotf` a new symbol version (it dropped their
obsolete SVID error mode); the previous versions are still in every glibc and
behave the same for programs that do not use SVID `matherr`. Libraries built
on Ubuntu 22.04 (WebKitGTK, JavaScriptCore, cairo) therefore need
`libm.so.6 (GLIBC_2.35)` for these two functions only, and RHEL 9 refuses to
load them.

For each ELF file given, this rewrites that one version requirement to the
architecture's baseline version (GLIBC_2.2.5 on x86_64, GLIBC_2.17 on aarch64),
in place. It refuses (exit 1) when anything other than hypot/hypotf is bound to
the GLIBC_2.35 requirement, so it can never silently change another function.

    packaging/linux/glibc-compat.py FILE...

Files without the requirement are left alone. ELF64 little-endian only.
"""
import struct
import sys

SHT_DYNSYM = 11
SHT_GNU_VERNEED = 0x6FFFFFFE
SHT_GNU_VERSYM = 0x6FFFFFFF
EM_X86_64 = 62
EM_AARCH64 = 183

NEW = b"GLIBC_2.35"
BASELINE = {EM_X86_64: b"GLIBC_2.2.5", EM_AARCH64: b"GLIBC_2.17"}
# Functions whose GLIBC_2.35 version has an equivalent older one.
ALLOWED = {b"hypot", b"hypotf"}


def elf_hash(name: bytes) -> int:
    h = 0
    for c in name:
        h = ((h << 4) + c) & 0xFFFFFFFF
        g = h & 0xF0000000
        if g:
            h ^= g >> 24
        h &= ~g & 0xFFFFFFFF
    return h


def cstring(data: bytes, offset: int) -> bytes:
    return data[offset : data.index(b"\0", offset)]


def patch(path: str) -> str:
    with open(path, "rb") as f:
        data = bytearray(f.read())
    if data[:4] != b"\x7fELF" or data[4] != 2 or data[5] != 1:
        return "skipped (not ELF64 little-endian)"
    machine = struct.unpack_from("<H", data, 18)[0]
    shoff, = struct.unpack_from("<Q", data, 0x28)
    shentsize, shnum = struct.unpack_from("<HH", data, 0x3A)
    sections = [struct.unpack_from("<IIQQQQIIQQ", data, shoff + i * shentsize) for i in range(shnum)]
    # (name, type, flags, addr, offset, size, link, info, addralign, entsize)
    by_type = {s[1]: s for s in sections}
    verneed = by_type.get(SHT_GNU_VERNEED)
    if verneed is None:
        return "unchanged (no version requirements)"
    dynstr = sections[verneed[6]]
    strings = bytes(data[dynstr[4] : dynstr[4] + dynstr[5]])

    # Find libm.so.6's GLIBC_2.35 entry: (offset of its Vernaux, its version index).
    target = None
    entry = verneed[4]
    for _ in range(verneed[7]):
        vn_version, vn_cnt, vn_file, vn_aux, vn_next = struct.unpack_from("<HHIII", data, entry)
        aux = entry + vn_aux
        for _ in range(vn_cnt):
            vna_hash, vna_flags, vna_other, vna_name, vna_next = struct.unpack_from("<IHHII", data, aux)
            if cstring(strings, vna_name) == NEW:
                if cstring(strings, vn_file) != b"libm.so.6":
                    raise SystemExit(f"{path}: needs {NEW.decode()} from {cstring(strings, vn_file).decode()}, not only libm")
                target = (aux, vna_other)
            aux += vna_next
            if not vna_next:
                break
        entry += vn_next
        if not vn_next:
            break
    if target is None:
        return "unchanged (no GLIBC_2.35 requirement)"
    aux, index = target

    # Only hypot/hypotf may use that version index.
    dynsym, versym = by_type[SHT_DYNSYM], by_type[SHT_GNU_VERSYM]
    symstr = sections[dynsym[6]]
    for i in range(dynsym[5] // dynsym[9]):
        version, = struct.unpack_from("<H", data, versym[4] + 2 * i)
        if version & 0x7FFF != index:
            continue
        st_name, = struct.unpack_from("<I", data, dynsym[4] + i * dynsym[9])
        name = cstring(bytes(data[symstr[4] : symstr[4] + symstr[5]]), st_name)
        if name not in ALLOWED:
            raise SystemExit(f"{path}: {name.decode()} needs {NEW.decode()}; only {b', '.join(sorted(ALLOWED)).decode()} can be redirected")

    baseline = BASELINE.get(machine)
    if baseline is None:
        raise SystemExit(f"{path}: unsupported machine {machine}")
    found = strings.find(b"\0" + baseline + b"\0")
    if found < 0:
        raise SystemExit(f"{path}: {baseline.decode()} is not in its string table")
    struct.pack_into("<I", data, aux, elf_hash(baseline))
    struct.pack_into("<I", data, aux + 8, found + 1)
    with open(path, "r+b") as f:
        f.write(data)
    return f"patched: libm {NEW.decode()} -> {baseline.decode()}"


def main() -> None:
    for path in sys.argv[1:]:
        print(f"{path}: {patch(path)}")


if __name__ == "__main__":
    main()
