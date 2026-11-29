#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/publish-release.sh"
fixture="$(mktemp -d)"
trap 'rm -f -- "$fixture/friction-harness/solver-final.patch" "$fixture/friction-harness-test.txt" "$fixture/third_party/licenses/rapier-LICENSE" "$fixture/trace" "$fixture/output"; rmdir "$fixture/friction-harness" "$fixture/third_party/licenses" "$fixture/third_party" "$fixture"' EXIT

mkdir -p "$fixture/friction-harness" "$fixture/third_party/licenses"
touch "$fixture/friction-harness/solver-final.patch" "$fixture/friction-harness-test.txt" \
  "$fixture/third_party/licenses/rapier-LICENSE"
cd "$fixture"

export GITHUB_REPOSITORY=owner/repo GITHUB_REF_NAME=v-test
export TRACE="$fixture/trace" MOCK_STATE=missing MOCK_ASSETS='' MOCK_FAILURE=''

gh() {
  case "$1 $2" in
    'api graphql')
      echo api >> "$TRACE"
      [[ "$MOCK_FAILURE" != api ]] || { echo 'API failed' >&2; return 1; }
      printf '%s\n' "$MOCK_STATE"
      ;;
    'release view')
      echo view >> "$TRACE"
      [[ "$MOCK_FAILURE" != view ]] || { echo 'View failed' >&2; return 1; }
      printf '%s\n' "$MOCK_ASSETS"
      ;;
    'release create')
      printf 'create %s\n' "$*" >> "$TRACE"
      ;;
    'release upload')
      printf 'upload %s\n' "$*" >> "$TRACE"
      [[ "$MOCK_FAILURE" != upload ]] || { echo 'Upload failed' >&2; return 1; }
      ;;
    *)
      printf 'Unexpected gh command: %s\n' "$*" >&2
      return 1
      ;;
  esac
}
export -f gh

run_success() {
  : > "$TRACE"
  if ! bash "$script" > "$fixture/output" 2>&1; then
    cat "$fixture/output" >&2
    exit 1
  fi
}

run_failure() {
  : > "$TRACE"
  if bash "$script" > "$fixture/output" 2>&1; then
    echo 'Expected publishing to fail' >&2
    exit 1
  fi
}

assert_trace() {
  local actual
  actual="$(cat "$TRACE")"
  if [[ "$actual" != "$1" ]]; then
    printf 'Unexpected commands:\n%s\nExpected:\n%s\n' "$actual" "$1" >&2
    exit 1
  fi
}

run_success
assert_trace $'api\ncreate release create v-test friction-harness/solver-final.patch friction-harness-test.txt third_party/licenses/rapier-LICENSE --repo owner/repo --title v-test --generate-notes --verify-tag'

MOCK_STATE=published
run_success
assert_trace $'api\nview\nupload release upload v-test friction-harness/solver-final.patch --repo owner/repo\nupload release upload v-test friction-harness-test.txt --repo owner/repo\nupload release upload v-test third_party/licenses/rapier-LICENSE --repo owner/repo'

MOCK_ASSETS=$'solver-final.patch\nrapier-LICENSE'
run_success
assert_trace $'api\nview\nupload release upload v-test friction-harness-test.txt --repo owner/repo'

MOCK_ASSETS=$'solver-final.patch\nfriction-harness-test.txt\nrapier-LICENSE'
run_success
assert_trace $'api\nview'

MOCK_STATE=draft
run_failure
assert_trace 'api'

MOCK_STATE=published MOCK_ASSETS='' MOCK_FAILURE=api
run_failure
assert_trace 'api'

MOCK_FAILURE=view
run_failure
assert_trace $'api\nview'

MOCK_FAILURE=upload
run_failure
assert_trace $'api\nview\nupload release upload v-test friction-harness/solver-final.patch --repo owner/repo'

MOCK_STATE=unexpected MOCK_FAILURE=''
run_failure
assert_trace 'api'

rm -f -- "$fixture/friction-harness-test.txt"
MOCK_STATE=missing
run_failure
assert_trace ''

echo 'Release publishing tests passed'
