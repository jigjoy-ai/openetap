#!/usr/bin/env bash
# Pokreće spakovan program, čeka da se otvori i slika ekran u slika.png.
set -euo pipefail
export LC_ALL=C.UTF-8

case "$RUNNER_OS" in
  Linux)
    Xvfb :99 -screen 0 1440x900x24 &
    sleep 2
    export DISPLAY=:99
    dist/OpenETAP/openetap &
    ;;
  macOS) dist/OpenETAP.app/Contents/MacOS/openetap & ;;
  Windows) dist/OpenETAP/OpenETAP.exe & ;;
esac
pid=$!
sleep 15

case "$RUNNER_OS" in
  Linux)
    window=$(xwininfo -root -tree | awk '/OpenETAP/ {print $1; exit}')
    import -window "$window" slika.png
    # Prozor koji postoji, a ništa ne crta, ima samo jednu boju.
    test "$(identify -format %k slika.png)" -gt 50
    ;;
  macOS) screencapture -x slika.png || true ;;
  Windows)
    powershell -NoProfile -Command '
      Add-Type -AssemblyName System.Windows.Forms, System.Drawing
      $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
      $i = New-Object Drawing.Bitmap $b.Width, $b.Height
      [Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
      $i.Save("$PWD\slika.png")' || true
    ;;
esac

if ! kill -0 "$pid"; then
  echo "Program se ugasio pre isteka 15 s." >&2
  exit 1
fi
test -s "$OPENETAP_DB"
kill "$pid"
echo "Program radi i napravio je bazu."
