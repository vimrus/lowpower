#!/bin/bash
# Compress a GeoLite2-City.mmdb file for embedding.
# Usage: ./scripts/compress-geoip.sh <path-to-GeoLite2-City.mmdb>
set -euo pipefail

if [ $# -lt 1 ]; then
    echo "Usage: $0 <path-to-GeoLite2-City.mmdb>"
    exit 1
fi

SRC="$1"
DST="$(dirname "$0")/../crates/geoip/data"

if [ ! -f "$SRC" ]; then
    echo "Error: file not found: $SRC"
    exit 1
fi

mkdir -p "$DST"

echo "Compressing $SRC → $DST/GeoLite2-City.mmdb.zst"
zstd -19 --ultra -f "$SRC" -o "$DST/GeoLite2-City.mmdb.zst"

echo "Done ($(ls -lh "$DST/GeoLite2-City.mmdb.zst" | awk '{print $5}'))"
echo "You can now commit $DST/GeoLite2-City.mmdb.zst"
