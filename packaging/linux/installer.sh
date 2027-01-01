#!/bin/sh
# Installs Trixtr on Linux, or updates it.
#
#   curl -fsSL https://github.com/Drew-Chase/trixtr/releases/latest/download/installer.sh | sh
#
# As yourself, it goes into ~/.local/bin and runs as a systemd service of your own, so it can read your comics.
# As root, it goes into /opt/trixtr and runs as a system service under its own user, or the one --user names.
set -eu

repository="Drew-Chase/trixtr"
version=""
port="3699"
user="trixtr"
service=1
uninstall=0
tmp=""

usage() {
	cat <<'USAGE'
Installs Trixtr, or updates it.

Usage: installer.sh [options]
       curl -fsSL <address of this file> | sh -s -- [options]

  --version VERSION  Install this version instead of the newest
  --port PORT        Use this port instead of 3699
  --user USER        As root: run Trixtr as this user instead of "trixtr"
  --no-service       Only put the program in place
  --uninstall        Remove Trixtr. Comics, settings and reading progress stay
  --help             Show this help
USAGE
}

say() { printf '%s\n' "$*"; }
fail() {
	printf 'installer.sh: %s\n' "$*" >&2
	exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }

fetch() {
	if has curl; then
		curl -fsSL --proto '=https' -o "$2" "$1"
	elif has wget; then
		wget -q -O "$2" "$1"
	else
		fail "curl or wget is needed."
	fi
}

# systemctl for the services of this person, or for those of the system
control() {
	if [ "$root" = 1 ]; then systemctl "$@"; else systemctl --user "$@"; fi
}

has_services() { has systemctl && control show-environment >/dev/null 2>&1; }

remove() {
	if has systemctl; then control disable --now trixtr.service >/dev/null 2>&1 || true; fi
	rm -f "$unit" "$program"
	[ "$root" = 0 ] || rmdir "$folder" 2>/dev/null || true
	if has systemctl; then control daemon-reload >/dev/null 2>&1 || true; fi
	say "Trixtr is removed. Its settings and your reading progress are still in $config."
}

download() {
	case "$(uname -m)" in
	x86_64 | amd64) arch=x86_64 ;;
	aarch64 | arm64) arch=aarch64 ;;
	*) fail "There is no download for $(uname -m) processors." ;;
	esac
	if [ -z "$version" ]; then
		fetch "https://api.github.com/repos/$repository/releases/latest" "$tmp/latest" || fail "GitHub can't be reached. Try again later."
		version="$(sed -n 's/.*"tag_name"[^"]*"\([^"]*\)".*/\1/p' "$tmp/latest" | head -n 1)"
	fi
	version="${version#v}"
	case "$version" in "" | *[!0-9A-Za-z.+-]*) fail "\"$version\" is not a version." ;; esac
	name="trixtr-v$version-linux-$arch-portable.tar.gz"
	address="https://github.com/$repository/releases/download/v$version"
	say "Downloading Trixtr $version"
	fetch "$address/$name" "$tmp/$name" || fail "$name can't be downloaded."
	fetch "$address/SHA256SUMS.txt" "$tmp/sums" || fail "The checksums can't be downloaded."
	expected="$(awk -v name="$name" '{ sub(/^\*/, "", $2) } $2 == name { print $1 }' "$tmp/sums")"
	actual="$(sha256sum "$tmp/$name" | cut -d ' ' -f 1)"
	[ -n "$expected" ] || fail "There is no checksum for $name."
	[ "$expected" = "$actual" ] || fail "The download is damaged. Try again."
	tar -xzf "$tmp/$name" -C "$tmp" --strip-components=1
	"$tmp/trixtr" --version >/dev/null 2>"$tmp/why" ||
		fail "Trixtr doesn't run on this system. It needs glibc 2.39 (Ubuntu 24.04, Debian 13, Fedora 40) or newer. Elsewhere, use Docker.
$(head -n 3 "$tmp/why")"
}

write_service() {
	mkdir -p "$(dirname "$unit")"
	{
		cat <<UNIT
[Unit]
Description=Trixtr comic book library
Documentation=https://github.com/$repository
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=$program
Environment=TRIXTR_PORT=$port
Restart=on-failure
RestartSec=5
NoNewPrivileges=true
UNIT
		if [ "$root" = 1 ]; then
			cat <<UNIT
User=$user
Environment=TRIXTR_CONFIG_DIR=$config
PrivateTmp=true

[Install]
WantedBy=multi-user.target
UNIT
		else
			cat <<UNIT

[Install]
WantedBy=default.target
UNIT
		fi
	} >"$unit"
}

start() {
	control daemon-reload
	control enable trixtr.service >/dev/null 2>&1
	control restart trixtr.service
	say "Trixtr $version is running at http://localhost:$port"
	if [ "$root" = 0 ] && ! loginctl enable-linger "$(id -un)" >/dev/null 2>&1; then
		say "It stops when you sign out. To keep it running: sudo loginctl enable-linger $(id -un)"
	fi
	if [ "$root" = 1 ]; then
		say "It runs as the user \"$user\", who has to be able to read your comics."
	fi
}

main() {
	port_given=0
	while [ $# -gt 0 ]; do
		case "$1" in
		--version | --port | --user)
			[ $# -ge 2 ] || fail "$1 needs a value."
			case "$1" in
			--version) version="$2" ;;
			--port) port="$2" port_given=1 ;;
			--user) user="$2" ;;
			esac
			shift
			;;
		--no-service) service=0 ;;
		--uninstall) uninstall=1 ;;
		--help | -h)
			usage
			exit
			;;
		*) fail "There is no option $1. See --help." ;;
		esac
		shift
	done
	case "$port" in "" | *[!0-9]*) fail "\"$port\" is not a port." ;; esac
	[ "$(uname -s)" = Linux ] || fail "This is for Linux. Windows has a setup.exe at https://github.com/$repository/releases"

	if [ "$(id -u)" = 0 ]; then
		root=1 folder=/opt/trixtr config=/var/lib/trixtr unit=/etc/systemd/system/trixtr.service
	else
		root=0 folder="$HOME/.local/bin" config="${XDG_CONFIG_HOME:-$HOME/.config}/trixtr"
		unit="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/trixtr.service"
	fi
	program="$folder/trixtr"
	if [ "$uninstall" = 1 ]; then
		remove
		exit
	fi
	# An update keeps the port and the user it runs as
	if [ -f "$unit" ]; then
		[ "$port_given" = 1 ] || port="$(sed -n 's/^Environment=TRIXTR_PORT=//p' "$unit")"
		[ "$root" = 0 ] || [ "$user" != trixtr ] || user="$(sed -n 's/^User=//p' "$unit")"
		port="${port:-3699}" user="${user:-trixtr}"
	fi

	tmp="$(mktemp -d)"
	trap 'rm -rf "$tmp"' EXIT
	download
	mkdir -p "$folder"
	if [ "$root" = 1 ]; then
		if ! id "$user" >/dev/null 2>&1; then
			[ "$user" = trixtr ] || fail "There is no user \"$user\"."
			useradd --system --user-group --home-dir "$config" --shell /usr/sbin/nologin trixtr
		fi
		mkdir -p "$config"
		# Its own folder, so it can update itself
		chown "$user" "$folder" "$config"
		chmod 750 "$config"
	fi
	# A program that runs can't be written to, but its name can be given to another
	install -m 755 "$tmp/trixtr" "$program.new"
	[ "$root" = 0 ] || chown "$user" "$program.new"
	mv -f "$program.new" "$program"

	if [ "$service" = 1 ] && has_services; then
		write_service
		start
	else
		say "Trixtr $version is installed. Start it with: $program"
		say "Then open http://localhost:3699"
	fi
}

# At the end, so that half a download does nothing
main "$@"
