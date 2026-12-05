#!/usr/bin/env bash
# Build release archives: static Linux binaries (musl) as .tar.gz and
# Windows binaries as .zip, each holding a kurodo/ directory with kurodo and
# kurodo-apkg, plus SHA256SUMS.
#
#   packaging/release.sh            → dist/
#   packaging/release.sh --sign     also SHA256SUMS.asc, clear-signed with
#                                   the key in `git config user.signingkey`
#
# kurodo-apkg compiles SQLite and zstd from source: for the static Linux
# binaries with musl-gcc.
#
# Needs: rustup targets x86_64-unknown-linux-musl and x86_64-pc-windows-gnu,
# musl-gcc (Arch: musl), a MinGW-w64 cross compiler (Arch: mingw-w64-gcc),
# cargo-about, zip.

set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

linux=x86_64-unknown-linux-musl
windows=x86_64-pc-windows-gnu

die() { echo "release.sh: $*" >&2; exit 1; }

sign=0
for arg in "$@"; do
    case $arg in
        --sign) sign=1 ;;
        -h | --help) sed -n '2,/^$/s/^# \{0,1\}//p' "$0"; exit 0 ;;
        *) die "unknown argument: $arg (try --help)" ;;
    esac
done

# ------------------------------------------------------------ preflight
for tool in cargo rustup cargo-about zip musl-gcc x86_64-w64-mingw32-gcc; do
    command -v "$tool" >/dev/null || die "missing $tool"
done
installed=$(rustup target list --installed)
for target in "$linux" "$windows"; do
    grep -qx "$target" <<<"$installed" || die "missing target: rustup target add $target"
done
if ((sign)); then
    command -v gpg >/dev/null || die "missing gpg"
    key=$(git config user.signingkey) || die "--sign needs git config user.signingkey"
fi

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[[ -n $version ]] || die "cannot read the version from Cargo.toml"

# Archive timestamps from the last commit, so equal sources give equal archives.
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}

# ---------------------------------------------------------------- build
# C code (SQLite, zstd) for the musl target must see musl's headers, not glibc's.
export CC_x86_64_unknown_linux_musl=${CC_x86_64_unknown_linux_musl:-musl-gcc}

cargo about generate --locked --all-features --fail -c packaging/about.toml \
    -o packaging/THIRD-PARTY-LICENSES packaging/about.hbs

for target in "$linux" "$windows"; do
    cargo build --release --locked --all-features --target "$target"
done

# -------------------------------------------------------------- archive
dist=$root/dist
rm -rf "$dist"
mkdir -p "$dist"

# stage TARGET EXE... → $dist/stage-TARGET/kurodo/
stage() {
    local target=$1 dir=$dist/stage-$1/kurodo
    shift
    mkdir -p "$dir"
    for exe in "$@"; do
        install -m 0755 "target/$target/release/$exe" "$dir/"
    done
    install -m 0644 README.md LICENSE packaging/THIRD-PARTY-LICENSES "$dir/"
    touch -h -d "@$SOURCE_DATE_EPOCH" "$dir" "$dir"/*
    echo "$dist/stage-$target"
}

base=kurodo-$version

src=$(stage "$linux" kurodo kurodo-apkg)
tar -C "$src" --sort=name --owner=0 --group=0 --numeric-owner \
    --mtime="@$SOURCE_DATE_EPOCH" -cf - kurodo |
    gzip -9n >"$dist/$base-x86_64-linux.tar.gz"

src=$(stage "$windows" kurodo.exe kurodo-apkg.exe)
(cd "$src" && find kurodo | LC_ALL=C sort | zip -X -9 -q "$dist/$base-x86_64-windows.zip" -@)

rm -rf "$dist"/stage-*
(cd "$dist" && sha256sum -- *.tar.gz *.zip >SHA256SUMS)
if ((sign)); then
    # Through gpg-agent; verify with: gpg --decrypt SHA256SUMS.asc | sha256sum -c
    gpg --local-user "$key" --clearsign --output "$dist/SHA256SUMS.asc" "$dist/SHA256SUMS"
fi

echo
ls -l "$dist"
cat "$dist/SHA256SUMS"
