#!/usr/bin/env bash
# Verify the ported renderer against the reference captures.
#
#   scripts/ui-port/check.sh                 # every ported route
#   scripts/ui-port/check.sh settings        # just one
#
# Needs a running rotrixd (PORT, default 29100) and playwright for the
# screenshot (PLAYWRIGHT_HOME, any directory that has it installed). The
# reference markup and pixels are committed under `fixtures/` and `reference/`,
# so the original does not have to run for this check.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
port=${PORT:-29100}
out=${OUT:-$(mktemp -d)}
mkdir -p "$out"

# route -> capture name the reference was saved under
declare -A ROUTES=(
  [root]=/next
  [settings]=/next/settings
  [downloads]=/next/downloads
  [notifications]=/next/notifications
)
# The dashboard's tiles print live counters and the current transfer speed, so
# its pixels only match when both sides read the same state; it is checked for
# structure here and for pixels by hand against a live reference.
# `downloads` has no committed screenshot yet and prints task timestamps as
# "today, 8:40:16 PM", so its pixels move with the clock; it is compared for
# structure. Its rows only appear when the server has the seeded task table
# (`seed.py`, written while rotrixd is stopped).
declare -A PIXELS=(
  [root]=0
  [settings]=1
  [downloads]=0
  [notifications]=0
)

# `disabled` on the notifications toolbar is exempt for one route and one
# reason: the reference capture was taken with an unread count of four while its
# rows were already read (the harness marks them read after landing), so its
# "Mark all read" button is enabled where a faithful render of the same rows
# disables it. Everything else about that button is still compared.
declare -A IGNORE=(
  [notifications]=disabled
)

names=("$@")
if [ ${#names[@]} -eq 0 ]; then
  names=(root settings downloads notifications)
fi

status=0
for name in "${names[@]}"; do
  route=${ROUTES[$name]:-}
  if [ -z "$route" ]; then
    echo "unknown route: $name (known: ${!ROUTES[*]})" >&2
    exit 2
  fi
  PLAYWRIGHT_HOME=${PLAYWRIGHT_HOME:-$root} node "$here/capture.mjs" \
    --base "http://127.0.0.1:$port" --routes "$route" --out "$out" >/dev/null
  # capture.mjs names a shot after the route: `/next` -> root, `/next/settings`
  # -> next_settings.
  captured="$out/$( [ "$name" = root ] && echo root || echo "next_$name" )"
  echo "== $name"
  ignore=${IGNORE[$name]:-}
  python3 "$here/domdiff.py" "$here/fixtures/$name.html" "$captured.html" --skip sidebar \
    ${ignore:+--ignore "$ignore"} ||
    status=1
  if [ "${PIXELS[$name]:-1}" = 1 ]; then
    python3 "$here/compare.py" "$here/reference/$name.png" "$captured.png" || status=1
  else
    echo "pixels: skipped (live state)"
  fi
done
exit $status
