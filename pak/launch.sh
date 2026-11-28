#!/bin/sh
# NextUI/MinUI entry point. Output goes to the firmware's log folder.
cd "$(dirname "$0")" || exit 1
./hhha > "${LOGS_PATH:-.}/hhha.txt" 2>&1
