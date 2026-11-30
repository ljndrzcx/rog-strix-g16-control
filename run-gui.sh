#!/usr/bin/env bash
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

PYQT_SITE="$(ls -d /nix/store/*python3*-pyqt6-*/lib/python*/site-packages 2>/dev/null | head -n1 || true)"
PYQT_SIP="$(ls -d /nix/store/*python3*-pyqt6-sip-*/lib/python*/site-packages 2>/dev/null | head -n1 || true)"
QTBASE="$(ls -d /nix/store/*qtbase-6.12* 2>/dev/null | grep -v '\.drv$' | head -n1 || true)"
QTWAYLAND="$(ls -d /nix/store/*qtwayland-6.12* 2>/dev/null | grep -v '\.drv$' | head -n1 || true)"

if [ -n "$PYQT_SITE" ]; then
  export PYTHONPATH="${PYQT_SITE}:${PYQT_SIP}${PYTHONPATH:+:$PYTHONPATH}"
fi
if [ -n "$QTBASE" ]; then
  export QT_PLUGIN_PATH="${QTBASE}/lib/qt-6/plugins${QTWAYLAND:+:${QTWAYLAND}/lib/qt-6/plugins}${QT_PLUGIN_PATH:+:$QT_PLUGIN_PATH}"
fi

exec python3 "$DIR/gui/rog_gui.py" "$@"
