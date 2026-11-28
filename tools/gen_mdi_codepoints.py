#!/usr/bin/env python3
"""Regenerates assets/mdi-codepoints.txt from the @mdi/font npm package.

    gen_mdi_codepoints.py <package>/scss/_variables.scss assets/mdi-codepoints.txt

The output has one `<name> <hex codepoint>` line per icon, sorted by name
(byte order), which is what the binary search in src/icons.rs relies on.
To upgrade the icon font, unpack the new package (it is only read, never
run), copy fonts/materialdesignicons-webfont.ttf to assets/, run this, and
update the version in assets/MaterialDesignIcons-LICENSE.txt.
"""
import re
import sys

ENTRY = re.compile(r'^\s*"([a-z0-9-]+)":\s*([0-9A-Fa-f]{4,6}),?\s*$')


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    icons = {}
    with open(sys.argv[1], encoding="utf-8") as source:
        for line in source:
            match = ENTRY.match(line)
            if match:
                icons[match.group(1)] = int(match.group(2), 16)
    if not icons:
        sys.exit(f"{sys.argv[1]}: no icons found")
    with open(sys.argv[2], "w", encoding="ascii", newline="\n") as out:
        for name in sorted(icons, key=lambda n: n.encode()):
            out.write(f"{name} {icons[name]:X}\n")
    print(f"{len(icons)} icons written to {sys.argv[2]}")


if __name__ == "__main__":
    main()
