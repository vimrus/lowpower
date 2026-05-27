#!/bin/sh

set -u

ROOT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
MODELS_DIR="$ROOT_DIR/models"
TARGET_FILE="$MODELS_DIR/Qwen_Qwen3-4B-Instruct-2507-Q4_K_M.gguf"
LOG_FILE="$MODELS_DIR/qwen-download.log"
URL="https://hf-mirror.com/bartowski/Qwen_Qwen3-4B-Instruct-2507-GGUF/resolve/main/Qwen_Qwen3-4B-Instruct-2507-Q4_K_M.gguf"

mkdir -p "$MODELS_DIR"

while true; do
  date "+[%Y-%m-%d %H:%M:%S] resume download" >> "$LOG_FILE"
  if curl -L -C - --output "$TARGET_FILE" "$URL" >> "$LOG_FILE" 2>&1; then
    date "+[%Y-%m-%d %H:%M:%S] download complete" >> "$LOG_FILE"
    exit 0
  fi

  status=$?

  date "+[%Y-%m-%d %H:%M:%S] retry after curl exit $status" >> "$LOG_FILE"
  sleep 5
done
