#!/bin/sh
# Prints the notes of a release: docs/releases/<tag>.md, the downloads and the changes since the tag before.
# To correct one that is out: dev/notes.sh v0.1.1 | gh release edit v0.1.1 --notes-file -
set -e
cd "$(dirname "$0")/.."
cat "docs/releases/$1.md"
repo=https://github.com/pendiego/anr-companion
# A release that is not out yet has no tag.
from=$(git rev-parse -q --verify "$1^{commit}^" || echo HEAD)
if previous=$(git describe --tags --match 'v*' --abbrev=0 "$from" 2>/dev/null); then
    changes="[\`$previous...$1\`]($repo/compare/$previous...$1)"
else
    changes="[\`$1\`]($repo/commits/$1)"
fi
cat <<END

---

### Downloads

- **Windows:** \`anr-companion.exe\` — for 64-bit Windows, no installer. Run it from any folder you can write to. It updates itself.
- **Linux, AppImage:** \`anr-companion-linux-x86_64.AppImage\` — make it executable and run it. It updates itself.
- **Linux, program:** \`anr-companion-linux-x86_64\` — the same without the package. It updates itself.
- **Linux, Flatpak:** \`anr-companion-linux-x86_64.flatpak\` — install it with \`flatpak install --user\`. Download the next one by hand.
- **Checksums:** \`SHA256SUMS.txt\` — to check the download.

**Full Changelog:** $changes
END
