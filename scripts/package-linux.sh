#!/usr/bin/env bash
# Builds and verifies HinomoStudio-v<version>-linux-x64.tar.gz.
# Usage: scripts/package-linux.sh [--output-dir DIR] [--skip-frontend-build]
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
output=$root/dist/release
frontend=1
while (($#)); do
  case $1 in
    --output-dir) output=${2:?Missing directory}; shift 2 ;;
    --skip-frontend-build) frontend=0; shift ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done
fail() { echo "$*" >&2; exit 1; }

[[ $(uname -sm) == 'Linux x86_64' ]] || fail 'Build this package on Linux x86_64'
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd -P)
cd -- "$root"
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p' Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$ ]] || fail 'Invalid version'
name=HinomoStudio-v$version-linux-x64

mapfile -t managed < scripts/portable-files.txt
tracked=$(git ls-files engines | grep -vE '^engines/sdk/test_[a-z0-9_]+\.py$' | sort)
listed=$(printf '%s\n' "${managed[@]}" | grep '^engines/' | sort)
diff <(echo "$listed") <(echo "$tracked") || fail 'scripts/portable-files.txt does not match the tracked engine files'

if ((frontend)); then (cd apps/desktop && npm run build); fi
[[ -d apps/desktop/dist ]] || fail 'Missing frontend dist'
(cd apps/desktop && npx astryx doctor --built dist)

flags=()
for prefix in "$root" "${CARGO_HOME:-$HOME/.cargo}" "${RUSTUP_HOME:-$HOME/.rustup}" "$HOME"; do
  flags+=("--remap-path-prefix=$prefix=/build")
done
(
  unset RUSTFLAGS
  CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}")
  # Also covers C sources such as SQLite and ring.
  CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME=/build -ffile-prefix-map=$root=/build"
  CARGO_TARGET_DIR=$root/target
  export CARGO_ENCODED_RUSTFLAGS CFLAGS CARGO_TARGET_DIR
  cargo build -p hinomo-desktop --release --locked --features custom-protocol
)
exe=target/release/hinomo-desktop
for path in "$root" "$HOME" /home/; do
  if grep -qaF -- "$path" "$exe"; then fail 'Local paths found in the executable'; fi
done

temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
stage=$temp/$name
install -Dm755 "$exe" "$stage/hinomo-desktop"
install -m755 scripts/install-desktop-entry.sh "$stage/"
install -m644 apps/desktop/src-tauri/icons/icon.png "$stage/hinomo-studio.png"
install -m644 THIRD-PARTY-NOTICES-Linux.md "$stage/"
for path in "${managed[@]}"; do install -Dm644 "$path" "$stage/$path"; done

tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$(git log -1 --format=%ct)" \
  -C "$temp" -cf - "$name" | gzip -9n > "$temp/$name.tar.gz"
(cd "$temp" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")

mkdir "$temp/verify"
(cd "$temp" && sha256sum --check --quiet "$name.tar.gz.sha256")
tar -xzf "$temp/$name.tar.gz" -C "$temp/verify"
expected=$(printf '%s\n' hinomo-desktop install-desktop-entry.sh hinomo-studio.png \
  THIRD-PARTY-NOTICES-Linux.md "${managed[@]}" | sort)
diff <(echo "$expected") <(cd "$temp/verify/$name" && find . ! -type d -printf '%P\n' | sort) ||
  fail 'Unexpected package contents'
diff -r "$stage" "$temp/verify/$name"

cp -- "$temp/$name.tar.gz" "$temp/$name.tar.gz.sha256" "$output/"
glibc=$(objdump -T "$exe" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1)
echo "Verified $output/$name.tar.gz ($(stat -c %s "$output/$name.tar.gz") bytes, requires $glibc)"
cat "$output/$name.tar.gz.sha256"
