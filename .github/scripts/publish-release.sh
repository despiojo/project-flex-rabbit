#!/usr/bin/env bash
set -euo pipefail

: "${GITHUB_REPOSITORY:?}"
: "${GITHUB_REF_NAME:?}"

assets=(
  friction-harness/solver-final.patch
  friction-harness-test.txt
  third_party/licenses/rapier-LICENSE
)

for asset in "${assets[@]}"; do
  if [[ ! -f "$asset" ]]; then
    printf 'Missing release asset: %s\n' "$asset" >&2
    exit 1
  fi
done

state="$(gh api graphql \
  -f 'query=query($owner: String!, $name: String!, $tag: String!) {
    repository(owner: $owner, name: $name) {
      release(tagName: $tag) { isDraft }
    }
  }' \
  -f "owner=${GITHUB_REPOSITORY%%/*}" \
  -f "name=${GITHUB_REPOSITORY#*/}" \
  -f "tag=$GITHUB_REF_NAME" \
  --jq 'if .data.repository.release == null then "missing" elif .data.repository.release.isDraft then "draft" else "published" end')"

case "$state" in
  missing)
    gh release create "$GITHUB_REF_NAME" "${assets[@]}" \
      --repo "$GITHUB_REPOSITORY" \
      --title "$GITHUB_REF_NAME" \
      --generate-notes \
      --verify-tag
    ;;
  published)
    existing_assets="$(gh release view "$GITHUB_REF_NAME" --repo "$GITHUB_REPOSITORY" \
      --json assets --jq '.assets[].name')"
    for asset in "${assets[@]}"; do
      if grep -Fxq -- "${asset##*/}" <<< "$existing_assets"; then
        printf 'Preserving existing release asset: %s\n' "${asset##*/}"
      else
        gh release upload "$GITHUB_REF_NAME" "$asset" --repo "$GITHUB_REPOSITORY"
      fi
    done
    ;;
  draft)
    printf 'Release %s is a draft; publish it before rerunning.\n' "$GITHUB_REF_NAME" >&2
    exit 1
    ;;
  *)
    printf 'Unexpected release state: %s\n' "$state" >&2
    exit 1
    ;;
esac
