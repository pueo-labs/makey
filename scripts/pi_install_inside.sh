#!/usr/bin/env bash
# The half of check-pi-install.sh that runs inside the throwaway container. It adds
# users and system packages, so it refuses to run anywhere else.
if [ "${MAKEY_THROWAWAY_CONTAINER:-}" != yes ] || [ "$(id -u)" != 0 ] ||
  { [ ! -e /run/.containerenv ] && [ ! -e /.dockerenv ]; }; then
  echo "this only runs inside the container of scripts/check-pi-install.sh" >&2
  exit 1
fi
set -euo pipefail
fail() { echo "FAIL $*" >&2; exit 1; }

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq sudo ca-certificates curl python3 >/dev/null
# The archive Raspberry Pi OS uses, with the key from its own keyring package. The
# loose key file on that site still has a signature Debian 13 no longer accepts.
keyring=raspberrypi-archive-keyring_2025.1+rpt1_all.deb
curl -fsSL "https://archive.raspberrypi.com/debian/pool/main/r/raspberrypi-archive-keyring/$keyring" -o "/tmp/$keyring"
echo "2e727149d7acb8cc7f604e66d0049161039c8aa1eaf1175e54f9e69d963d60e4  /tmp/$keyring" | sha256sum --check --quiet
dpkg -i "/tmp/$keyring" >/dev/null
echo "deb [signed-by=/usr/share/keyrings/raspberrypi-archive-keyring.pgp] http://archive.raspberrypi.com/debian trixie main" \
  >/etc/apt/sources.list.d/raspi.list

# Stand-ins that write down what they were asked.
cat >/usr/local/bin/raspi-config <<'STUB'
#!/bin/sh
echo "$2 $3" >>/tmp/raspi-config.log
state=/tmp/state-${2#*_}
case "$2" in
  get_*) cat "$state" 2>/dev/null || echo 1 ;;
  do_*) echo "$3" >"$state" ;;
esac
STUB
cat >/usr/local/bin/systemctl <<'STUB'
#!/bin/sh
echo "$*" >>/tmp/systemctl.log
STUB
cp /usr/local/bin/systemctl /usr/local/bin/loginctl
chmod +x /usr/local/bin/*
touch /tmp/raspi-config.log /tmp/systemctl.log
chmod 666 /tmp/raspi-config.log /tmp/systemctl.log
mkdir -p /boot/firmware /pretend
echo "[all]" >/boot/firmware/config.txt
printf 'Raspberry Pi Zero 2 W (pretend)\0' >/pretend/model

for g in i2c spi gpio; do groupadd -f "$g"; done
useradd -m maker
echo "maker ALL=(ALL) NOPASSWD:ALL" >/etc/sudoers.d/maker
if ! runuser -u maker -- sudo -n true 2>/dev/null; then
  # Emulated programs cannot change user, so sudo cannot work. Here a loop that is
  # already root runs what the stand-in for sudo asks for.
  echo "note: sudo does not work under this emulator, using a stand-in"
  mkdir -m 777 /tmp/asks
  cat >/usr/local/bin/sudo <<'STUB'
#!/bin/bash
ask=$(mktemp -d /tmp/asks/XXXXXX)
if [ -p /dev/stdin ]; then cat >"$ask/in"; else : >"$ask/in"; fi
printf '%s\0' "$@" >"$ask/args"
mv "$ask/args" "$ask/go"
until [ -e "$ask/done" ]; do sleep 0.2; done
cat "$ask/out"
exit "$(cat "$ask/done")"
STUB
  chmod +x /usr/local/bin/sudo
  while sleep 0.2; do
    for go in /tmp/asks/*/go; do
      [ -e "$go" ] || continue
      ask=${go%/go}
      mapfile -d '' -t args <"$go"
      rm "$go"
      code=0
      "${args[@]}" <"$ask/in" >"$ask/out" 2>&1 || code=$?
      echo "$code" >"$ask/code"
      chmod -R a+rX "$ask"
      mv "$ask/code" "$ask/done"
    done
  done &
fi
home="/home/maker/my software" # a space, as people have them
cp -r /project/software "$home"
# The one change to install.sh: where it reads which computer this is.
sed -i 's#/proc/device-tree/model#/pretend/model#' "$home/install.sh"
chown -R maker "$home"
as_maker() { runuser -u maker -- env USER=maker HOME=/home/maker bash "$home/install.sh" "$@"; }

as_maker >/tmp/first.log 2>&1 || { cat /tmp/first.log; fail "the first run stopped"; }
cat /tmp/first.log
as_maker >/tmp/second.log 2>&1 || { cat /tmp/second.log; fail "the second run stopped"; }
for again in "Turning on" "Adding system" "Keeping the SPI" "Letting"; do
  if grep -q "$again" /tmp/second.log; then fail "the second run repeated: $again"; fi
done
[ "$(grep -c core_freq_fixed=1 /boot/firmware/config.txt)" = 1 ] || fail "core_freq_fixed"
[ "$(grep -c 'do_i2c 0' /tmp/raspi-config.log)" = 1 ] || fail "I2C"
[ "$(grep -c 'do_spi 0' /tmp/raspi-config.log)" = 1 ] || fail "SPI"
for g in i2c spi gpio; do id -nG maker | grep -qw "$g" || fail "group $g"; done
echo "ok   a second run changes nothing"

unit=/home/maker/.config/systemd/user/makey-install-check.service
cat "$unit"
grep -q "enable makey-install-check" /tmp/systemctl.log || fail "not enabled"
apt-get install -y -qq systemd >/dev/null
/usr/bin/systemd-analyze verify --man=no "$unit" >/tmp/verify.log 2>&1 || true
if grep "makey-install-check" /tmp/verify.log; then fail "systemd does not accept the service"; fi
echo "ok   systemd accepts the service file"

as_maker --unit 2
[ "$(cat /home/maker/.local/state/makey/install-check/unit)" = 2 ] || fail "unit number"
if as_maker --unit 7; then fail "took a unit number that does not exist"; fi

cd "$home"
.venv/bin/python -c "
import platform, lgpio, spidev, smbus2, gpiozero, adafruit_scd4x, adafruit_ssd1306, PIL.Image
print('ok   the libraries load on', platform.machine(), platform.python_version())"
# No pins or buses here, so every part is missing and the program must live on.
runuser -u maker -- env HOME=/home/maker timeout --signal=TERM 40 .venv/bin/python main.py >/tmp/run.log 2>&1 || true
head -n 20 /tmp/run.log
grep -q "MAKEY READY install-check missing=4" /tmp/run.log || fail "the program did not start"
if grep -q Traceback /tmp/run.log; then fail "the program crashed"; fi

as_maker --remove
[ ! -e "$unit" ] || fail "the service is still there"
echo "== install.sh works"
