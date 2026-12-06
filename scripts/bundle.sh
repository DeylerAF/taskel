#!/usr/bin/env bash
# scripts/bundle.sh: the gate's `bundle` part (docs/milestones/M7-closing.md, Packaging and CI; milestone M7-B).
#
#   1. The smoke against the release build of the shell: scripts/desktop-smoke.sh --release builds the release binary with the
#      smoke command and runs the same checks as the debug smoke, in the nested compositor.
#   2. The production bundle: `pnpm -C app tauri build --bundles deb` builds the production release (the export of `pnpm build`,
#      without the smoke command or the smoke page) and writes its .deb to target/release/bundle/deb/. The production binary is
#      left in target/release, because this part runs last on purpose (the smoke build replaced it for step 1).
#   3. The .deb is checked: it holds the shell's binary, a desktop entry and an icon. Nothing is installed.
#
# AppImage: not produced. Its bundler downloads linuxdeploy and its GTK plugin from GitHub while it builds, which is neither pnpm
# nor cargo and is not vendored in this repository, so the Linux package is the .deb alone.
#
#   scripts/bundle.sh   (the gate runs it as `scripts/gate.sh bundle`; a release build takes several minutes)
#
# Prints one line per step. Exits with the number of failed steps (0 when the package is complete and the smoke passed).
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
failed=0

echo "== 1/3 the smoke against the release build of the shell"
if ! scripts/desktop-smoke.sh --release; then
  echo "FAIL the smoke against the release build (the bundle is not built)"
  exit 1
fi

echo "== 2/3 the production release and its .deb"
rm -f target/release/bundle/deb/*.deb
if ! pnpm -C app tauri build --bundles deb; then
  echo "FAIL the production bundle does not build"
  exit 1
fi
DEB="$(ls -t "$ROOT"/target/release/bundle/deb/*.deb 2>/dev/null | head -n 1)"
if [ -z "$DEB" ]; then
  echo "FAIL no .deb was written to target/release/bundle/deb"
  exit 1
fi
echo "the package is $DEB"

echo "== 3/3 the .deb holds the shell, its desktop entry and its icon"
data_member="$(ar t "$DEB" | grep -E '^data\.tar' | head -n 1)"
if [ -z "$data_member" ]; then
  echo "FAIL the .deb has no data member"
  exit 1
fi
case "$data_member" in
  *.gz) listing="$(ar p "$DEB" "$data_member" | tar -tzf -)" ;;
  *.xz) listing="$(ar p "$DEB" "$data_member" | tar -tJf -)" ;;
  *.zst) listing="$(ar p "$DEB" "$data_member" | tar --zstd -tf -)" ;;
  *) listing="$(ar p "$DEB" "$data_member" | tar -tf -)" ;;
esac
if [ -z "$listing" ]; then
  echo "FAIL the data member of the .deb cannot be listed"
  exit 1
fi
for expected in 'usr/bin/taskel-desktop$' 'usr/share/applications/[^/]+\.desktop$' 'usr/share/icons/.+\.png$'; do
  if ! printf '%s\n' "$listing" | grep -qE "(^|/)${expected}"; then
    echo "FAIL the .deb has no file matching ${expected}"
    failed=$((failed + 1))
  fi
done
if [ "$failed" -eq 0 ]; then
  echo "PASS the .deb holds the binary, the desktop entry and the icon; no AppImage (see scripts/bundle.sh)"
fi
exit "$failed"
