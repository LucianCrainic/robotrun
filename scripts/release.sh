#!/usr/bin/env bash
# The steps the release workflows share. The terminal UI and the desktop app
# are released apart, from the tags tui-vX.Y.Z and gui-vX.Y.Z.
#
#   scripts/release.sh check tui|gui          the versions agree (with the tag too,
#                                             on a tag, and CI passed on its commit);
#                                             sets the step output "version"
#   scripts/release.sh publish tui|gui DIST   the GitHub release of the tag, with
#                                             the files in DIST and SHA256SUMS
#
# Runs in GitHub Actions: needs GITHUB_*, and GH_TOKEN for gh.
set -euo pipefail

usage="usage: $0 check|publish tui|gui [dist]"
action=${1:?$usage}
product=${2:?$usage}
cd "$(dirname "$0")/.."

tag=
[ "$GITHUB_REF_TYPE" != tag ] || tag=$GITHUB_REF_NAME
version=$(scripts/check-versions.sh ${tag:+"$tag"})

# Wait for the CI run of the push that brought this commit to develop.
ci_passed() {
    local result
    for _ in $(seq 80); do
        result=$(gh run list --workflow ci.yml --commit "$GITHUB_SHA" --limit 1 \
            --json status,conclusion,url --jq '.[] | "\(.status) \(.conclusion) \(.url)"')
        case $result in
        "completed success "*) echo "CI passed: ${result##* }"; return ;;
        completed*) echo "::error::CI did not pass on this commit: ${result##* }"; return 1 ;;
        "") echo "no CI run for $GITHUB_SHA yet" ;;
        *) echo "waiting for CI: ${result##* }" ;;
        esac
        sleep 15
    done
    echo "::error::no finished CI run for $GITHUB_SHA: tag a commit that was pushed to develop"
    return 1
}

case $action in
check)
    echo "version=$version" >>"$GITHUB_OUTPUT"
    echo "$product $version"
    [ -z "$tag" ] || ci_passed
    ;;
publish)
    dist=${3:?$usage}
    [ -n "$tag" ] || { echo "::error::publish needs a tag" >&2; exit 1; }
    (cd "$dist" && sha256sum -- * >"$RUNNER_TEMP/SHA256SUMS" && mv "$RUNNER_TEMP/SHA256SUMS" . && cat SHA256SUMS)

    # GitHub marks one release per repository as the latest: the desktop app's,
    # as people who browse for a download look for it.
    case $product in
    tui) title="RobotRun TUI $version" flags=(--latest=false) ;;
    gui) title="RobotRun Desktop $version" flags=(--latest) ;;
    *) echo "$usage" >&2; exit 2 ;;
    esac
    [[ "$version" != *-* ]] || flags=(--prerelease --latest=false)
    previous=$(git tag --list "$product-v*" --sort=-v:refname | grep -vxF "$tag" | head -n 1 || true)
    [ -z "$previous" ] || flags+=(--generate-notes --notes-start-tag "$previous")

    sed -e "s|@REPO@|https://github.com/$GITHUB_REPOSITORY|g" \
        -e "s|@INSTALL@|https://raw.githubusercontent.com/$GITHUB_REPOSITORY/develop/install.sh|g" \
        -e "s|@VERSION@|$version|g" "packaging/release-notes-$product.md" >"$RUNNER_TEMP/notes.md"
    gh release create "$tag" "$dist"/* --verify-tag --title "$title" \
        --notes-file "$RUNNER_TEMP/notes.md" "${flags[@]}"
    ;;
*) echo "$usage" >&2; exit 2 ;;
esac
