#!/usr/bin/env bash
# Install lolc-crawl as a systemd service on a Linux server.
# Run from the project root:   sudo ./deploy/install.sh
# Re-run it any time to update (rebuilds and restarts; keeps .env and data).
set -euo pipefail

if [[ $EUID -ne 0 ]]; then
  echo "run with sudo: sudo $0" >&2
  exit 1
fi
cd "$(dirname "$0")/.."

# Build as the invoking user (not root) so ~/.cargo is theirs.
BUILD_USER="${SUDO_USER:-root}"
if ! sudo -u "$BUILD_USER" bash -lc 'command -v cargo' >/dev/null; then
  echo "cargo not found for $BUILD_USER. Install Rust first:" >&2
  echo "  curl https://sh.rustup.rs -sSf | sh" >&2
  echo "and OpenSSL headers:  sudo apt install -y build-essential pkg-config libssl-dev" >&2
  exit 1
fi

echo "==> building lolc-crawl (server build, no GUI)"
sudo -u "$BUILD_USER" bash -lc 'cargo build --release --no-default-features --bin lolc-crawl'

echo "==> installing to /opt/lolc"
id lolc >/dev/null 2>&1 || useradd --system --home /var/lib/lolc --shell /usr/sbin/nologin lolc
install -d -o lolc -g lolc /opt/lolc /var/lib/lolc
install -m 755 target/release/lolc-crawl /opt/lolc/lolc-crawl

if [[ ! -f /opt/lolc/.env ]]; then
  install -m 600 -o lolc -g lolc deploy/.env.example /opt/lolc/.env
  echo
  echo "!! Edit /opt/lolc/.env and set RIOT_API_KEY (and RIOT_PLATFORM), then:"
  echo "   sudo systemctl restart lolc-crawl"
fi

install -m 644 deploy/lolc-crawl.service /etc/systemd/system/lolc-crawl.service
systemctl daemon-reload
systemctl enable lolc-crawl >/dev/null
systemctl restart lolc-crawl

echo
echo "==> done. Service status:   systemctl status lolc-crawl"
echo "    Logs:                   journalctl -u lolc-crawl -f"
echo "    Dashboard:              LOLC_ENV_FILE=/opt/lolc/.env /opt/lolc/lolc-crawl tui"
echo "    Desktop apps read builds from MongoDB: give them a read-only MONGO_URI."
